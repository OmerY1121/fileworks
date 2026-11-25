import struct
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ICONS = ROOT / "desktop/src-tauri/icons"
ICONS.mkdir(parents=True, exist_ok=True)


def chunk(kind, data):
    return (
        struct.pack(">I", len(data))
        + kind
        + data
        + struct.pack(">I", zlib.crc32(kind + data))
    )


def rounded(x, y, left, top, right, bottom, radius):
    if not (left <= x < right and top <= y < bottom):
        return False

    cx = min(max(x, left + radius), right - radius)
    cy = min(max(y, top + radius), bottom - radius)

    return (x - cx)**2 + (y - cy)**2 <= radius**2


def pixel(x, y):
    color = (0, 0, 0, 0)

    if rounded(x, y, 4, 4, 124, 124, 28):
        color = (53, 107, 213, 255)

    if 24 <= x < 104 and 38 <= y < 96:
        if y >= 49 or x < 51 or x < 51 + y - 38:
            color = (169, 201, 255, 255)

    if rounded(x, y, 24, 53, 104, 96, 5):
        color = (255, 255, 255, 255)

    if (
        rounded(x, y, 62, 65, 92, 70, 2)
        or rounded(x, y, 62, 77, 84, 82, 2)
    ):
        color = (53, 107, 213, 255)

    return bytes(color)


def make_png(size):
    raw = bytearray()

    for y in range(size):
        raw.append(0)

        for x in range(size):
            raw.extend(pixel(
                (x + 0.5) * 128 / size,
                (y + 0.5) * 128 / size,
            ))

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(
            ">IIBBBBB", size, size, 8, 6, 0, 0, 0
        ))
        + chunk(b"IDAT", zlib.compress(raw))
        + chunk(b"IEND", b"")
    )


sizes = [16, 32, 48, 64, 128, 256]
images = [(size, make_png(size)) for size in sizes]

offset = 6 + 16 * len(images)
directory = bytearray()
payload = bytearray()

for size, image in images:
    dimension = size if size < 256 else 0

    directory.extend(struct.pack(
        "<BBBBHHII",
        dimension, dimension,
        0, 0, 1, 32,
        len(image), offset,
    ))

    payload.extend(image)
    offset += len(image)

ico = (
    struct.pack("<HHH", 0, 1, len(images))
    + directory
    + payload
)

(ICONS / "icon.ico").write_bytes(ico)
(ICONS / "icon.png").write_bytes(images[-1][1])

for size in [32, 128, 256]:
    (ICONS / f"{size}x{size}.png").write_bytes(
        make_png(size)
    )

print("FileWorks application icons generated.")
