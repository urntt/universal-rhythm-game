"""Draw an original 1350 by 900 calibration grid for checking centers, scale and cropping."""

import argparse
from hashlib import sha256
from math import isqrt
from pathlib import Path
from struct import pack
import zlib


WIDTH, HEIGHT = 1350, 900
GRID_SHA256 = "f0fb60d5785bfdcdb0b6ba0876f84a115b32bd85d3c12b36eb5d7c3ba22b171e"


def chunk(name, data):
    return pack(">I", len(data)) + name + data + pack(">I", zlib.crc32(name + data))


def pixels():
    # The center and every 45th unit fall on integer pixels in URG's chart coordinates.
    width, height = WIDTH, HEIGHT
    rows = bytearray()
    for y in range(height):
        dy = abs(y - height // 2)
        color = bytes((11 + dy // 90, 21 + dy // 50, 35 + dy // 36))
        row = bytearray(color * width)
        if dy % 45 == 0:
            row[:] = (b"\x23\x45\x55" if dy % 225 == 0 else b"\x19\x30\x43") * width
        for x in range(0, width, 45):
            row[3 * x:3 * x + 3] = b"\x23\x45\x55" if x % 225 == 0 else b"\x19\x30\x43"
        # A blue vertical axis and orange horizontal axis distinguish display directions.
        center = width // 2
        row[3 * center:3 * (center + 1)] = b"\x3c\x9b\xb7"
        if dy == 0:
            row[:] = b"\xa7\x64\x37" * width
        for radius in (90, 225, 405):
            if dy <= radius + 1:
                # Fill a full annulus. Plotting only the endpoints leaves gaps near the top and bottom.
                outer = isqrt((radius + 1) ** 2 - dy ** 2)
                inner = isqrt(max(0, (radius - 1) ** 2 - dy ** 2))
                for start in (center - outer, center + inner):
                    span = outer - inner + 1
                    row[3 * start:3 * (start + span)] = b"\x31\x60\x71" * span
        rows.append(0)
        rows.extend(row)
    return rows


PNG_HEADER = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", pack(">IIBBBBB", WIDTH, HEIGHT, 8, 2, 0, 0, 0))
PNG_END = chunk(b"IEND", b"")


def png(compressed):
    return PNG_HEADER + chunk(b"IDAT", compressed) + PNG_END


def grid_png():
    """Load the original compressed bytes so an identical picture yields the same review key on every host."""
    data = Path(__file__).with_name("grid.png").read_bytes()
    if sha256(data).hexdigest() != GRID_SHA256:
        raise ValueError("calibration grid checksum mismatch")
    # This fixture has one IDAT. Check its framing and every scanline against the procedural reference.
    idat = data[len(PNG_HEADER):-len(PNG_END)]
    compressed = idat[8:-4]  # Exclude the length, chunk type and CRC.
    if data != png(compressed) or zlib.decompress(compressed) != pixels():
        raise ValueError("calibration grid differs from the reference")
    return data


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="New PNG path for comparison")
    path = parser.parse_args().output
    encoded = png(zlib.compress(pixels(), 9))
    with path.open("xb") as target:
        target.write(encoded)
    print(f"{sha256(encoded).hexdigest()}  {path.name}")
