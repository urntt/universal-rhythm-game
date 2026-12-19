"""Draw an original 1350 by 900 calibration grid for checking centers, scale and cropping."""

from math import isqrt
from struct import pack
import zlib


def chunk(name, data):
    return pack(">I", len(data)) + name + data + pack(">I", zlib.crc32(name + data))


def grid_png():
    # The center and every 45th unit fall on integer pixels in URG's chart coordinates.
    width, height = 1350, 900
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
    header = pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b"")
