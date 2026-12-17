#!/usr/bin/env python3
"""Writes kdraft's own test boards with embedded files into
fixtures/embedded/.

A `.kicad_pcb` of KiCad 9 or newer can carry files inside it:

    (embedded_files (file (name "a.kicad_wks") (type worksheet)
      (data
    |<base64, 76 columns>
    ...|
      )(checksum "<32 hex>")))

The payload is the file zstd-compressed (KiCad uses level 15) and then
base64 encoded; the checksum is a 128-bit MurmurHash3 of the
decompressed bytes with seed 0xABBA2345. This script writes the same
form: it compresses with the system's libzstd through ctypes and
computes the MurmurHash3 here, so the fixtures look like KiCad's output
byte for byte in everything but the compressed bytes themselves (which
any zstd version may encode differently).

The sheets embedded are kdraft's own (fixtures/embedded/*.kicad_wks).

Run from the repository root:  python3 scripts/make-embedded-fixture.py
"""

import base64
import ctypes
import ctypes.util
import os
import struct

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
OUT = os.path.join(ROOT, "fixtures", "embedded")
SEED = 0xABBA2345


def zstd_compress(data, level=15):
    name = ctypes.util.find_library("zstd") or "libzstd.so.1"
    lib = ctypes.CDLL(name)
    lib.ZSTD_compressBound.restype = ctypes.c_size_t
    lib.ZSTD_compress.restype = ctypes.c_size_t
    cap = lib.ZSTD_compressBound(ctypes.c_size_t(len(data)))
    buf = ctypes.create_string_buffer(cap)
    n = lib.ZSTD_compress(buf, ctypes.c_size_t(cap), data,
                          ctypes.c_size_t(len(data)), ctypes.c_int(level))
    if lib.ZSTD_isError(ctypes.c_size_t(n)):
        raise RuntimeError("zstd compression failed")
    return buf.raw[:n]


def mmh3_128(data, seed=SEED):
    """MurmurHash3 x64 128, as KiCad's MMH3_HASH writes it."""
    def rotl(x, r):
        return ((x << r) | (x >> (64 - r))) & 0xFFFFFFFFFFFFFFFF

    def fmix(k):
        k &= 0xFFFFFFFFFFFFFFFF
        k ^= k >> 33
        k = (k * 0xFF51AFD7ED558CCD) & 0xFFFFFFFFFFFFFFFF
        k ^= k >> 33
        k = (k * 0xC4CEB9FE1A85EC53) & 0xFFFFFFFFFFFFFFFF
        k ^= k >> 33
        return k

    c1, c2 = 0x87C37B91114253D5, 0x4CF5AD432745937F
    h1 = h2 = seed & 0xFFFFFFFFFFFFFFFF
    n = len(data)
    blocks = n // 16
    for i in range(blocks):
        k1, k2 = struct.unpack_from("<QQ", data, i * 16)
        k1 = (k1 * c1) & 0xFFFFFFFFFFFFFFFF
        k1 = rotl(k1, 31)
        k1 = (k1 * c2) & 0xFFFFFFFFFFFFFFFF
        h1 ^= k1
        h1 = rotl(h1, 27)
        h1 = (h1 + h2) & 0xFFFFFFFFFFFFFFFF
        h1 = (h1 * 5 + 0x52DCE729) & 0xFFFFFFFFFFFFFFFF
        k2 = (k2 * c2) & 0xFFFFFFFFFFFFFFFF
        k2 = rotl(k2, 33)
        k2 = (k2 * c1) & 0xFFFFFFFFFFFFFFFF
        h2 ^= k2
        h2 = rotl(h2, 31)
        h2 = (h2 + h1) & 0xFFFFFFFFFFFFFFFF
        h2 = (h2 * 5 + 0x38495AB5) & 0xFFFFFFFFFFFFFFFF
    tail = data[blocks * 16:]
    k1 = k2 = 0
    for i, b in enumerate(tail):
        if i < 8:
            k1 |= b << (8 * i)
        else:
            k2 |= b << (8 * (i - 8))
    if len(tail) > 8:
        k2 = (k2 * c2) & 0xFFFFFFFFFFFFFFFF
        k2 = rotl(k2, 33)
        k2 = (k2 * c1) & 0xFFFFFFFFFFFFFFFF
        h2 ^= k2
    if tail:
        k1 = (k1 * c1) & 0xFFFFFFFFFFFFFFFF
        k1 = rotl(k1, 31)
        k1 = (k1 * c2) & 0xFFFFFFFFFFFFFFFF
        h1 ^= k1
    h1 ^= n
    h2 ^= n
    h1 = (h1 + h2) & 0xFFFFFFFFFFFFFFFF
    h2 = (h2 + h1) & 0xFFFFFFFFFFFFFFFF
    h1 = fmix(h1)
    h2 = fmix(h2)
    h1 = (h1 + h2) & 0xFFFFFFFFFFFFFFFF
    h2 = (h2 + h1) & 0xFFFFFFFFFFFFFFFF
    return "%016x%016x" % (h1, h2)


