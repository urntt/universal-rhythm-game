"""Check one Touch firework through a BPM change with URG and the offline Phira probes."""

import argparse
import json
import math
from pathlib import Path
import shutil
import tempfile

from grid import HEIGHT, WIDTH, grid_png
from motion import compare_motion
from pixels import capture
from probe import run
from verify import require


TIMES = (
    0, 950, 1000, 1015, 1030, 1045, 1060, 1062, 1063, 1075, 1100, 1160, 1250,
    1325, 1400, 1475, 1499, 1500, 1501, 1525, 1550, 1600, 1630, 1661, 1700,
)
COLORS = ("ff4040", "ffa020", "ffe628", "40dc60", "408cff", "b45aff")
STRIDE = 3
RADII = (110, 190, 270, -110, -190, -270)


def make_chart(work, urg):
    """A center touch at beat 2 and a tempo change at beat 3. Audio only exercises the decoder."""
    song = work / "song"
    song.mkdir()
    (song / "maidata.txt").write_text(
        "&title=URG Burst\n&artist=URG contributors\n&lv_5=1\n&inote_5=(120){4},,Cf,(150),,,E\n", encoding="utf-8",
    )
    shutil.copyfile(Path(__file__).parent / "audio/simai.ogg", song / "track.ogg")
    (song / "bg.png").write_bytes(grid_png())
    path = work / "burst.pez"
    run(urg, work, "convert", song, "--to", "pez", "--strategy", "presentation", "-o", path)
    return path


def pose(ms):
    """Hand-computed timing. The next 1/192 beat after 1.06 s is beat 2+1/8.
    The next after 1.66 s is beat 3+77/192 at 150 BPM. Angles are counterclockwise.
    """
    peak = 1000 + 500 / 8
    end = 1500 + 400 * 77 / 192
    progress = min(1.0, max(0.0, (ms - peak) / (end - peak)))
    turn = 90 * math.sin(progress * math.pi / 2)
    alpha = 128 * max(0.0, min((ms - 1000) / (peak - 1000), 1 - progress))
    return turn, alpha


def check_frame(ms, rgb):
    require(len(rgb) == (WIDTH // STRIDE) * (HEIGHT // STRIDE) * 3, "wrong firework buffer size")

    def sample(angle, radius):
        # The C touch sits at x=0, y=-300+0.45*(450+300) in canvas coordinates.
        radians = math.radians(angle)
        x = int((WIDTH / 2 + radius * math.cos(radians)) / STRIDE)
        y = int((HEIGHT / 2 + 37.5 + radius * math.sin(radians)) / STRIDE)
        i = 3 * (y * (WIDTH // STRIDE) + x)
        return rgb[i:i + 3]

    turn, alpha = pose(ms)
    peak = 0
    for n, color in enumerate(COLORS):
        expected = [value * alpha / 255 for value in bytes.fromhex(color)]
        angle = turn + 30 * n
        for radius in RADII:
            observed = sample(angle, radius)
            error = max(abs(a - b) for a, b in zip(expected, observed))
            # Quantization occurs once when converting alpha to a byte and again when blending.
            require(error <= 2, f"{ms} ms: firework line {n} at radius {radius} has RGB {observed.hex()}")
            require(not any(sample(angle + 15, radius)), f"{ms} ms: unexpected color between rays")
            peak = max(peak, error)
    return peak


def check(work, urg, phira, line_samples, renderer, font):
    path = make_chart(work, urg)
    args = [path, *map(str, TIMES)]
    reference = json.loads(run(phira, work, *args))
    scene = json.loads(run(line_samples, work, *args))
    require(reference["lines"] == 11, "expected one lane, four touch helpers and six firework lines")
    result = compare_motion(TIMES, reference["lines"], scene, reference["motion"])
    for frame in scene:
        turn, alpha = pose(frame["ms"])
        for n, line in enumerate(frame["lines"][-6:]):
            require(abs(line["rotation"] + turn + 30 * n) < 0.0001, "unexpected firework rotation")
            require(abs(line["opacity"] * 255 - alpha) < 0.0001, "unexpected firework opacity")
    capture(path, work, renderer, font, STRIDE, TIMES)
    peak = max(check_frame(ms, (work / f"{ms}.rgb").read_bytes()) for ms in TIMES)
    samples = len(COLORS) * len(RADII) * len(TIMES)
    return {**result, "frames": len(TIMES), "rays": samples, "gaps": samples, "peak_rgb": round(peak, 6)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("urg", "phira", "line-samples", "render-pez", "font"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        paths = (args.urg, args.phira, args.line_samples, args.render_pez, args.font)
        result = check(Path(tmp), *(path.resolve(strict=True) for path in paths))
        print(json.dumps(result, sort_keys=True))


if __name__ == "__main__":
    main()
