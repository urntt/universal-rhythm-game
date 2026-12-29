"""Compare URG note rectangles with pixels read from Phira's chart renderer on an isolated X display."""

from collections import Counter
import json
import math
import os
import signal
from struct import pack
import subprocess
import wave
import zlib

from grid import HEIGHT, WIDTH, chunk
from motion import sample_times
from verify import require


COLORS = {"tap": (234, 33, 33), "hold": (39, 195, 85), "drag": (27, 106, 248), "flick": (222, 27, 244)}
KINDS = {bytes(rgb): kind for kind, rgb in COLORS.items()}
STRIDE = 5
MARGIN = 1.0
SPRITE_WIDTH = 128
STRIP = 16
COLUMNS = WIDTH // STRIDE
ROWS = HEIGHT // STRIDE


def render_times(track):
    """Sample throughout playback, with extra frames at a hold, a moving child and a tempo change."""
    extra = (1000, 1500, 5800, 6360, 6420) if track == "rpe" else (450, 500, 550, 9450, 9500, 9550, 13320)
    return sorted(set(range(120, sample_times(track)[-1], 250)).union(extra))


def rectangle(width, height, rgb):
    """Generate an opaque constant-color RGBA texture using only the standard library."""
    header = pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    row = b"\0" + bytes((*rgb, 255)) * width
    chunks = chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(row * height)) + chunk(b"IEND", b"")
    return b"\x89PNG\r\n\x1a\n" + chunks


def prepare_skin(work):
    """Satisfy the renderer's resource loader with solid shapes and short silent sound effects."""
    folders = {"rank": "F C B A S V FC phi", "mod": "flip_x fade_out fade_in nightcore rainbow autoplay no-shader"}
    blank = rectangle(16, 16, (255, 255, 255))
    for name, icons in folders.items():
        folder = work / name
        folder.mkdir()
        for icon in icons.split():
            (folder / f"{icon}.png").write_bytes(blank)
    for icon in ("back", "retry", "resume", "proceed"):
        (work / f"{icon}.png").write_bytes(blank)
    skin = work / "respack"
    skin.mkdir()
    for kind, color in COLORS.items():
        stem = "click" if kind == "tap" else kind
        texture = rectangle(SPRITE_WIDTH, STRIP * (6 if kind == "hold" else 1), color)
        for suffix in ("", "_mh"):
            (skin / f"{stem}{suffix}.png").write_bytes(texture)
    (skin / "hit_fx.png").write_bytes(blank)
    (skin / "info.yml").write_text(
        "name: URG Geometry\nauthor: URG\ndescription: Test rectangles\nhitFx: [1, 1]\nhideParticles: true\n"
        f"holdAtlas: [{STRIP}, {STRIP}]\nholdAtlasMH: [{STRIP}, {STRIP}]\n",
        encoding="utf-8",
    )
    for stem in ("click", "drag", "flick", "ending"):
        with wave.open(str(skin / f"{stem}.wav"), "wb") as output:
            output.setparams((2, 2, 48000, 0, "NONE", "NONE"))
            output.writeframes(b"\0" * 1920)
    (work / "alsa.conf").write_text("pcm.!default { type null }\n", encoding="utf-8")


