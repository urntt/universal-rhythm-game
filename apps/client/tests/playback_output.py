"""Check loops, volume changes and sound-test routing on private PulseAudio null sinks, on Linux only."""

import base64
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from importlib.util import find_spec
import json
import os
from pathlib import Path
import select
import shutil
import subprocess
import sys
import time

RATE = 48_000
WINDOW = 6_144  # 128 ms of the 48 kHz monitor
WINDOWS = 10
MATCH_THRESHOLD = 0.75
PHASE_TOLERANCE = WINDOW // 2
MIN_FORWARD_WINDOWS = 3
CHANNELS = 2
SINK = "urg"
HEADPHONES = "urg_headphones"
ROUTE_FRAMES = 4 * RATE
LEVEL_FRAMES = 5 * RATE
MONITOR = SINK + ".monitor"
PRIVATE_SINK = f"--load=module-null-sink sink_name={SINK} rate={RATE} channels={CHANNELS} norewinds=true"
SAMPLE_BYTES = 2
QUIET_LEVEL = 0.005
QUIET_FRAMES = RATE // 200  # 5 ms
FLANK = RATE // 50  # 20 ms on either side of a quiet interval
POSITION_TOLERANCE = RATE // 1000  # One millisecond around the same sample position.
PEAK_MARGIN = 0.03  # Minimum lead over competing locations more than 1 ms away.


def forward_windows(matches, period):
    # A periodic reference may cross B once. A seek reference already contains the B-to-A transition.
    # Count missing windows as elapsed time but never skip a matching block in the wrong order.
    run = 1
    longest = 0
    for (before, start), (after, end) in zip(matches, matches[1:]):
        elapsed = (after - before) * WINDOW
        advance = end - start
        if period is not None:
            advance %= period
        if abs(advance - elapsed) <= PHASE_TOLERANCE:
            run += 1
            # A short tail queued before the seek must not pass as the new output.
            if after >= WINDOWS // 2:
                longest = max(longest, run)
        else:
            run = 1
    return longest


def reference_norms(ref, length, circular):
    import numpy as np

    # A fresh stretch at a seek point is not periodic. Do not splice its end onto the new attack.
    squared = np.square(np.concatenate((ref, ref[:length - 1])) if circular else ref)
    sums = np.cumsum(np.insert(squared, 0, 0))
    return np.sqrt(np.maximum(0, sums[length:] - sums[:-length]))


def correlations(block, spectrum, size, norms):
    import numpy as np

    # Normalize by the energy of the same part of the reference, independent of the music volume.
    cross = np.fft.irfft(spectrum * np.fft.rfft(block, n=size).conj(), n=size)
    scale = norms * np.linalg.norm(block)
    return np.divide(cross[:len(scale)], scale, out=np.zeros_like(scale), where=scale > 0)


