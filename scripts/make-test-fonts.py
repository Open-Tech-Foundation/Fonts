#!/usr/bin/env python3
"""Make the small test fonts in corpus/fonts that are cut from the fetched
corpus, with fontTools' subsetter:

- NotoSansJP-Subset.otf: a CID-keyed CFF font whose CIDs are not its glyph
  IDs, for `Subset::cid`;
- NotoSansVF-Subset.ttf: a TrueType variable font (`wdth`, `wght`, with
  `gvar`, `HVAR`, `MVAR` and `avar`), simple and composite glyphs, for
  instancing.

    scripts/make-test-fonts.py

Needs fontTools and the external corpus (scripts/fetch-corpus.sh noto
noto-cjk). The fonts are committed; rerun this only to change them, and
update the SHA-256 sums in corpus/fonts/README.md.
"""

import hashlib
import io
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parent.parent
EXTERNAL = ROOT / "corpus" / "external"
OUT = ROOT / "corpus" / "fonts"

FONTS = [
    (
        "noto-cjk/Sans/SubsetOTF/JP/NotoSansJP-Regular.otf",
        "NotoSansJP-Subset.otf",
        "日本語のテキスト、漢字とかな。Aa1",
    ),
    (
        "noto/fonts/NotoSans/unhinted/variable-ttf/NotoSans[wdth,wght].ttf",
        "NotoSansVF-Subset.ttf",
        # Composites (accented letters), and glyphs whose points IUP infers.
        "Hamburgefonstiv ÉéÀàÖöÑñ Ǻǻ 0123 ?!&@ ﬁ",
    ),
]


def make(source, text):
    font = TTFont(source)
    options = subset.Options()
    options.notdef_outline = True
    options.name_IDs = ["*"]
    options.layout_features = []
    subsetter = subset.Subsetter(options)
    subsetter.populate(text=text)
    subsetter.subset(font)
    # Fixed timestamps, so a rerun gives the same bytes.
    font["head"].created = font["head"].modified = 0
    font.recalcTimestamp = False
    buf = io.BytesIO()
    font.save(buf)
    return buf.getvalue()


def main():
    for source, name, text in FONTS:
        data = make(EXTERNAL / source, text)
        (OUT / name).write_bytes(data)
        print(f"{name}: {len(data)} bytes, sha256 {hashlib.sha256(data).hexdigest()}")


if __name__ == "__main__":
    main()
