"""Verify full-song and final Hold samples in five Unary PEZ exports with URG and the offline Phira renderer."""

import argparse
from collections import Counter
import json
from pathlib import Path
import tempfile

from pixels import COLUMNS, ROWS, STRIDE, capture, compare_frame, sampled_pixels
from probe import run
from verify import require


SONG = Path(__file__).resolve().parents[2] / "assets" / "songs" / "unary" / "Unary.adx"
# Times are relative to beat zero. Include the last Hold, its release, and one second after each end.
ONSET = 157647
RELEASE = 159412
TIMES = (
    *range(251, 157600, 1000),
    157600, ONSET - 1, ONSET, ONSET + 1, 157700, 158000, 158500,
    158646, 158647, 158648, 158700, 159000, 159200, 159400, 159410, RELEASE - 1, RELEASE, RELEASE + 1,
    159414, 159415, 159999, 160000, 160410, 160411, 160412,
)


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


def compare_onset(previous, current, exact, stored):
    """Check both sides of the known PBC boundary, reporting the exact millisecond separately."""
    # At 157.647 s URG has reached the Hold. Phira's time is 157.647003173828125 s.
    # Verify that the exact render still shows the preceding pose, then require the new pose at the stored key.
    compare_frame(previous, exact)
    counts = compare_frame(current, stored)
    differences = sum(wanted != got for _, wanted, got in sampled_pixels(current, exact))
    return counts, differences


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
        for i, frame in enumerate(frames):
            ms = frame["ms"]
            rgb = (work / f"{ms}.rgb").read_bytes()
            if codec == "pbc" and ms == ONSET:
                onset = work / "onset"
                onset.mkdir()
                capture(path, onset, renderer, font, STRIDE, [ms], options=("--unary", "--pbc-onset"))
                stored = (onset / f"{ms}.rgb").read_bytes()
                hits, differences = compare_onset(frames[i - 1], frame, rgb, stored)
                result["pbc_onset"] = {"ms": ms, "different_at_exact_ms": differences}
            else:
                hits = compare_frame(frame, rgb)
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
