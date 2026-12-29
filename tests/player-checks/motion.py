"""Compare the kit's exported line animations in the two runtimes, independently of the note checks."""

import cmath
import math

from reference import HOLDS, PEZ_ORIGIN, TRACKS, at
from verify import require


SAMPLE_MS = 25
# Bounds for the small kit at 1350 x 900. Phira accumulates height in single precision.
LIMITS = {"x": 0.0001, "y": 0.0001, "rotation": 0.0001, "opacity": 0.00001, "distance": 0.01}


def sample_times(track):
    """Use the hand-authored cues through the final onset or release, measured from beat zero."""
    onsets = TRACKS[track][-1]
    last = max(at(track, max(onsets)), max(end for _, end in HOLDS[track]))
    end = round((last - PEZ_ORIGIN[track]) * 1000)
    return [*range(0, end, SAMPLE_MS), end]


def phira_center(lines, index):
    """Compose local translations at a 3:2 aspect ratio, using Phira's resolved parent rotations."""
    def local(i):
        return complex(lines[i]["x"] * 675, lines[i]["y"] * 450)

    visited = {index}
    offset = local(index)
    result = 0j
    while lines[index]["parent"] is not None:
        index = lines[index]["parent"]
        require(type(index) is int and 0 <= index < len(lines), "invalid parent line")
        require(index not in visited, "cyclic parent lines")
        visited.add(index)
        rotation = math.radians(lines[index]["rotation"])
        result += offset * cmath.rect(1, rotation)
        offset = local(index)
    return result + offset


def compare_motion(times, count, urg, phira):
    """Check every requested sample, including invisible lines and multiple children of one line."""
    require(count > 0 and times and times[0] == 0, "missing motion reference")
    require(len(urg) == len(phira) == len(times), "missing or extra frames")
    peaks = dict.fromkeys(LIMITS, 0.0)
    origins = phira[0]["lines"]
    for ms, scene, reference in zip(times, urg, phira):
        require(scene["ms"] == reference["ms"] == ms, f"expected a frame at {ms} ms")
        lines = reference["lines"]
        require(len(scene["lines"]) == len(lines) == count, f"wrong line count at {ms} ms")
        for index, (line, other) in enumerate(zip(scene["lines"], lines)):
            label = f"line {index} at {ms} ms"
            center = phira_center(lines, index)
            require(math.isfinite(other["opacity"]), f"{label}: invalid opacity")
            # Phira uses counter-clockwise degrees and stores height relative to the half-height.
            # Only changes in height affect travel. Its origin may include a constant offset.
            values = {
                "x": center.real,
                "y": center.imag,
                "rotation": -other["rotation"],
                "opacity": max(0.0, min(1.0, other["opacity"])),
                "distance": (other["height"] - origins[index]["height"]) * 450,
            }
            for key, limit in LIMITS.items():
                delta = line[key] - values[key]
                if key == "rotation":
                    delta = (delta + 180) % 360 - 180
                require(abs(delta) <= limit, f"{label}: {key} URG={line[key]}, Phira={values[key]}")
                peaks[key] = max(peaks[key], abs(delta))
    return {"line_samples": len(times) * count, "peak_errors": {k: round(v, 9) for k, v in peaks.items()}}
