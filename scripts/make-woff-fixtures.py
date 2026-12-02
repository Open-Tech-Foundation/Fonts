#!/usr/bin/env python3
"""Make the WOFF and WOFF2 fixtures in crates/otf-fonts-woff/tests/fixtures
and the decoded fonts they must give, with fontTools.

Each source font is subset to a short text, so the fixtures stay small,
then encoded as WOFF and as WOFF2 with each set of transforms. The expected
output of each is fontTools' decompression, except where fontTools
mis-rebuilds a transformed hmtx (docs/UPSTREAM.md): there it is the
source's own hmtx in fontTools' file layout.

    scripts/make-woff-fixtures.py

Needs fontTools and brotli, and the external corpus for the variable font
(scripts/fetch-corpus.sh noto). The fixtures are committed; rerun this only
to change them.
"""

import io
import struct
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont, woff2
from fontTools.ttLib.sfnt import SFNTReader, SFNTWriter
from fontTools.ttLib.ttFont import sortedTagList

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "crates" / "otf-fonts-woff" / "tests" / "fixtures"
TEXT = "Héllo, wörld! Ǻ ﬁ 0123 “quoted” — ÀÉÎÕÜ"


def subset_font(path, text):
    font = TTFont(path)
    options = subset.Options()
    options.hinting = True
    options.notdef_outline = True
    options.name_IDs = ["*"]
    subsetter = subset.Subsetter(options)
    subsetter.populate(text=text)
    subsetter.subset(font)
    if "glyf" in font:
        # Glyphs padded to 4 bytes and flags in their widest form, as other
        # tools write them: a WOFF2 decoder recompiles both, so its output
        # differs from the source the way fontTools' does.
        font["glyf"].padding = 4
        font.cfg["fontTools.ttLib:OPTIMIZE_FONT_SPEED"] = True
    buf = io.BytesIO()
    font.save(buf)
    return buf.getvalue()


def save_like_source(font):
    """Save `font` as subset_font does: 4-byte glyphs, widest flags."""
    if "glyf" in font:
        font["glyf"].padding = 4
        font.cfg["fontTools.ttLib:OPTIMIZE_FONT_SPEED"] = True
    buf = io.BytesIO()
    font.save(buf)
    return buf.getvalue()


def with_odd_components(data):
    """Give composites every argument and scale form fontTools writes:
    a uniform scale, an x-and-y scale, a 2x2 matrix, point anchors."""
    font = TTFont(io.BytesIO(data))
    glyf = font["glyf"]
    composites = [n for n in font.getGlyphOrder() if glyf[n].isComposite()]
    forms = [
        [[0.5, 0], [0, 0.5]],
        [[0.75, 0], [0, 1.25]],
        [[1, 0.25], [-0.125, 1]],
    ]
    for name, transform in zip(composites, forms):
        glyf[name].components[0].transform = transform
    # A component placed by matching points: its last component onto the
    # first component's point 0.
    for name in composites[3:]:
        glyph = glyf[name]
        if len(glyph.components) >= 2:
            c = glyph.components[-1]
            del c.x, c.y
            c.firstPt, c.secondPt = 0, 0
            break
    return save_like_source(font)


def with_overlap_flags(data):
    """Mark every third simple glyph OVERLAP_SIMPLE, as variable fonts may."""
    font = TTFont(io.BytesIO(data))
    glyf = font["glyf"]
    for i, name in enumerate(font.getGlyphOrder()):
        glyph = glyf[name]
        if i % 3 == 0 and glyph.numberOfContours > 0:
            glyph.flags[0] |= 0x40
    return save_like_source(font)


def replace_tables(data, replacements):
    """`data` with some tables' bytes replaced, in fontTools' layout."""
    reader = SFNTReader(io.BytesIO(data))
    out = io.BytesIO()
    writer = SFNTWriter(out, len(reader.tables), reader.sfntVersion)
    for tag in sortedTagList(list(reader.keys())):
        writer[tag] = replacements.get(tag, reader[tag])
    writer.close()
    return out.getvalue()


def with_redundant_hmetrics(data):
    """Every glyph a long metric, as some fonts have: the case fontTools
    rebuilds wrongly from a transformed hmtx."""
    font = TTFont(io.BytesIO(data))
    order = font.getGlyphOrder()
    hmtx = b"".join(struct.pack(">Hh", *font["hmtx"].metrics[g]) for g in order)
    hhea = bytearray(font.reader["hhea"])
    hhea[34:36] = struct.pack(">H", len(order))
    return replace_tables(data, {"hmtx": hmtx, "hhea": bytes(hhea)})


def encode(data, flavor, transforms=None):
    font = TTFont(io.BytesIO(data))
    font.flavor = flavor
    if flavor == "woff2":
        font.flavorData = woff2.WOFF2FlavorData(transformedTables=transforms)
    buf = io.BytesIO()
    font.save(buf, reorderTables=False)
    return buf.getvalue()


def decode(data):
    font = TTFont(io.BytesIO(data), recalcBBoxes=False, recalcTimestamp=False)
    font.flavor = None
    font.flavorData = None
    buf = io.BytesIO()
    font.save(buf, reorderTables=True)
    return buf.getvalue()


SOURCES = [
    ("noto-sans", "crates/otf-fonts-bundled/fonts/NotoSans-Regular.ttf", with_odd_components),
    ("cantarell", "corpus/fonts/Cantarell-VF.otf", None),
    (
        "noto-sans-vf",
        "corpus/external/noto/fonts/NotoSans/unhinted/variable-ttf/NotoSans[wdth,wght].ttf",
        with_overlap_flags,
    ),
    ("tamil-hmetrics", "corpus/fonts/NotoSansTamil-Regular.ttf", with_redundant_hmetrics),
]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for old in OUT.iterdir():
        old.unlink()
    manifest = []
    written = {}  # expected bytes -> file name, so equal outputs share a file
    for name, path, change in SOURCES:
        text = TEXT if "tamil" not in name else "வணக்கம் Tamil"
        data = subset_font(ROOT / path, text)
        if change:
            data = change(data)
        is_ttf = b"glyf" in [t.encode() for t in TTFont(io.BytesIO(data)).keys()]
        variants = [("woff", "woff", None), ("none.woff2", "woff2", set())]
        if is_ttf:
            variants += [
                ("woff2", "woff2", {"glyf", "loca"}),
                ("hmtx.woff2", "woff2", {"glyf", "loca", "hmtx"}),
            ]
        variants += [("hmtx-only.woff2", "woff2", {"hmtx"})]
        source = TTFont(io.BytesIO(data))
        for suffix, flavor, transforms in variants:
            web = encode(data, flavor, transforms)
            want = decode(web)
            if transforms and "hmtx" in transforms:
                # Ours keeps the font's hmtx (docs/UPSTREAM.md).
                want = replace_tables(want, {"hmtx": source.reader["hmtx"]})
            stem = f"{name}.{suffix}"
            (OUT / stem).write_bytes(web)
            expected = written.get(want)
            if expected is None:
                expected = f"{name}.{suffix.replace('.', '-')}.{'ttf' if is_ttf else 'otf'}"
                (OUT / expected).write_bytes(want)
                written[want] = expected
            manifest.append(f"{stem} {expected}")
    (OUT / "expected.txt").write_text(
        "# Web font, then the font it must decode to (scripts/make-woff-fixtures.py).\n"
        + "\n".join(manifest)
        + "\n"
    )
    total = sum(p.stat().st_size for p in OUT.iterdir())
    print(f"{len(manifest)} fixtures, {total} bytes in {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
