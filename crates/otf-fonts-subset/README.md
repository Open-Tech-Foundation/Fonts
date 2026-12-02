<div align="center">

# otf-fonts-subset

***Subset fonts for embedding: the glyphs you used, with their map, text and widths***

[crates.io](https://crates.io/crates/otf-fonts-subset) | [Docs](https://docs.rs/otf-fonts-subset) | [Fonts](https://github.com/Open-Tech-Foundation/Fonts)

</div>

<div align="right">

*An [Open Tech Foundation](https://opentechf.org/) project*

</div>

> A font and the glyphs a document draws in, a small font file out, with what
> the document needs to use it: the old → new glyph map, the text each glyph
> stands for (a PDF `ToUnicode` map) and advance widths (a PDF `W` array).
> TrueType, OpenType/CFF (including CID fonts) and CFF2, through Fontations'
> `skera`, a port of HarfBuzz's `hb-subset`. A font whose licence forbids
> subset embedding is refused.

> [!TIP]
> **Want everything in one dependency?** Use [`otf-fonts`](https://crates.io/crates/otf-fonts):
> it re-exports this crate with loading, shaping and layout.

## Use it

```rust
use otf_fonts_core::Font;
use otf_fonts_subset::{GlyphSet, SubsetOptions, subset};

let font = Font::from_bytes(std::fs::read("NotoSansTamil-Regular.ttf")?.into(), 0)?;

// The glyphs drawn, with the text each stands for: from
// `Layout::glyph_texts` after layout, or straight from the cmap for
// text that needs no shaping.
let glyphs = GlyphSet::from_text(&font, "Invoice 1042");

let subset = subset(&font, &glyphs, &SubsetOptions::new())?;
std::fs::write("subset.ttf", &subset.data)?;
let scale = 1000.0 / f32::from(subset.units_per_em);
for (glyph, text) in subset.to_unicode() {
    let width = subset.widths()[glyph.0 as usize] * scale;
    println!("glyph {} is {text:?}, width {width}", glyph.0);
}
```

Write content streams with `subset.new_glyph(old)`, or keep the original IDs
with `SubsetOptions::retain_gids` and an identity `CIDToGIDMap`.

## API

| Item | Purpose |
| --- | --- |
| `subset` | Subset a font to a glyph set |
| `GlyphSet` | The glyphs to keep, each with the text it stands for when known; `from_text` maps text through the cmap |
| `SubsetOptions` | Keep hinting, keep layout tables, retain glyph IDs, desubroutinize CFF, override `fsType` |
| `Subset` | The font file, outline format, units per em, `glyph_map`, `new_glyph`, `to_unicode`, `widths` |
| `Error` | Font errors, a licence that forbids embedding, a glyph not in the font, no outlines, a subsetter failure |

## Behaviour

| Topic | Rule |
| --- | --- |
| **Glyphs kept** | Those asked for, `.notdef`, and what they need: composite components, `seac` accents. With `layout`, also every glyph the `GSUB` rules can reach |
| **New IDs** | Dense and in original order, `.notdef` at 0; or unchanged with `retain_gids` |
| **Text** | The text given for a glyph, else the first character the font maps to it; glyphs with no text have no `to_unicode` entry |
| **Tables** | hb-subset's defaults, and without `layout` no `GSUB`, `GPOS`, `GDEF`, `BASE`, `MATH` or `JSTF`: a document has already shaped its text |
| **Names** | IDs 0–6 in English, as hb-subset keeps; the PostScript name a PDF needs is among them |
| **Embedding rights** | `OS/2` `fsType` restricted, no-subsetting or bitmap-only is `Error::NotEmbeddable`; `ignore_embedding_permissions` overrides it for callers who hold the rights |
| **Variable fonts** | Stay variable; widths are at the default location. Instancing to a fixed location is not yet supported |
| **Hostile fonts** | A panic inside the subsetter becomes `Error::Subset`, and the result must load before it is returned |

## Checked against references

| Check | Result |
| --- | --- |
| OpenType Sanitizer (OTS 9.2) | Every subset passes |
| fontTools 4.69 | Every table reads; every kept glyph draws the same outline at the default location and each axis's extremes, with the same advance; every kept character maps to its glyph's new ID |
| hb-subset (HarfBuzz 15) | The same glyphs kept with the same new IDs |

Across 218 subsets: Noto Sans (static and variable, Latin, Tamil, Devanagari,
Arabic, Hebrew, Thai), Source Sans 3 and Source Serif 4 (CFF, TrueType, CFF2),
Noto Sans JP (CID-keyed CFF), Cantarell (CFF2) and collections, each with
default options, without hinting, with retained IDs, with layout tables and
desubroutinized.

## Part of Fonts

| Crate | Role |
| --- | --- |
| [`otf-fonts`](https://crates.io/crates/otf-fonts) | The facade most users want |
| [`otf-fonts-core`](https://crates.io/crates/otf-fonts-core) | Load, inspect, metrics, cmap, outlines, variations |
| [`otf-fonts-shape`](https://crates.io/crates/otf-fonts-shape) | Shaping, itemization, bidi, fallback |
| [`otf-fonts-layout`](https://crates.io/crates/otf-fonts-layout) | Paragraph layout |
| [`otf-fonts-subset`](https://crates.io/crates/otf-fonts-subset) | Subsetting for embedding |
| [`otf-fonts-woff`](https://crates.io/crates/otf-fonts-woff) | WOFF and WOFF2 decoding |

## License

Apache-2.0 — see [LICENSE](https://github.com/Open-Tech-Foundation/Fonts/blob/main/LICENSE).
