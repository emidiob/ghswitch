"""Disegna tutte le icone dell'app da un'unica griglia di 16×16 pixel.

Un ramo git: da un computer partono strade per account diversi.
Uso: python3 draw.py   (serve `iconutil`, quindi un Mac)
"""
import os, struct, subprocess, tempfile, zlib

ART = """
................
..####....####..
..#..#....#..#..
..#..#....#..#..
..####....####..
...##......##...
...##......##...
...##.....###...
...#########....
...########.....
...##...........
..####..........
..#..#..........
..#..#..........
..####..........
................
""".split()
# A 16 punti la griglia intera non ci sta: stesso disegno, in 10×10.
SMALL = """
.###...###
.#.#...#.#
.###...###
..#.....#.
..#.....#.
..#######.
..#.......
.###......
.#.#......
.###......
""".split()
TILE, INK = (0x1F, 0x6F, 0xEB), (0xFF, 0xFF, 0xFF)
here = os.path.dirname(os.path.abspath(__file__))


def runs(art):
    for y, row in enumerate(art):
        x = 0
        while x < len(row):
            n = 0
            while x + n < len(row) and row[x + n] == "#":
                n += 1
            if n:
                yield x, y, n
            x += n + 1


def path(art, scale=1, dx=0, dy=0):
    return "".join(f"M{x*scale+dx} {y*scale+dy}h{n*scale}v{scale}h-{n*scale}z" for x, y, n in runs(art))


def png(size, pixel):
    raw = b"".join(b"\0" + b"".join(bytes(pixel(x, y)) for x in range(size)) for y in range(size))
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def app(size):
    """La mattonella con gli angoli tondi; i pixel del disegno cadono sempre su pixel interi."""
    art = SMALL if size < 32 else ART
    side = size if size < 32 else size * 824 / 1024
    radius, lo = side * 186 / 824, (size - side) / 2
    unit = 1 if size < 32 else max(1, round(size * 640 / 1024 / len(art)))
    start = (size - unit * len(art)) // 2

    def cover(x, y):  # quanto del pixel sta dentro la mattonella
        hit = 0
        for i in range(4):
            for j in range(4):
                px, py = x + (i + .5) / 4 - lo, y + (j + .5) / 4 - lo
                if 0 <= px <= side and 0 <= py <= side:
                    dx, dy = max(radius - px, px - side + radius, 0), max(radius - py, py - side + radius, 0)
                    hit += dx * dx + dy * dy <= radius * radius
        return hit

    def pixel(x, y):
        ax, ay = (x - start) // unit, (y - start) // unit
        if 0 <= ax < len(art) and 0 <= ay < len(art) and art[ay][ax] == "#":
            return (*INK, 255)
        return (*TILE, cover(x, y) * 255 // 16)
    return png(size, pixel)


def tray(size=44, unit=2):
    start = (size - unit * 16) // 2

    def pixel(x, y):
        ax, ay = (x - start) // unit, (y - start) // unit
        return (0, 0, 0, 255 if 0 <= ax < 16 and 0 <= ay < 16 and ART[ay][ax] == "#" else 0)
    return png(size, pixel)


def save(name, data):
    with open(os.path.join(here, name), "wb") as f:
        f.write(data)


sizes = {n: app(n) for n in (16, 32, 48, 64, 128, 256, 512, 1024)}
save("32x32.png", sizes[32])
save("128x128.png", sizes[128])
save("128x128@2x.png", sizes[256])
save("icon.png", sizes[512])
save("tray.png", tray())
save("icon.svg", f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" shape-rendering="crispEdges">\n  <rect x="100" y="100" width="824" height="824" rx="186" fill="#1f6feb" shape-rendering="auto"/>\n  <path fill="#ffffff" d="{path(ART, 40, 192, 192)}"/>\n</svg>\n'.encode())
save("tray.svg", f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 44 44" shape-rendering="crispEdges">\n  <path d="{path(ART, 2, 6, 6)}"/>\n</svg>\n'.encode())

with tempfile.TemporaryDirectory(suffix=".iconset") as folder:
    for n in (16, 32, 128, 256, 512):
        for suffix, px in (("", n), ("@2x", n * 2)):
            with open(f"{folder}/icon_{n}x{n}{suffix}.png", "wb") as f:
                f.write(sizes[px])
    subprocess.run(["iconutil", "-c", "icns", folder, "-o", os.path.join(here, "icon.icns")], check=True)

ico = [16, 32, 48, 64, 256]
head, body, offset = struct.pack("<HHH", 0, 1, len(ico)), b"", 6 + 16 * len(ico)
for n in ico:
    head += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(sizes[n]), offset + len(body))
    body += sizes[n]
save("icon.ico", head + body)
if __name__ == "__main__":
    print(path(ART))
