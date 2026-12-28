"""Draws the helper's icon: three sound bars on a blue disc."""
import struct
import zlib
from pathlib import Path


def pixel(x, y):
    # x, y run from -1 to 1.
    if x * x + y * y > 1:
        return (0, 0, 0, 0)
    for centre, height in ((-0.4, 0.3), (0.0, 0.6), (0.4, 0.42)):
        if abs(x - centre) < 0.11 and abs(y) < height:
            return (255, 255, 255, 255)
    return (30, 100, 200, 255)


def png(size):
    def colour(col, row):
        # Four samples a pixel, to smooth the edges.
        samples = [
            pixel((col + dx) / size * 2 - 1, (row + dy) / size * 2 - 1)
            for dx in (0.25, 0.75)
            for dy in (0.25, 0.75)
        ]
        solid = [s for s in samples if s[3]]
        if not solid:
            return (0, 0, 0, 0)
        return tuple(sum(s[i] for s in solid) // len(solid) for i in range(3)) + (255 * len(solid) // 4,)

    rows = b"".join(
        b"\0" + bytes(v for col in range(size) for v in colour(col, row)) for row in range(size)
    )

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


sizes = (32, 16, 48, 256)
images = [png(s) for s in sizes]
offset = 6 + 16 * len(sizes)
entries = b""
for size, image in zip(sizes, images):
    entries += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(image), offset)
    offset += len(image)
out = Path(__file__).parent.parent / "crates/host/icons/icon.ico"
out.write_bytes(struct.pack("<HHH", 0, 1, len(sizes)) + entries + b"".join(images))
