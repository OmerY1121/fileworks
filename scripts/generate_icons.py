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


# Back to front, on a 128-unit canvas. The paper, brass pocket and dark
# maker's mark use strong silhouettes at the smallest Windows icon size.
LAYERS = [
    ([(8, 32), (14, 26), (47, 26), (60, 37), (113, 37), (119, 43),
      (119, 101), (111, 111), (13, 111), (8, 104)], (24, 44, 59), (11, 24, 35)),
    ([(12, 32), (47, 32), (57, 43), (114, 43), (114, 102), (12, 102)],
     (74, 117, 137), (27, 66, 89)),
    ([(37, 17), (82, 17), (103, 38), (103, 82), (37, 82)],
     (34, 58, 66), (21, 41, 51)),
    ([(41, 21), (80, 21), (99, 40), (99, 80), (41, 80)],
     (255, 247, 215), (216, 194, 155)),
    ([(80, 21), (99, 40), (80, 40)], (176, 157, 125), (200, 185, 145)),
    ([(49, 35), (71, 35), (71, 39), (49, 39)], (159, 141, 107), (159, 141, 107)),
    ([(49, 45), (87, 45), (87, 49), (49, 49)], (159, 141, 107), (159, 141, 107)),
    ([(17, 55), (120, 55), (122, 61), (109, 108), (103, 114), (15, 114), (8, 108)],
     (57, 43, 34), (35, 27, 25)),
    ([(20, 60), (117, 60), (105, 106), (101, 110), (15, 110), (13, 107)],
     (247, 205, 116), (171, 111, 44)),
    ([(22, 62), (115, 62), (114, 66), (21, 66)], (255, 232, 163), (255, 232, 163)),
    ([(44, 71), (82, 71), (82, 79), (55, 79), (55, 86), (74, 86), (74, 94),
      (55, 94), (55, 103), (44, 103)], (47, 67, 71), (27, 44, 50)),
]


def prepare_layer(points, top, bottom):
    ys = [point[1] for point in points]
    edges = tuple(zip(points, points[1:] + points[:1]))
    return min(ys), max(ys), edges, top, bottom


def paint(size):
    # Supersample small icons, keeping the generator dependency-free.
    samples = 4 if size <= 64 else 2
    resolution = size * samples
    scale = 128 / resolution
    layers = [prepare_layer(*layer) for layer in LAYERS]
    pixels = bytearray(resolution * resolution * 4)
    for row in range(resolution):
        y = (row + 0.5) * scale
        for low, high, edges, top, bottom in layers:
            if not low <= y < high:
                continue
            crossings = sorted(
                x1 + (x2 - x1) * (y - y1) / (y2 - y1)
                for (x1, y1), (x2, y2) in edges
                if min(y1, y2) <= y < max(y1, y2)
            )
            fraction = (y - low) / (high - low)
            rgba = bytes([round(a + (b - a) * fraction) for a, b in zip(top, bottom)] + [255])
            for first, last in zip(crossings[::2], crossings[1::2]):
                begin = max(0, round(first / scale))
                end = min(resolution, round(last / scale))
                offset = 4 * (row * resolution + begin)
                pixels[offset:offset + 4 * (end - begin)] = rgba * (end - begin)
    return pixels, samples, resolution


def make_png(size):
    pixels, samples, resolution = paint(size)
    raw = bytearray()
    for y in range(size):
        raw.append(0)
        for x in range(size):
            red = green = blue = count = 0
            for row in range(y * samples, (y + 1) * samples):
                for col in range(x * samples, (x + 1) * samples):
                    offset = 4 * (row * resolution + col)
                    r, g, b, alpha = pixels[offset:offset + 4]
                    if alpha:
                        red += r
                        green += g
                        blue += b
                        count += 1
            raw.extend((round(red / count), round(green / count), round(blue / count),
                        round(255 * count / samples**2)) if count else (0, 0, 0, 0))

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
(ROOT / "desktop/ui/fileworks-mark.png").write_bytes(dict(images)[128])

for size in [32, 128, 256]:
    (ICONS / f"{size}x{size}.png").write_bytes(
        make_png(size)
    )

print("FileWorks application icons generated.")
