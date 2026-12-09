#!/usr/bin/env python3
"""Make the colour-glyph test fonts: the committed NotoSansVF-Subset.ttf
(`wght`, `wdth`) with a `COLR` and a `CPAL` table added.

- corpus/fonts/NotoSansVF-Colr.ttf is valid: OTS and HarfBuzz accept it,
  so the corpus-wide checks and other projects can use it.
- crates/otf-fonts-core/tests/fixtures/NotoSansVF-ColrDamaged.ttf adds two
  paint graphs that are broken on purpose (`r` and `u` below), for the
  error tests. OTS and HarfBuzz reject its whole `COLR` table, so it is
  kept out of corpus/fonts.

    uv run --with fonttools==4.69.1 scripts/make-colr-test-font.py

Every glyph's paint is listed below, and `crates/otf-fonts-core/tests/color.rs`
expects exactly these values, so change both together. The fonts are committed;
rerun this only to change them, and update the SHA-256 in corpus/fonts/README.md.

| Glyph | Paint |
|---|---|
| H | COLRv1: solid, palette entry 0 |
| a | COLRv1: linear gradient (pad), with a clip box |
| b | COLRv1: radial gradient (repeat), two circles |
| e | COLRv1: sweep gradient (reflect), 0° to 90° |
| f | COLRv1: layers; the foreground colour (0xFFFF), then entry 3 at alpha 0.5 |
| g | COLRv1: translate, scale and an affine transform around a glyph |
| i | COLRv1: a glyph clip (`i`) around a filled glyph (`o`) |
| m | COLRv1, variable: translate dx 0 → 100 and alpha 1 → 0.5 at `wght` 900; a variable clip box |
| n | COLRv1: PaintColrGlyph reusing `H` |
| o | COLRv1: nested composites, multiply over (xor over hue) |
| r | damaged font only: PaintColrGlyph of itself, a cycle |
| u | damaged font only: 70 nested translates, past every depth limit |
| s | COLRv0: two layers (`s` entry 1, `t` entry 2) |
| v | both: COLRv0 (`v` entry 0) and COLRv1 (solid entry 2), so v1 wins |
| t | no colour data |

Palette 0 is for light backgrounds, palette 1 for dark ones; four entries each.
"""

import hashlib
import io
from pathlib import Path

from fontTools.colorLib.builder import buildCOLR, buildCPAL, populateCOLRv0
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables import otTables as ot
from fontTools.varLib.builder import buildDeltaSetIndexMap
from fontTools.varLib.varStore import OnlineVarStoreBuilder

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "corpus" / "fonts" / "NotoSansVF-Subset.ttf"
OUT = ROOT / "corpus" / "fonts" / "NotoSansVF-Colr.ttf"
DAMAGED = ROOT / "crates" / "otf-fonts-core" / "tests" / "fixtures" / "NotoSansVF-ColrDamaged.ttf"

P = ot.PaintFormat
FOREGROUND = 0xFFFF


def solid(index, alpha=1.0):
    return {"Format": P.PaintSolid, "PaletteIndex": index, "Alpha": alpha}


def glyph(name, paint):
    return {"Format": P.PaintGlyph, "Glyph": name, "Paint": paint}


def line(extend, stops):
    return {
        "Extend": extend,
        "ColorStop": [{"StopOffset": o, "PaletteIndex": i, "Alpha": a} for o, i, a in stops],
    }


def variations(font):
    """One region, `wght` 0 → 1 normalised (default → 900), and the deltas
    each varied value takes at its peak. Returns the VarIndexBase of each
    group of deltas, the store and the index map."""
    axis_tags = [axis.axisTag for axis in font["fvar"].axes]
    builder = OnlineVarStoreBuilder(axis_tags)
    builder.setSupports([{"wght": (0.0, 1.0, 1.0)}])
    groups = {
        # PaintVarTranslate: dx, dy.
        "translate": [100, 0],
        # PaintVarSolid: alpha, as F2Dot14 (-0.5).
        "alpha": [-8192],
        # ClipBoxFormat2: xMin, yMin, xMax, yMax.
        "clip": [0, 0, 100, 0],
    }
    bases, var_indices = {}, []
    for name, deltas in groups.items():
        bases[name] = len(var_indices)
        for delta in deltas:
            var_indices.append(builder.storeDeltas([delta]))
    store = builder.finish()
    # storeDeltas returned the store's own (outer << 16 | inner) indices;
    # after finish() they are stable, so map VarIndex n to the n-th of them.
    index_map = buildDeltaSetIndexMap(var_indices)
    return bases, store, index_map


