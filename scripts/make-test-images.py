#!/usr/bin/env python3
"""Writes kdraft's own small test pictures into fixtures/images/.

Needs Pillow (PNG, JPEG, GIF, WebP). The SVG files are written as text.
Every picture has flat areas at known places so that tests can check
pixels in the rendered output:

- halves.png   40 x 20 px, 200 dpi (pHYs): left half red, right half blue
- plain.png    96 x 48 px, no density: grey with a black 8 px border
- photo.jpg    64 x 32 px, 150 dpi (JFIF): left half green, right half white
- frame.gif    16 x 16 px: red
- tile.webp    16 x 16 px: lossless, green
- shapes.svg   40 x 20 mm: red square on the left, blue ring on the right,
               and a text in IBM Plex Sans
- gradient.svg 40 x 20 mm: a gradient on the left (rasterised), a black
               square on the right (vector)
- missing-font.svg: a text in a font family nobody has

Run from the repository root:  python3 scripts/make-test-images.py
"""

import os

from PIL import Image, ImageDraw

OUT = os.path.join(os.path.dirname(__file__), "..", "fixtures", "images")


def main():
    os.makedirs(OUT, exist_ok=True)

    im = Image.new("RGB", (40, 20), (0, 0, 255))
    ImageDraw.Draw(im).rectangle([0, 0, 19, 19], fill=(255, 0, 0))
    im.save(os.path.join(OUT, "halves.png"), dpi=(200, 200))

    im = Image.new("RGB", (96, 48), (0, 0, 0))
    ImageDraw.Draw(im).rectangle([8, 8, 87, 39], fill=(128, 128, 128))
    im.save(os.path.join(OUT, "plain.png"))

    im = Image.new("RGB", (64, 32), (255, 255, 255))
    ImageDraw.Draw(im).rectangle([0, 0, 31, 31], fill=(0, 160, 0))
    im.save(os.path.join(OUT, "photo.jpg"), quality=90, dpi=(150, 150))

    Image.new("RGB", (16, 16), (255, 0, 0)).save(os.path.join(OUT, "frame.gif"))
    Image.new("RGB", (16, 16), (0, 200, 0)).save(
        os.path.join(OUT, "tile.webp"), lossless=True
    )

    with open(os.path.join(OUT, "shapes.svg"), "w") as f:
        f.write(
            '<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" '
            'viewBox="0 0 40 20">\n'
            '  <rect x="2" y="2" width="16" height="16" fill="#ff0000"/>\n'
            '  <circle cx="30" cy="10" r="6" fill="none" stroke="#0000ff" '
            'stroke-width="2"/>\n'
            '  <text x="20" y="19" font-family="IBM Plex Sans" font-size="2" '
            'text-anchor="middle">kdraft</text>\n'
            "</svg>\n"
        )
    with open(os.path.join(OUT, "gradient.svg"), "w") as f:
        f.write(
            '<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" '
            'viewBox="0 0 40 20">\n'
            "  <defs><linearGradient id=\"g\"><stop offset=\"0\" stop-color=\"#ff0000\"/>"
            '<stop offset="1" stop-color="#0000ff"/></linearGradient></defs>\n'
            '  <rect x="2" y="2" width="16" height="16" fill="url(#g)"/>\n'
            '  <rect x="22" y="2" width="16" height="16" fill="#000000"/>\n'
            "</svg>\n"
        )
    with open(os.path.join(OUT, "missing-font.svg"), "w") as f:
        f.write(
            '<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="10mm" '
            'viewBox="0 0 40 10">\n'
            '  <text x="2" y="8" font-family="Nonexistent Font Family" '
            'font-size="6">Abc</text>\n'
            "</svg>\n"
        )


if __name__ == "__main__":
    main()
