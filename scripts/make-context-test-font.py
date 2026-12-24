#!/usr/bin/env python3
"""Make corpus/fonts/LongContext-Test.ttf, with fontTools: a font whose rules
reach over 24 letters, to check that a line is shaped as if it were alone
(docs/DECISIONS.md D40).

Its glyphs are boxes for `a`, `b`, `x`, `y` and the space. Two rules (`calt`)
change an `a` with 24 `b`s after it, or before it. In the ligatures `xa` and
`ay` (`liga`, which comes first) there is no `a`, so the rules apply only if a
line starts or ends inside a ligature: with nothing near the break, or near
the 24 letters, to show it.

    scripts/make-context-test-font.py

The font is committed; rerun this only to change it, and update the SHA-256
sum in corpus/fonts/README.md.
"""

import hashlib
import io
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

OUT = Path(__file__).resolve().parent.parent / "corpus" / "fonts" / "LongContext-Test.ttf"
REACH = 24
ADVANCES = {
    ".notdef": 500,
    "space": 300,
    "a": 500,
    "b": 400,
    "x": 450,
    "y": 550,
    "a.first": 700,
    "a.last": 800,
    "x_a": 900,
    "a_y": 1000,
}
FEATURES = f"""
languagesystem DFLT dflt;
languagesystem latn dflt;
feature liga {{
    sub x a by x_a;
    sub a y by a_y;
}} liga;
feature calt {{
    sub a' {"b " * REACH} by a.first;
    sub {"b " * REACH} a' by a.last;
}} calt;
"""


def box(width):
    pen = TTGlyphPen(None)
    pen.moveTo((50, 0))
    pen.lineTo((50, 500))
    pen.lineTo((width - 50, 500))
    pen.lineTo((width - 50, 0))
    pen.closePath()
    return pen.glyph()


def main():
    builder = FontBuilder(1000, isTTF=True)
    builder.setupGlyphOrder(list(ADVANCES))
    builder.setupCharacterMap({0x20: "space", **{ord(c): c for c in "abxy"}})
    empty = TTGlyphPen(None).glyph()
    builder.setupGlyf({n: empty if n == "space" else box(w) for n, w in ADVANCES.items()})
    builder.setupHorizontalMetrics({n: (w, 0 if n == "space" else 50) for n, w in ADVANCES.items()})
    builder.setupHorizontalHeader(ascent=800, descent=-200)
    builder.setupNameTable({"familyName": "Long Context Test", "styleName": "Regular"})
    builder.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200)
    builder.setupPost()
    builder.addOpenTypeFeatures(FEATURES)
    # Fixed timestamps, so a rerun gives the same bytes.
    font = builder.font
    font["head"].created = font["head"].modified = 0
    font.recalcTimestamp = False
    buf = io.BytesIO()
    font.save(buf)
    data = buf.getvalue()
    OUT.write_bytes(data)
    print(f"{OUT.name}: {len(data)} bytes, sha256 {hashlib.sha256(data).hexdigest()}")


if __name__ == "__main__":
    main()