def make(damaged):
    font = TTFont(SOURCE)
    bases, store, index_map = variations(font)

    deep = glyph("u", solid(0))
    for _ in range(70):
        deep = {"Format": P.PaintTranslate, "dx": 1, "dy": 0, "Paint": deep}

    color_glyphs = {
        "H": glyph("H", solid(0)),
        "a": glyph(
            "a",
            {
                "Format": P.PaintLinearGradient,
                "ColorLine": line(ot.ExtendMode.PAD, [(0.0, 1, 1.0), (1.0, 2, 0.5)]),
                "x0": 0, "y0": 0, "x1": 500, "y1": 0, "x2": 0, "y2": 500,
            },
        ),
        "b": glyph(
            "b",
            {
                "Format": P.PaintRadialGradient,
                "ColorLine": line(
                    ot.ExtendMode.REPEAT, [(0.0, 0, 1.0), (0.5, 1, 1.0), (1.0, 2, 1.0)]
                ),
                "x0": 250, "y0": 250, "r0": 0, "x1": 300, "y1": 200, "r1": 300,
            },
        ),
        "e": glyph(
            "e",
            {
                "Format": P.PaintSweepGradient,
                "ColorLine": line(ot.ExtendMode.REFLECT, [(0.0, 0, 1.0), (1.0, 3, 1.0)]),
                "centerX": 300, "centerY": 300, "startAngle": 0.0, "endAngle": 90.0,
            },
        ),
        "f": {
            "Format": P.PaintColrLayers,
            "Layers": [glyph("f", solid(FOREGROUND)), glyph("i", solid(3, 0.5))],
        },
        "g": {
            "Format": P.PaintTranslate, "dx": 10, "dy": 20,
            "Paint": {
                "Format": P.PaintScaleAroundCenter, "scaleX": 1.5, "scaleY": 0.5,
                "centerX": 0, "centerY": 0,
                "Paint": {
                    "Format": P.PaintTransform,
                    "Transform": {"xx": 0.0, "yx": 1.0, "xy": -1.0, "yy": 0.0, "dx": 5.0, "dy": 6.0},
                    "Paint": glyph("g", solid(1)),
                },
            },
        },
        "i": glyph("i", glyph("o", solid(2))),
        "m": {
            "Format": P.PaintVarTranslate, "dx": 0, "dy": 0,
            "VarIndexBase": bases["translate"],
            "Paint": glyph(
                "m",
                {
                    "Format": P.PaintVarSolid, "PaletteIndex": 1, "Alpha": 1.0,
                    "VarIndexBase": bases["alpha"],
                },
            ),
        },
        "n": {"Format": P.PaintColrGlyph, "Glyph": "H"},
        "o": {
            "Format": P.PaintComposite,
            "CompositeMode": ot.CompositeMode.MULTIPLY,
            "SourcePaint": glyph("o", solid(1)),
            "BackdropPaint": {
                "Format": P.PaintComposite,
                "CompositeMode": ot.CompositeMode.XOR,
                "SourcePaint": glyph("o", solid(2)),
                "BackdropPaint": {
                    "Format": P.PaintComposite,
                    "CompositeMode": ot.CompositeMode.HSL_HUE,
                    "SourcePaint": glyph("o", solid(3)),
                    "BackdropPaint": glyph("o", solid(0)),
                },
            },
        },
        "v": glyph("v", solid(2)),
    }
    if damaged:
        color_glyphs["r"] = {"Format": P.PaintColrGlyph, "Glyph": "r"}
        color_glyphs["u"] = deep
    colr = buildCOLR(
        color_glyphs,
        version=1,
        glyphMap=font.getReverseGlyphMap(),
        varStore=store,
        varIndexMap=index_map,
        clipBoxes={"a": (0, -10, 600, 700), "m": (0, 0, 500, 500, bases["clip"])},
    )
    # With a VarStore, buildCOLR encodes everything as v1, so the v0 records
    # (and `v`'s second, v0 form) are added to the same table here.
    populateCOLRv0(
        colr.table, {"s": [("s", 1), ("t", 2)], "v": [("v", 0)]}, font.getReverseGlyphMap()
    )
    font["COLR"] = colr

    def rgba(r, g, b, a=255):
        return (r / 255, g / 255, b / 255, a / 255)

    font["CPAL"] = buildCPAL(
        [
            [rgba(255, 0, 0), rgba(0, 128, 0), rgba(0, 0, 255, 128), rgba(255, 204, 0)],
            [rgba(255, 128, 128), rgba(128, 255, 128), rgba(128, 128, 255, 64), rgba(255, 255, 255)],
        ],
        paletteTypes=[0x0001, 0x0002],
    )
    font["head"].created = font["head"].modified = 0
    font.recalcTimestamp = False
    buf = io.BytesIO()
    font.save(buf)
    return buf.getvalue()


def main():
    for path, damaged in [(OUT, False), (DAMAGED, True)]:
        data = make(damaged)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        print(f"{path.name}: {len(data)} bytes, sha256 {hashlib.sha256(data).hexdigest()}")


if __name__ == "__main__":
    main()
