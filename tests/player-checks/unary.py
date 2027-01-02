"""Verify full-song and final Hold samples in five Unary PEZ exports with URG and the offline Phira renderer."""

import argparse
from collections import Counter
import json
from pathlib import Path
import tempfile

from pixels import COLUMNS, ROWS, STRIDE, capture, compare_frame, sampled_pixels
from probe import run, single
from verify import require


SONG = Path(__file__).resolve().parents[2] / "assets" / "songs" / "unary" / "Unary.adx"
# The PEZ origin is now at song time zero. Include the intro, the first
# judgment, two PBC Hold onsets with opposite rounding, and the final release.
FIRST = 2361
LATE_ONSET = 152949
ONSET = 160008
RELEASE = 161773
INTRO = (1555, 1563, 1851, 1859, 1961, 2161, 2654, 2657)
TIMES = tuple(sorted({
    0, *INTRO, FIRST - 1, FIRST, FIRST + 1, *range(612, 159961, 1000),
    LATE_ONSET - 1, LATE_ONSET, LATE_ONSET + 1,
    159961, ONSET - 1, ONSET, ONSET + 1, 160061, 160361, 160861,
    ONSET + 999, ONSET + 1000, ONSET + 1001, 161061, 161361, 161561, 161761, 161771,
    RELEASE - 1, RELEASE, RELEASE + 1, 161775, 161776, 162360, 162361, RELEASE + 998, RELEASE + 999, RELEASE + 1000,
}))


def exports(work, urg):
    """Produce each variant from the same chart, then re-encode just the written official JSON."""
    for codec in ("rpe", "pec", "pbc", "pgr"):
        path = work / (codec + ".pez")
        run(urg, work, "convert", SONG, "--chart", "remaster", "--strategy", "presentation", "--keep-source",
            "--to", "pez", "--pez-format", codec, "-o", path)
        yield codec, path
    path = work / "via-pgr.pez"
    run(urg, work, "convert", work / "pgr.pez", "--as-written", "--to", "pez", "--pez-format", "pbc", "-o", path)
    yield "pbc", path


def onset_delta(codec, ms, event):
    """Check the stored timestamp independently before comparing either pose."""
    require(event["kind"] == ("drag" if ms == FIRST else "hold"), "wrong gesture at the boundary")
    if codec == "pbc":
        require(event["time"] == single(single(ms) / 1000), "wrong PBC timestamp")
    else:
        # Unary starts at 102 BPM. PEC reads the beat at single precision.
        require(codec == "pec" and ms == FIRST, "unexpected onset")
        expected = single(ms * 102 / 60000) * 60 / 102
        require(abs(event["time"] - expected) < 1e-14, "wrong PEC timestamp")
    return event["time"] - ms / 1000


def compare_onset(previous, current, exact, stored, delta):
    """Check both clocks, reporting the exact millisecond separately."""
    require(previous["ms"] == current["ms"], "wrong onset frame")
    compare_frame(previous if delta > 0 else current, exact)
    counts = compare_frame(current, stored)
    differences = sum(wanted != got for _, wanted, got in sampled_pixels(current, exact))
    return counts, differences


def check_opening(name, frame):
    """Anchor the two opening touches to the ring chart, including stray Drags away from their centers."""
    ms = frame["ms"]
    if ms > INTRO[-1]:
        return
    # The first two gestures are C and B7 half a beat apart at 102 BPM. Keep the original
    # vertical margin around the stage and check all columns, ignoring fully transparent helpers.
    pieces = [note for note in frame["notes"] if note["kind"] == "drag" and note["opacity"] > 0
              and abs(note["y"]) < 500]
    if ms < FIRST - 800:
        require(not pieces, f"{name}: Drag visible too early at {ms} ms")
        return
    four = name in ("rpe.pez", "pbc.pez", "pec.pez")
    # The unjudged renderer retains the real Drag just after contact. The three decorations
    # must disappear at contact. By the next sample at 2612 ms the first touch has left entirely.
    for label, hit, cx, cy in (("C", FIRST, 0, 37.5), ("B7", FIRST + 30000 / 102, 337.5, -30)):
        if ms < hit - 800 or (label == "C" and ms >= 2612):
            continue
        # Constant jerk gives cubic displacement. Allow beat quantization and eight speed segments.
        elapsed = min(1, (ms - (hit - 800)) / 800)
        radius = 81 * (0.45 + 0.2 * (1 - elapsed ** 3))
        expected = [(cx, cy + radius)]
        if four and ms < hit:
            expected += [(cx, cy - radius), (cx - radius, cy), (cx + radius, cy)]
        for x, y in expected:
            match = next((n for n in pieces if n["opacity"] > 0.9 and abs(n["x"] - x) < 0.15
                          and abs(n["y"] - y) < 0.15), None)
            require(match is not None, f"{name}: wrong {label} touch approach at {ms} ms")
            pieces.remove(match)
    require(not pieces, f"{name}: extra opening Drag at {ms} ms")


def check_hold(ms, counts):
    if ONSET <= ms < RELEASE:
        require(counts["hold"] > 0, f"missing final Hold at {ms} ms")
    elif ms >= RELEASE:
        require(not counts["hold"], f"unreleased final Hold at {ms} ms")


def check(path, codec, line_samples, renderer, font):
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        frames = json.loads(run(line_samples, work, "--sprites", path, *map(str, TIMES)))
        require([frame["ms"] for frame in frames] == list(TIMES), "wrong sprite sample times")
        capture(path, work, renderer, font, STRIDE, TIMES, options=("--unary",))
        counts = Counter()
        result = {"name": path.name, "frames": len(TIMES), "pixels": counts}
        boundaries = {"pbc": [FIRST, LATE_ONSET, ONSET], "pec": [FIRST]}.get(codec, [])
        if boundaries:
            onset = work / "onset"
            onset.mkdir()
            capture(path, onset, renderer, font, STRIDE, boundaries, options=("--unary", "--stored-onset"))
            before = json.loads(run(line_samples, work, "--sprites", "--before", path, *map(str, boundaries)))
            require([frame["ms"] for frame in before] == boundaries, "wrong lead-in frames")
            result["onsets"] = []
        for frame in frames:
            ms = frame["ms"]
            rgb = (work / f"{ms}.rgb").read_bytes()
            if ms in boundaries:
                stored = (onset / f"{ms}.rgb").read_bytes()
                delta = onset_delta(codec, ms, json.loads((onset / f"{ms}.json").read_bytes()))
                hits, differences = compare_onset(before[boundaries.index(ms)], frame, rgb, stored, delta)
                result["onsets"].append({
                    "ms": ms, "delta_ns": round(delta * 1e9, 3), "different_at_exact_ms": differences,
                })
            else:
                hits = compare_frame(frame, rgb)
            check_opening(path.name, frame)
            check_hold(ms, hits)
            counts.update(hits)
        for kind in ("empty", "tap", "hold", "drag"):
            require(counts[kind] > 0, f"missing {kind} samples")
        result["excluded"] = len(TIMES) * COLUMNS * ROWS - sum(counts.values())
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("urg", "line-samples", "render-pez", "font"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    probes = [p.resolve(strict=True) for p in (args.line_samples, args.render_pez, args.font)]
    with tempfile.TemporaryDirectory() as tmp:
        for codec, path in exports(Path(tmp), args.urg.resolve(strict=True)):
            try:
                result = check(path, codec, *probes)
            except (OSError, ValueError) as error:
                parser.exit(1, f"{path.name}: {error}\n")
            print(json.dumps(result, sort_keys=True), flush=True)


if __name__ == "__main__":
    main()
