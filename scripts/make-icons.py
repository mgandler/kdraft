#!/usr/bin/env python3
"""Draws kdraft's application icon and writes it in the formats the
installers need: assets/icons/{32x32,128x128,256x256,512x512}.png,
kdraft.ico and kdraft.icns. Needs Python 3 with Pillow.

The picture is kdraft's own: a drawing sheet with a board outline, a
dimension line and a title block.
"""

from pathlib import Path

from PIL import Image, ImageDraw

OUT = Path(__file__).resolve().parents[1] / "assets" / "icons"
S = 4  # supersampling
N = 1024 * S

BLUE = (30, 78, 156, 255)
PAPER = (250, 250, 247, 255)
INK = (28, 33, 44, 255)
COPPER = (214, 122, 38, 255)
GREEN = (36, 122, 84, 255)


def u(v):
    """1024-grid units to pixels."""
    return round(v * S)


def draw():
    im = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    # Background tile.
    d.rounded_rectangle([u(64), u(64), u(960), u(960)], radius=u(200), fill=BLUE)
    # Sheet.
    d.rounded_rectangle([u(176), u(208), u(848), u(816)], radius=u(28), fill=PAPER)
    # Frame of the drawing sheet.
    d.rectangle([u(208), u(240), u(816), u(784)], outline=INK, width=u(10))
    # Title block.
    d.rectangle([u(560), u(676), u(816), u(784)], outline=INK, width=u(10))
    d.line([u(560), u(730), u(816), u(730)], fill=INK, width=u(8))
    d.line([u(690), u(730), u(690), u(784)], fill=INK, width=u(8))
    # Board: outline with a notch, two parts and four holes.
    board = [(272, 400), (592, 400), (592, 452), (664, 452), (664, 616), (272, 616)]
    d.polygon([(u(x), u(y)) for x, y in board], fill=GREEN)
    d.line([(u(x), u(y)) for x, y in board + board[:1]], fill=INK, width=u(10), joint="curve")
    for cx, cy in [(312, 440), (552, 440), (312, 576), (624, 576)]:
        d.ellipse([u(cx - 16), u(cy - 16), u(cx + 16), u(cy + 16)], fill=PAPER, outline=INK, width=u(6))
    d.rounded_rectangle([u(372), u(470), u(476), u(552)], radius=u(8), fill=INK)
    d.rounded_rectangle([u(520), u(500), u(590), u(540)], radius=u(6), fill=COPPER)
    # Dimension over the board: extension lines, line, arrow heads.
    y = 320
    for x in (272, 664):
        d.line([u(x), u(296), u(x), u(384)], fill=COPPER, width=u(8))
    d.line([u(272), u(y), u(664), u(y)], fill=COPPER, width=u(10))
    d.polygon([(u(272), u(y)), (u(316), u(y - 20)), (u(316), u(y + 20))], fill=COPPER)
    d.polygon([(u(664), u(y)), (u(620), u(y - 20)), (u(620), u(y + 20))], fill=COPPER)
    return im.resize((1024, 1024), Image.LANCZOS)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    big = draw()
    for n in (32, 128, 256, 512):
        big.resize((n, n), Image.LANCZOS).save(OUT / f"{n}x{n}.png", optimize=True)
    big.save(OUT / "kdraft.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    big.save(OUT / "kdraft.icns")
    print("wrote", ", ".join(sorted(p.name for p in OUT.iterdir())))


if __name__ == "__main__":
    main()