def footprints(notes):
    """Predict color samples strictly inside a single URG note, skipping mixed and edge pixels."""
    cells = {}
    for note in notes:
        angle = math.radians(note["rotation"])
        c, s = math.cos(angle), math.sin(angle)
        cx, cy = note["x"] + WIDTH / 2, note["y"] + HEIGHT / 2
        half_width = note["width"] / 2
        thickness = note["height"] * STRIP / SPRITE_WIDTH
        hold = note["hold"]
        if hold:
            bottom = -thickness if hold["head"] else 0
            top = hold["length"] + thickness
        else:
            bottom, top = -thickness / 2, thickness / 2
        radius = max(top, -bottom) + MARGIN
        hx = abs(c) * (half_width + MARGIN) + abs(s) * radius
        hy = abs(s) * (half_width + MARGIN) + abs(c) * radius
        for j in range(max(0, math.floor((cy - hy) / STRIDE)), min(ROWS, math.ceil((cy + hy) / STRIDE))):
            dy = (j + 0.5) * STRIDE - cy
            for i in range(max(0, math.floor((cx - hx) / STRIDE)), min(COLUMNS, math.ceil((cx + hx) / STRIDE))):
                dx = (i + 0.5) * STRIDE - cx
                along, above = dx * c - dy * s, dx * s + dy * c
                if note["mirrored"]:
                    above = -above
                inside = min(half_width - abs(along), above - bottom, top - above)
                if inside < -MARGIN:
                    continue
                index = j * COLUMNS + i
                known = inside > MARGIN and note["opacity"] == 1 and index not in cells
                cells[index] = note["kind"] if known else None
    return cells


def sampled_pixels(frame, rgb):
    """Yield each unambiguous grid cell and its expected and rendered sprite colors."""
    require(len(rgb) == COLUMNS * ROWS * 3, "wrong pixel buffer size")
    expected = footprints(frame["notes"])
    for cell in range(COLUMNS * ROWS):
        wanted = expected.get(cell, "empty")
        if wanted is None:
            continue
        offset = cell * 3
        yield cell, wanted, KINDS.get(rgb[offset:offset + 3], "empty")


def compare_frame(frame, rgb):
    """Require the right sprite color at interior points and no stray sprite colors outside."""
    counts = Counter()
    for cell, wanted, actual in sampled_pixels(frame, rgb):
        if wanted != actual:
            x = (cell % COLUMNS + 0.5) * STRIDE
            y = (cell // COLUMNS + 0.5) * STRIDE
            raise ValueError(f"{frame['ms']} ms, sample ({x}, {y}) from bottom left: expected {wanted}, got {actual}")
        counts[wanted] += 1
    return counts


def check_pixels(track, path, work, line_samples, renderer, font):
    times = render_times(track)
    args = [line_samples, "--sprites", path, *map(str, times)]
    frames = json.loads(subprocess.check_output(args, cwd=work, timeout=30))
    require([frame["ms"] for frame in frames] == times, "wrong sprite sample times")
    capture(path, work, renderer, font, STRIDE, times)
    counts = Counter()
    for frame in frames:
        counts.update(compare_frame(frame, (work / f"{frame['ms']}.rgb").read_bytes()))
    require(counts["empty"] and counts["tap"] and counts["drag"] and counts["hold"], "missing sprite samples")
    if track == "rpe":
        require(counts["flick"], "missing flick samples")
    return {"frames": len(frames), "pixels": counts, "excluded": len(frames) * COLUMNS * ROWS - sum(counts.values())}


def capture(path, work, renderer, font, stride, times, *, options=()):
    prepare_skin(work)
    # Only the rendering process uses the null sound device. Do not connect to the user's desktop.
    env = dict(os.environ, ALSA_CONFIG_PATH=str(work / "alsa.conf"), LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="3")
    server = f"-screen 0 {WIDTH}x{HEIGHT}x24 -nolisten tcp +extension GLX"
    command = ["xvfb-run", "-a", "-s", server, renderer, path, font, str(stride), *options, *map(str, times)]
    with subprocess.Popen(
        command, cwd=work, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, start_new_session=True
    ) as process:
        try:
            _, errors = process.communicate(timeout=60)
        except (subprocess.TimeoutExpired, KeyboardInterrupt):
            # The shell, X server and renderer belong to the session created just for this call.
            os.killpg(process.pid, signal.SIGKILL)
            process.communicate()
            raise
        if process.returncode:
            detail = errors[:1024].decode("utf-8", errors="replace")
            raise ValueError(f"rendering failed ({process.returncode}): {detail}")