def block(name, kind, raw, payload=None, checksum=None, with_data=True):
    """One `(file ...)` node as KiCad writes it."""
    if payload is None:
        payload = base64.b64encode(zstd_compress(raw)).decode()
    lines = [payload[i:i + 76] for i in range(0, len(payload), 76)]
    out = ['\t\t(file\n\t\t\t(name "%s")\n\t\t\t(type %s)' % (name, kind)]
    if with_data:
        body = "\n".join(lines)
        out.append("\n\t\t\t(data\n|%s|\n\t\t\t)" % body)
    if checksum is None:
        checksum = mmh3_128(raw)
    out.append('\n\t\t\t(checksum "%s")\n\t\t)' % checksum)
    return "".join(out)


def board(base, files):
    """Puts an `(embedded_files ...)` block before the last `)`."""
    text = open(base).read().rstrip()
    assert text.endswith(")")
    body = "\n".join(files)
    return "%s\n\t(embedded_files\n%s\n\t)\n)\n" % (text[:-1].rstrip(), body)


SHEET_A = """(kicad_wks (version 20210606) (generator pl_editor)
(setup (textsize 1.5 1.5)(linewidth 0.15)(textlinewidth 0.15)
(left_margin 10)(right_margin 10)(top_margin 10)(bottom_margin 10))
(rect (name "") (start 0 0 ltcorner) (end 0 0) (repeat 2) (incrx 2) (incry 2))
(tbtext "EMBEDDED SHEET A" (name "") (pos 100 10) (font (size 3 3) bold))
(tbtext "${TITLE}" (name "") (pos 100 16))
)
"""

SHEET_B = """(kicad_wks (version 20210606) (generator pl_editor)
(setup (textsize 1.5 1.5)(linewidth 0.15)(textlinewidth 0.15)
(left_margin 10)(right_margin 10)(top_margin 10)(bottom_margin 10))
(rect (name "") (start 0 0 ltcorner) (end 0 0) (repeat 2) (incrx 2) (incry 2))
(tbtext "EMBEDDED SHEET B" (name "") (pos 100 10) (font (size 3 3)))
)
"""


def main():
    os.makedirs(OUT, exist_ok=True)
    base = os.path.join(ROOT, "fixtures", "kicad10-minimal.kicad_pcb")
    for name, text in [("sheet-a.kicad_wks", SHEET_A), ("sheet-b.kicad_wks", SHEET_B)]:
        with open(os.path.join(OUT, name), "w") as f:
            f.write(text)
    a, b = SHEET_A.encode(), SHEET_B.encode()

    # One worksheet: the ordinary case (a board handed over alone).
    with open(os.path.join(OUT, "one-sheet.kicad_pcb"), "w") as f:
        f.write(board(base, [block("sheet-a.kicad_wks", "worksheet", a)]))

    # Several files of mixed types, two of them worksheets.
    model = b"ISO-10303-21;\nHEADER;\n/* a stand-in, not a real STEP model */\nENDSEC;\nEND-ISO-10303-21;\n" * 64
    with open(os.path.join(OUT, "many-files.kicad_pcb"), "w") as f:
        f.write(board(base, [
            block("sheet-a.kicad_wks", "worksheet", a),
            block("sheet-b.kicad_wks", "worksheet", b),
            block("part.step", "model", model),
            block("Some Font.ttf", "font", b"\x00\x01\x00\x00\xff not really a font"),
            block("note.txt", "future_kind", b"a type this kdraft does not know"),
        ]))

    # Damaged: base64 that is not base64, data that is not zstd, a file
    # without data, and a name that is missing.
    with open(os.path.join(OUT, "damaged.kicad_pcb"), "w") as f:
        f.write(board(base, [
            block("bad-base64.kicad_wks", "worksheet", a,
                  payload="not*base64*at*all" * 4, checksum="0" * 32),
            block("bad-zstd.kicad_wks", "worksheet", a,
                  payload=base64.b64encode(b"hello, this is not zstd").decode(),
                  checksum="0" * 32),
            block("no-data.kicad_wks", "worksheet", a, with_data=False),
            block("sheet-a.kicad_wks", "worksheet", a),
        ]))


if __name__ == "__main__":
    main()
