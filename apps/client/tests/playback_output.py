"""Compare the player's private PulseAudio null sink with the actual short loop, on Linux only."""

import base64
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
MONITOR = SINK + ".monitor"
PRIVATE_SINK = f"--load=module-null-sink sink_name={SINK} rate={RATE} channels={CHANNELS} norewinds=true"
SAMPLE_BYTES = 2
QUIET_LEVEL = 0.005
QUIET_FRAMES = RATE // 200  # 5 ms


def forward_windows(matches, period):
    # Capture less than one lap. A phase that decreases can then cross B at most once.
    # Count missing windows as elapsed time but never skip a matching block in the wrong order.
    run = 1
    longest = 0
    for (before, start), (after, end) in zip(matches, matches[1:]):
        elapsed = (after - before) * WINDOW
        advance = (end - start) % period
        if abs(advance - elapsed) <= PHASE_TOLERANCE:
            run += 1
            # A short tail queued before the seek must not pass as the new output.
            if after >= WINDOWS // 2:
                longest = max(longest, run)
        else:
            run = 1
    return longest


def compare(reference, data: bytes):
    import numpy as np

    samples = np.frombuffer(data, dtype="<i2")
    if len(samples) != WINDOWS * WINDOW * CHANNELS:
        raise ValueError("Incomplete monitor sample")
    ref = np.asarray(reference, dtype=float)
    if len(ref) <= WINDOWS * WINDOW or not np.isfinite(ref).all() or not np.any(ref):
        raise ValueError("Invalid reference loop")
    stereo = samples.reshape(-1, CHANNELS).astype(float) / 32768
    signal = stereo.mean(axis=1).reshape(WINDOWS, WINDOW)

    # Sampling can start at any phase. Circular cross-correlation also covers windows spanning B to A.
    # Normalize by the energy of the *same* part of the reference, independent of the selected music volume.
    squared = np.square(np.concatenate((ref, ref[:WINDOW - 1])))
    sums = np.cumsum(np.insert(squared, 0, 0))
    norms = np.sqrt(np.maximum(0, sums[WINDOW:] - sums[:-WINDOW]))
    spectrum = np.fft.rfft(ref)
    scores = []
    matches = []
    for index, block in enumerate(signal):
        if np.max(np.abs(block)) <= QUIET_LEVEL:
            scores.append(0.0)
            continue
        cross = np.fft.irfft(spectrum * np.fft.rfft(block, n=len(ref)).conj(), n=len(ref))
        scale = norms * np.linalg.norm(block)
        correlation = np.divide(cross, scale, out=np.zeros_like(cross), where=scale > 0)
        phase = int(correlation.argmax())
        scores.append(float(correlation[phase]))
        if scores[-1] >= MATCH_THRESHOLD:
            matches.append((index, phase))

    # Ignore silence outside the first and last signal. A quiet interval alone cannot diagnose an underrun.
    active = np.flatnonzero(np.any(np.abs(stereo) > QUIET_LEVEL, axis=1))
    gaps = np.diff(active) - 1
    quiet = gaps[gaps >= QUIET_FRAMES]
    result = {
        "matches": len(matches), "forwardWindows": forward_windows(matches, len(ref)),
        "windows": len(scores), "best": round(max(scores), 4),
        "quietRuns": len(quiet), "quietFrames": int(quiet.sum()),
    }
    if result["forwardWindows"] < MIN_FORWARD_WINDOWS:
        raise AssertionError(f"Could not identify loop music on the private output: {result}")
    return result


class Monitor:
    def __init__(self, runtime: Path, env: dict):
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
        if (len(sinks) != 1 or sinks[0]["driver"] != "module-null-sink.c" or sinks[0]["name"] != SINK
                or sinks[0]["monitor_source"] != MONITOR):
            raise RuntimeError("The test requires its own isolated null sink")
        self.samples = []

    def sample(self):
        # Use two short, bounded reads even for an hour-long run. Never use a default recording device.
        data = bytearray()
        length = WINDOWS * WINDOW * SAMPLE_BYTES * CHANNELS
        with subprocess.Popen([
            "parec", "--server", self.server, f"--device={MONITOR}", "--raw", "--format=s16le",
            f"--channels={CHANNELS}", f"--rate={RATE}", "--latency-msec=100",
        ], env=self.env, stdout=subprocess.PIPE) as reader:
            try:
                deadline = time.monotonic() + 5
                while len(data) < length:
                    remaining = deadline - time.monotonic()
                    if remaining <= 0 or not select.select([reader.stdout], [], [], remaining)[0]:
                        raise TimeoutError("No samples from the private output")
                    block = os.read(reader.stdout.fileno(), length - len(data))
                    if not block:
                        raise RuntimeError("Private monitor stopped early")
                    data.extend(block)
            finally:
                reader.terminate()
                try:
                    reader.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    reader.kill()
        self.samples.append(data)

    def verify_samples(self, reference):
        if len(self.samples) != 2:
            raise ValueError("Expected one monitor sample at startup and one after seeking")
        for phase, data in zip(("start", "seek"), self.samples):
            print(json.dumps({"phase": phase, "monitorRate": RATE, **compare(reference, data)}), flush=True)


class Output(Monitor):
    def __init__(self, root: Path, env: dict):
        super().__init__(root / "audio", env)
        # Keep both browser audio paths inside this test even if the browser tries ALSA first.
        alsa = root / "asound.conf"
        alsa.write_text(f"pcm.default {{ type pulse device {SINK} }}\n", encoding="utf-8")
        env.update(ALSA_CONFIG_PATH=str(alsa), PULSE_SINK=SINK)

    def verify(self, clip):
        import numpy as np

        if clip["rate"] != RATE:
            raise ValueError("Expected a 48 kHz reference")
        reference = np.frombuffer(base64.b64decode(clip["mono"], validate=True), dtype=np.float32)
        self.verify_samples(reference)


def desktop(runtime: Path, env: dict, stream):
    # Only the isolated player test sets this marker and runs us inside its private runtime directory.
    if not env.get("URG_PRIVATE_AUDIO_TEST") or env.get("PULSE_RUNTIME_PATH") != str(runtime):
        raise RuntimeError("Desktop sampling requires the private test runtime")
    monitor = Monitor(runtime, env)
    for phase in ("start", "seek"):
        if stream.readline(16) != (phase + "\n").encode():
            raise ValueError(f"Missing {phase} trigger from the player")
        # Leave the stream time to start or drain the old queue without blocking the window.
        time.sleep(1)
        monitor.sample()

    # Do the numeric work after playback. Resample one complete music-only lap to the monitor rate.
    clip = json.load(stream)
    import numpy as np

    mono, rate = clip["mono"], clip["rate"]
    frames = round(len(mono) * RATE / rate)
    positions = np.arange(frames) * rate / RATE
    monitor.verify_samples(np.interp(positions, np.arange(len(mono)), mono, period=len(mono)))


if __name__ == "__main__":
    desktop(Path.cwd(), os.environ.copy(), sys.stdin.buffer)