def nearest_shift(delta, period):
    """A periodic reference only identifies the nearest shift, and half a lap has no unique sign."""
    if delta is None or period is None:
        return delta
    shift = (round(delta) + period // 2) % period - period // 2
    return None if abs(shift) * 2 == period else shift


def unique_peak(scores, circular):
    """Reject a weak or repeated passage, including a peak straddling a loop boundary."""
    import numpy as np

    best = int(scores.argmax())
    if scores[best] < MATCH_THRESHOLD:
        return None
    # Allow nearby offsets of the same peak, but reject a second plausible location.
    distance = np.abs(np.flatnonzero(scores >= scores[best] - PEAK_MARGIN) - best)
    if circular:
        distance = np.minimum(distance, len(scores) - distance)
    if np.any(distance > POSITION_TOLERANCE):
        return None
    return best


def short_positions(ref, spectrum, signal, active, intervals, circular):
    """Locate short flanks independently of the whole-window matches."""
    import numpy as np

    norms = reference_norms(ref, FLANK, circular)
    period = len(ref) if circular else None

    def phase(block):
        if np.max(np.abs(block)) <= QUIET_LEVEL:
            return None
        scores = correlations(block, spectrum, len(ref), norms)
        return unique_peak(scores, circular)

    def excess(left, right, elapsed):
        if left is None or right is None:
            return None
        return nearest_shift(right - left - elapsed, period)

    # The first window may straddle a seek, even if loud music on one side dominates its correlation.
    first = phase(signal[:FLANK])
    last = phase(signal[WINDOW - FLANK:WINDOW])
    shifts = []
    for i, (start, end) in enumerate(intervals):
        previous = intervals[i - 1][1] if i else int(active[0])
        following = intervals[i + 1][0] if i + 1 < len(intervals) else int(active[-1]) + 1
        # A neighbor inside another quiet interval cannot independently locate this one.
        if start - previous < FLANK or following - end < FLANK:
            shifts.append(None)
            continue
        left = phase(signal[start - FLANK:start])
        right = phase(signal[end:end + FLANK])
        shifts.append(excess(left, right, end - start + FLANK))
    return {
        "openingPhases": [first, last],
        "openingShiftFrames": excess(first, last, WINDOW - FLANK),
        "quietShiftFrames": shifts,
    }


def quiet_intervals(stereo):
    """Find runs between signals, even across windows. Silence alone cannot diagnose an underrun."""
    import numpy as np

    active = np.flatnonzero(np.any(np.abs(stereo) > QUIET_LEVEL, axis=1))
    quiet = np.flatnonzero(np.diff(active) - 1 >= QUIET_FRAMES)
    return active, [[int(active[i]) + 1, int(active[i + 1])] for i in quiet]


def compare(reference, data: bytes, *, circular=True, pre_seek=None):
    import numpy as np

    samples = np.frombuffer(data, dtype="<i2")
    if len(samples) != WINDOWS * WINDOW * CHANNELS:
        raise ValueError("Incomplete monitor sample")
    ref = np.asarray(reference, dtype=float)
    if len(ref) <= WINDOWS * WINDOW or not np.isfinite(ref).all() or not np.any(ref):
        raise ValueError("Invalid reference loop")
    stereo = samples.reshape(-1, CHANNELS).astype(float) / 32768
    signal = stereo.mean(axis=1).reshape(WINDOWS, WINDOW)

    norms = reference_norms(ref, WINDOW, circular)
    spectrum = np.fft.rfft(ref)
    scores = []
    matches = []
    before = None
    shifts = [None] * WINDOWS
    if pre_seek is not None:
        if not circular or len(pre_seek) != WINDOW * CHANNELS * SAMPLE_BYTES:
            raise ValueError("Expected one pre-seek window from the same periodic reference")
        prefix = np.frombuffer(pre_seek, dtype="<i2").reshape(WINDOW, CHANNELS).mean(axis=1) / 32768
        if np.max(np.abs(prefix)) > QUIET_LEVEL:
            before = unique_peak(correlations(prefix, spectrum, len(ref), norms), True)
    for index, block in enumerate(signal):
        if np.max(np.abs(block)) <= QUIET_LEVEL:
            scores.append(0.0)
            continue
        correlation = correlations(block, spectrum, len(ref), norms)
        phase = int(correlation.argmax())
        scores.append(float(correlation[phase]))
        if scores[-1] >= MATCH_THRESHOLD:
            matches.append((index, phase))
            if before is not None and (position := unique_peak(correlation, True)) is not None:
                # The prefix starts one full window before the first post-trigger window.
                advance = position - before - (index + 1) * WINDOW
                shifts[index] = nearest_shift(advance, len(ref))

    active, intervals = quiet_intervals(stereo)
    result = {
        "matches": len(matches), "forwardWindows": forward_windows(matches, len(ref) if circular else None),
        "windows": len(scores), "best": round(max(scores), 4),
        "unmatchedWindows": [i for i, score in enumerate(scores) if score < MATCH_THRESHOLD],
        **short_positions(ref, spectrum, signal.ravel(), active, intervals, circular),
        "quietRuns": len(intervals), "quietFrames": sum(b - a for a, b in intervals), "quietIntervals": intervals,
    }
    if pre_seek is not None:
        result["preSeekPhase"] = before
        result["seekWindowShifts"] = shifts
    if result["forwardWindows"] < MIN_FORWARD_WINDOWS:
        raise AssertionError(f"Could not identify loop music on the private output: {result}")
    return result


def read_frames(readers, frames: int, timeout: float):
    # Drain both private monitors together. Reading one to completion first could overrun the other pipe.
    if not readers or frames < 1:
        raise ValueError("Missing monitor or empty capture")
    length = frames * SAMPLE_BYTES * CHANNELS
    buffers = {reader: bytearray() for reader in readers}
    pending = list(buffers)
    deadline = time.monotonic() + timeout
    while pending:
        remaining = deadline - time.monotonic()
        ready = select.select(pending, [], [], remaining)[0] if remaining > 0 else []
        if not ready:
            raise TimeoutError("No samples from the private output")
        for reader in ready:
            data = buffers[reader]
            block = os.read(reader.fileno(), length - len(data))
            if not block:
                raise RuntimeError("Private monitor stopped early")
            data.extend(block)
            if len(data) == length:
                pending.remove(reader)
    return tuple(buffers.values())


class Monitor:
    def __init__(self, runtime: Path, env: dict, *, paired=False):
        self.env = env
        self.server = "unix:" + str(runtime / "native")
        if not env or env.get("PULSE_SERVER") != self.server:
            raise RuntimeError("Output checks require a private PulseAudio server")
        if not find_spec("numpy"):
            raise RuntimeError("Install NumPy for the digital output comparison")
        if not shutil.which("pactl") or not shutil.which("parec"):
            raise RuntimeError("Install pulseaudio-utils to check the private output")
        sinks = json.loads(subprocess.check_output([
            "pactl", "--server", self.server, "--format=json", "list", "sinks",
        ], env=env, timeout=5))
        names = {SINK, HEADPHONES} if paired else {SINK}
        valid = all(sink["driver"] == "module-null-sink.c" and sink["monitor_source"] == sink["name"] + ".monitor"
                    for sink in sinks)
        if not valid or len(sinks) != len(names) or {sink["name"] for sink in sinks} != names:
            raise RuntimeError("The test requires its own isolated null sinks")
        self.names = names
        self.samples = []

    @contextmanager
    def reader(self, name: str):
        if name not in self.names:
            raise ValueError("Unknown private output")
        with subprocess.Popen([
            "parec", "--server", self.server, f"--device={name}.monitor", "--raw", "--format=s16le",
            f"--channels={CHANNELS}", f"--rate={RATE}", "--latency-msec=100",
        ], env=self.env, stdout=subprocess.PIPE) as child:
            try:
                yield child.stdout
            finally:
                child.terminate()
                try:
                    child.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    child.kill()

    def sample(self):
        # Use two short, bounded reads even for an hour-long run. Never use a default recording device.
        with self.reader(SINK) as reader:
            data, = read_frames([reader], WINDOWS * WINDOW, timeout=5)
        self.samples.append(data)

    def verify_samples(self, reference, seek=None, *, wrap_start=True, seek_delta=None, pre_seek=None):
        if len(self.samples) != 2:
            raise ValueError("Expected one monitor sample at startup and one after seeking")
        for phase, data in zip(("start", "seek"), self.samples):
            restart = phase == "seek" and seek is not None
            prefix = pre_seek if phase == "seek" else None
            result = compare(seek if restart else reference, data, circular=wrap_start and not restart, pre_seek=prefix)
            if phase == "seek" and seek is None:
                jump = nearest_shift(seek_delta, len(reference))
                result["scheduledShiftFrames"] = jump
                # Strong counterexample: every window uniquely matches the uninterrupted old
                # loop despite a distinct scheduled jump. Missing peaks alone prove nothing.
                if prefix is not None and jump is not None and abs(jump) > PHASE_TOLERANCE:
                    if all(v is not None and abs(v) <= POSITION_TOLERANCE for v in result["seekWindowShifts"]):
                        raise AssertionError(f"Output followed the old loop throughout the seek sample: {result}")
            print(json.dumps({"phase": phase, "monitorRate": RATE, **result}), flush=True)


class Output(Monitor):
    pre_seek = None

    def __init__(self, root: Path, env: dict):
        super().__init__(root / "audio", env)
        # Keep both browser audio paths inside this test even if the browser tries ALSA first.
        alsa = root / "asound.conf"
        alsa.write_text(f"pcm.default {{ type pulse device {SINK} }}\n", encoding="utf-8")
        env.update(ALSA_CONFIG_PATH=str(alsa), PULSE_SINK=SINK)

    def sample_seek(self, seek):
        """Keep one continuous monitor stream across the browser command, even on a slow page."""
        if len(self.samples) != 1:
            raise ValueError("Expected a startup sample before seeking")
        with self.reader(SINK) as reader:
            prefix, = read_frames([reader], WINDOW, timeout=5)
            # The synchronous browser API belongs to this thread. Drain the bounded pipe
            # separately so the command itself cannot introduce a hole in the recording.
            with ThreadPoolExecutor(max_workers=1) as worker:
                recording = worker.submit(read_frames, [reader], WINDOWS * WINDOW, 5)
                seek()
                data, = recording.result()
        self.pre_seek = prefix
        self.samples.append(data)

    def verify(self, clip):
        import numpy as np

        if self.pre_seek is None:
            raise ValueError("Missing pre-seek window on the private output")
        if clip["rate"] != RATE:
            raise ValueError("Expected a 48 kHz reference")
        reference = np.frombuffer(base64.b64decode(clip["mono"], validate=True), dtype=np.float32)
        self.verify_samples(reference, seek_delta=clip["seekDeltaFrames"], pre_seek=self.pre_seek)


def level_span(near, cut, cursor, volume):
    """Require 420 ms of matching 10 ms windows within 550 ms, starting with three consecutive matches."""
    import numpy as np

    required = 42
    limit = 55
    candidates = np.flatnonzero(near[cursor:]) + cursor
    for start, third, last in zip(candidates, candidates[2:], candidates[required - 1:]):
        end = last + 1
        if end - start > limit or third != start + 2:
            continue
        if np.count_nonzero(~near[start:end] & ~cut[start:end]) <= 2:
            return start, end
    counts = np.searchsorted(candidates, candidates + limit) - np.arange(len(candidates))
    raise AssertionError(
        f"Missing sustained music level {volume} after {cursor * 10} ms. "
        f"Best {limit * 10} ms span had {counts.max(initial=0)} matches. Need {required} with stable edges."
    )


def check_levels(data: bytes):
    import numpy as np

    if len(data) != LEVEL_FRAMES * CHANNELS * SAMPLE_BYTES:
        raise ValueError("Incomplete volume capture")
    stereo = np.frombuffer(data, dtype="<i2").astype(np.float64).reshape(-1, CHANNELS) / 32768
    # The song is a 1 kHz sinusoid with opposite polarity in the two channels. Cues are centered.
    # A 10 ms window contains ten cycles. At full music volume each channel peaks at 0.25.
    window = RATE // 100
    side = (stereo[:, 0] - stereo[:, 1]).reshape(-1, window)
    music = np.sqrt(8 * np.mean(side ** 2, axis=1))
    center = stereo.mean(axis=1)
    # A single missing period can straddle two windows without silencing either one.
    # Count only measured quiet samples. Check the remaining tone against the requested
    # gain, so a gap cannot excuse the wrong music level in the rest of a window.
    silent = np.zeros(len(stereo), dtype=bool)
    _, intervals = quiet_intervals(stereo)
    for a, b in intervals:
        silent[a:b] = True
    gaps = silent.reshape(-1, window).sum(axis=1)
    peaks = 2 * np.abs(side).max(axis=1)
    cycle = RATE // 1000
    tolerance = 0.035
    stages = []
    cursor = 0
    for volume, cue in [(1, "hit"), (0.25, "guide"), (0.5, None), (0, None), (0.75, "hit")]:
        near = np.abs(music - volume) < tolerance
        cut = (gaps > 0) & (volume > 0)
        # A louder signal and a quiet stretch can have the desired RMS. Reject
        # cuts from the matching count. At a transition from mute the sine can
        # start at zero, so keep a sub-cycle edge only if its peak also matches.
        near &= ~cut | ((gaps < cycle) & (np.abs(peaks - volume) < tolerance))
        # A short fragment below one cycle need not have reached the expected peak.
        cut &= (peaks < volume + tolerance) & ((peaks > volume - tolerance) | (window - gaps < cycle))
        start, end = level_span(near, cut, cursor, volume)
        # A previously silent voice may still be absent from the first prepared blocks.
        segment = center[(start + 12) * window:end * window]
        peak = float(np.max(np.abs(segment)))
        if cue is None:
            if peak > 0.002:
                raise AssertionError(f"Unexpected cue at music level {volume}: {peak}")
        else:
            # The descending hit and timing-guide tones have distinct bands. Check both to
            # reject a leaked second voice even when the intended one is louder.
            energy = np.abs(np.fft.rfft(segment)) ** 2
            frequencies = np.fft.rfftfreq(len(segment), 1 / RATE)
            hit = energy[(frequencies > 350) & (frequencies < 800)].sum()
            guide = energy[(frequencies > 1200) & (frequencies < 1950)].sum()
            wanted, other = (hit, guide) if cue == "hit" else (guide, hit)
            if not 0.045 <= peak <= 0.095 or wanted <= 10 * other:
                raise AssertionError(f"Wrong {cue} signal at music level {volume}: {peak}, {hit}, {guide}")
        # Do not charge a neighboring mute to the first zero crossing of a new stage.
        gap_frames = sum(b - a for a, b in intervals if start * window < a and b < end * window) if volume else 0
        stages.append({
            "music": volume, "cue": cue, "startMs": int(start) * 10, "peak": round(peak, 4),
            "gapFrames": gap_frames, "gapMs": round(gap_frames * 1000 / RATE, 1),
        })
        cursor = end
    return stages


def levels(runtime: Path, env: dict):
    require_desktop(runtime, env)
    monitor = Monitor(runtime, env)
    with monitor.reader(SINK) as reader:
        read_frames([reader], RATE // 20, timeout=5)
        print("ready", flush=True)
        data, = read_frames([reader], LEVEL_FRAMES, timeout=9)
    print(json.dumps(check_levels(data)))


def check_routes(primary: bytes, selected: bytes, period: float):
    import numpy as np

    expected = ROUTE_FRAMES * CHANNELS * SAMPLE_BYTES
    if len(primary) != expected or len(selected) != expected or not 0 < period < ROUTE_FRAMES / RATE:
        raise ValueError("Incomplete output pair or invalid click period")

    def stereo(data):
        # Widen before taking absolute values so a signed minimum cannot disappear.
        return np.frombuffer(data, dtype="<i2").astype(np.int32).reshape(-1, CHANNELS)

    default_peak = int(np.abs(stereo(primary)).max())
    if default_peak > 1:  # Allow one quantization step of silence.
        raise AssertionError(f"Sound reached the default output (peak {default_peak})")
    samples = stereo(selected)
    active = np.abs(samples) >= QUIET_LEVEL * 32768
    audible = np.flatnonzero(active.any(axis=1))
    # Group the lobes of each tone, allowing a brief gap at a device period boundary.
    beat = period * RATE
    groups = np.split(audible, np.flatnonzero(np.diff(audible) > beat / 4) + 1)
    if len(groups) != 2 or any(len(group) < QUIET_FRAMES or group[-1] - group[0] > beat / 4 for group in groups):
        raise AssertionError("Expected two distinct clicks on the selected output")
    # The mixer sends the same mono tone to each channel. Two clicks on alternating ears or
    # opposite-polarity samples must not pass by virtue of having the expected peak envelope.
    together = active.all(axis=1) & ((samples[:, 0] < 0) == (samples[:, 1] < 0))
    if any(np.count_nonzero(together[group]) < QUIET_FRAMES for group in groups):
        raise AssertionError("Expected each click in phase on both channels of the selected output")
    separation = int(groups[1][0] - groups[0][0])
    if abs(separation - beat) > beat / 4:
        raise AssertionError(f"Unexpected click separation on the selected output ({separation} frames)")
    return {"defaultPeak": default_peak, "selectedClicks": len(groups), "separationMs": separation * 1000 / RATE}


def routes(runtime: Path, env: dict, period: float):
    require_desktop(runtime, env)
    monitor = Monitor(runtime, env, paired=True)
    with monitor.reader(SINK) as primary, monitor.reader(HEADPHONES) as selected:
        readers = [primary, selected]
        # Wait for real samples from both paths before letting the player start its sound test.
        read_frames(readers, RATE // 20, timeout=5)
        print("ready", flush=True)
        data = read_frames(readers, ROUTE_FRAMES, timeout=8)
    print(json.dumps(check_routes(*data, period)))


def require_desktop(runtime: Path, env: dict):
    if not env.get("URG_PRIVATE_AUDIO_TEST") or env.get("PULSE_RUNTIME_PATH") != str(runtime):
        raise RuntimeError("Desktop sampling requires the private test runtime")


def desktop(runtime: Path, env: dict, stream):
    require_desktop(runtime, env)
    monitor = Monitor(runtime, env)
    for phase in ("start", "seek"):
        if stream.readline(16) != (phase + "\n").encode():
            raise ValueError(f"Missing {phase} trigger from the player")
        # Leave the stream time to start or drain the old queue without blocking the window.
        time.sleep(1)
        monitor.sample()

    # An unbroken loop from A can wrap. A seek or buffer restart changes the stretch grains.
    clip = json.load(stream)
    import numpy as np

    start, seek, rate = clip["start"], clip["seek"], clip["rate"]
    if not start or len(start) != len(seek) or rate <= 0:
        raise ValueError("Invalid desktop music references")
    frames = round(len(start) * RATE / rate)
    positions = np.arange(frames) * rate / RATE
    indices = np.arange(len(start))
    wrap_start = clip.get("wrap_start", True)
    monitor.verify_samples(
        np.interp(positions, indices, start, period=len(start) if wrap_start else None),
        np.interp(positions, indices, seek),
        wrap_start=wrap_start,
    )


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--routes":
        routes(Path.cwd(), os.environ.copy(), float(sys.argv[2]))
    elif sys.argv[1:] == ["--levels"]:
        levels(Path.cwd(), os.environ.copy())
    elif len(sys.argv) == 1:
        desktop(Path.cwd(), os.environ.copy(), sys.stdin.buffer)
    else:
        raise ValueError("Expected no arguments, --levels or --routes PERIOD")
