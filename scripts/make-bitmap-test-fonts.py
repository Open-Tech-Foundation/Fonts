#!/usr/bin/env python3
"""Make the bitmap-glyph test fonts in corpus/fonts:

- NotoColorEmoji-Subset.ttf: CBDT/CBLC colour emoji, cut from Debian's
  fonts-noto-color-emoji 2.051-0+deb13u1
  (/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf, SHA-256 below);
- NotoSansVF-Sbix.ttf: NotoSansVF-Subset.ttf (committed) with an `sbix`
  table added: two strikes (32 and 64 ppem) of solid PNG squares for `H`
  and `a`, with origin offsets, `b` as a JPEG (which is not read), and `o`
  as a `dupe` of `a` (which is not read either).

    uv run --with fonttools==4.69.1 --with pillow scripts/make-bitmap-test-fonts.py

The fonts are committed; rerun this only to change them, and update the
SHA-256 sums in corpus/fonts/README.md. `crates/otf-fonts-core/tests/bitmap.rs`
expects the values set here.
"""

import hashlib
import io
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont, newTable
from fontTools.ttLib.tables.sbixGlyph import Glyph
from fontTools.ttLib.tables.sbixStrike import Strike
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "corpus" / "fonts"
EMOJI = Path("/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf")
EMOJI_SHA256 = "dac5c27651082d6c53dab5081f50d2022ddf6877d730fa919cf6a4fc2af22de0"
# 😀, 👍, and the flag of India (two regional indicators, joined by GSUB).
EMOJI_TEXT = "\U0001F600\U0001F44D\U0001F1EE\U0001F1F3"


def save(font):
    font["head"].created = font["head"].modified = 0
    font.recalcTimestamp = False
    buf = io.BytesIO()
    font.save(buf)
    return buf.getvalue()


def emoji():
    digest = hashlib.sha256(EMOJI.read_bytes()).hexdigest()
    if digest != EMOJI_SHA256:
        raise SystemExit(f"{EMOJI}: SHA-256 {digest}, expected {EMOJI_SHA256}")
    font = TTFont(EMOJI)
    options = subset.Options()
    options.notdef_outline = True
    options.name_IDs = ["*"]
    options.layout_features = ["*"]
    subsetter = subset.Subsetter(options)
    subsetter.populate(text=EMOJI_TEXT)
    subsetter.subset(font)
    return save(font)


def png(size, rgba):
    buf = io.BytesIO()
    Image.new("RGBA", (size, size), rgba).save(buf, format="PNG", optimize=True)
    return buf.getvalue()


def jpeg(size):
    buf = io.BytesIO()
    Image.new("RGB", (size, size), (0, 0, 255)).save(buf, format="JPEG")
    return buf.getvalue()


def sbix():
    font = TTFont(ROOT / "corpus" / "fonts" / "NotoSansVF-Subset.ttf")
    table = newTable("sbix")
    table.version = 1
    table.flags = 1
    for ppem, offset in [(32, (2, -3)), (64, (4, -6))]:
        strike = Strike(ppem=ppem, resolution=72)
        strike.glyphs["H"] = Glyph(
            glyphName="H", graphicType="png ", imageData=png(ppem, (255, 0, 0, 255)),
            originOffsetX=offset[0], originOffsetY=offset[1],
        )
        strike.glyphs["a"] = Glyph(
            glyphName="a", graphicType="png ", imageData=png(ppem // 2, (0, 128, 0, 255)),
        )
        strike.glyphs["b"] = Glyph(glyphName="b", graphicType="jpg ", imageData=jpeg(ppem))
        strike.glyphs["o"] = Glyph(glyphName="o", graphicType="dupe", referenceGlyphName="a")
        table.strikes[ppem] = strike
    font["sbix"] = table
    return save(font)


def main():
    for name, data in [("NotoColorEmoji-Subset.ttf", emoji()), ("NotoSansVF-Sbix.ttf", sbix())]:
        (OUT / name).write_bytes(data)
        print(f"{name}: {len(data)} bytes, sha256 {hashlib.sha256(data).hexdigest()}")


if __name__ == "__main__":
    main()
