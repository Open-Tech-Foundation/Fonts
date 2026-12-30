<div align="center">

# Fonts

***Load, shape, lay out and subset fonts: pure Rust, built for untrusted input***

[crates.io](https://crates.io/crates/otf-fonts) | [Docs](https://docs.rs/otf-fonts) | [Plan](https://github.com/Open-Tech-Foundation/Fonts/blob/main/docs/00-proposal.md)

</div>

<div align="right">

*An [Open Tech Foundation](https://opentechf.org/) project*

</div>

> Fonts take bytes and return plain values: names, metrics, glyph outlines,
> colour glyphs and emoji, shaped runs, laid-out paragraphs, subsets and
> decoded web fonts. No file I/O,
> no `unsafe`, and a malformed font is an error, never a panic.

```rust
use otf_fonts::{
    Align, Font, GlyphSet, LayoutOptions, ShapeOptions, Shaper, SubsetOptions, Tag, Variations,
    layout, shape_text, subset,
};

let load = |path: &str| -> Result<Font, Box<dyn std::error::Error>> {
    Ok(Font::from_bytes(std::fs::read(path)?.into(), 0)?)
};
let (latin, tamil) = (load("NotoSans[wdth,wght].ttf")?, load("NotoSansTamil-Regular.ttf")?);

// Shape mixed text with fallback: Latin first, Tamil for what it lacks.
let bold = Variations::new().set(Tag::new(b"wght"), 700.0);
let stack = [Shaper::new(&latin, &bold)?, Shaper::new(&tamil, &Variations::new())?];
let shaped = shape_text(&stack, "Invoice 1042 — வணக்கம்", &ShapeOptions::new(16.0))?;
println!("{} runs, {} wide", shaped.runs.len(), shaped.width());

// Wrap a paragraph into a justified box of at most three lines.
let options = LayoutOptions::new(16.0).width(240.0).align(Align::Justify).max_lines(3, "…");
let text = "Thank you for your order — நன்றி. Payment is due in 30 days.";
let block = layout(&stack, text, &options)?;
for line in &block.lines {
    println!("line at y={}: {} runs", line.baseline, line.runs.len());
}

// Subset the Tamil font to the glyphs drawn, for embedding in a PDF.
let mut used = GlyphSet::new();
for (_, glyph, text) in block.glyph_texts(text).filter(|g| g.0 == 1) {
    match text {
        Some(text) => used.insert_text(glyph, text),
        None => used.insert(glyph),
    }
}
let tamil_subset = subset(&tamil, &used, &SubsetOptions::new())?;
println!("{} bytes, {} glyphs", tamil_subset.data.len(), tamil_subset.glyph_count());

// Outlines as SVG path data.
let instance = latin.instance(16.0, &bold)?;
let a = latin.glyph_id('A').ok_or("no A")?;
println!("{}", instance.path(a)?.to_svg(2));
```

Text is split by direction, script and font and each run shaped as HarfBuzz
would; paragraphs wrap at Unicode line-break opportunities, with bidi
reordering per line. Characters no font covers are reported, not dropped.
Subsets keep the glyphs a document draws, with the glyph map, `ToUnicode`
text and widths a PDF needs, and honour the font's embedding rights. WOFF
and WOFF2 decode to the same bytes fontTools gives. Fonts, shapers and
instances are immutable and can be shared across threads.

> [!NOTE]
> **In development, not yet released.** Loading and outlines (F1), shaping
> (F2), paragraph layout (F3), subsetting (F4), font matching with system
> discovery (F5) and web fonts (F6) are done, and so are colour glyphs and
> emoji (`COLR`, `sbix`, `CBDT`). The API can change before 1.0. See the
> [changelog](https://github.com/Open-Tech-Foundation/Fonts/blob/main/CHANGELOG.md).

## Colour glyphs and emoji

Every major colour font format is read as data, never painted: Fonts tells
your renderer what to draw, and the renderer draws it. Coordinates are font
units, y up, the same space as outlines.

| Format | Found in | Fonts gives you |
| --- | --- | --- |
| `COLRv1` | Modern colour and emoji fonts (Google's `COLRv1` Noto Color Emoji, Segoe UI Emoji), variable colour fonts | `Instance::paint_color`: the paint graph (solid, linear, radial and sweep fills, transforms, glyph and box clips, every composite mode) through a `ColorPainter` callback, with variations applied |
| `COLRv0` | Segoe UI Emoji, icon fonts | The same callbacks: one solid-filled glyph per layer |
| `CPAL` | The palettes of both | `Font::palette`: straight-alpha sRGB colours, light and dark background flags |
| `sbix` | Apple Color Emoji (macOS, iOS) | `Font::bitmap`: the PNG of the nearest size, and the rectangle it covers |
| `CBDT`/`CBLC` | Noto Color Emoji on most Linux systems and Android | `Font::bitmap`, the same way |

```rust
use otf_fonts::{BitmapData, Brush, ColorPainter, CompositeMode, Font, GlyphId, Rect, Transform, Variations};

/// Your renderer: here it only prints what it is asked to draw.
struct Printer;
impl ColorPainter for Printer {
    fn push_transform(&mut self, t: Transform) { println!("transform {t:?}"); }
    fn pop_transform(&mut self) {}
    fn push_clip_glyph(&mut self, glyph: GlyphId) { println!("clip to glyph {}", glyph.0); }
    fn push_clip_box(&mut self, clip: Rect) { println!("clip to {clip:?}"); }
    fn pop_clip(&mut self) {}
    fn fill(&mut self, brush: Brush<'_>) { println!("fill {brush:?}"); }
    fn push_layer(&mut self, mode: CompositeMode) { println!("layer {mode:?}"); }
    fn pop_layer(&mut self) {}
}

let emoji = Font::from_bytes(std::fs::read("NotoColorEmoji.ttf")?.into(), 0)?;
let grin = emoji.glyph_id('😀').ok_or("no 😀")?;
let instance = emoji.instance(64.0, &Variations::new())?;

// Prefer vector colour (COLR); fall back to an embedded image (sbix, CBDT).
if instance.paint_color(grin, &mut Printer)?.is_none() {
    if let Some(bitmap) = emoji.bitmap(grin, 64.0)? {
        if let BitmapData::Png(png) = bitmap.data {
            println!("{} PNG bytes, drawn over {:?}", png.len(), bitmap.rect);
        }
    }
}
// The colours a paint graph's palette indices refer to.
if let Some(palette) = emoji.palette(0)? {
    println!("{} colours", palette.colors.len());
}
```

Shaping joins emoji sequences (flags, ZWJ families, skin tones, keycaps) into
the single glyph the font draws for them. Damaged colour tables, paint cycles
and runaway graphs are errors, and drawing a glyph allocates nothing. CI
checks each platform's own emoji font: Apple Color Emoji on macOS, placed
where Core Text draws it; Segoe UI Emoji on Windows; Noto Color Emoji on
Linux. Not read: `SVG ` colour glyphs, monochrome `EBDT` bitmaps, and `sbix`
images that are not PNG.

## Why Fonts

| Need | How Fonts meets it |
| --- | --- |
| 🧩 **One font stack for the ecosystem** | PDF, 2D-Engine, Pixels and ES-Runtime all get fonts from here, so there is one parser, one shaper and one version of each in every build. |
| 🦀 **Pure Rust** | No FreeType, HarfBuzz or fontconfig; builds the same on every platform. |
| 🔒 **Safe on hostile input** | `unsafe` is forbidden; malformed fonts are errors, never panics; every target is fuzzed. |
| 🧪 **Checked against references** | Every glyph outline, metric and cmap is compared with fontTools, shaping and subsetting with HarfBuzz, subsets with the OpenType Sanitizer, and bidi and line breaking with Unicode's conformance tests. |
| 📦 **Stable types** | Our own types at the API, so a Fontations upgrade is a release here, not a breaking change for you. |

## Compared with other libraries

| | **Fonts** | FreeType + HarfBuzz | Fontations (`skrifa`, `harfrust`) |
| --- | --- | --- | --- |
| **Written in** | Rust | C / C++ | Rust |
| **Memory-safe** | Yes, no `unsafe` | No | Yes |
| **Scope** | Load, shape, lay out, subset, match | Load, render, hint, shape, subset | Parse, outlines, shape |
| **Font fallback and bidi** | Yes | No (left to the caller) | No |
| **Colour glyphs and emoji** | `COLRv0/v1`, `CPAL`, `sbix`, `CBDT` as data | Read and rendered | Read |
| **Paragraph layout** | Yes: wrapping, bidi per line, justify, ellipsis | No | No |
| **API stability** | Own types, semver | Stable C ABI | Pre-1.0, changes often |
| **Maturity** | New (0.x) | Decades | Production in Chrome |

Fonts is built on Fontations and HarfRust rather than replacing them. What it
adds is the layer applications call: loading, matching, fallback, itemization,
paragraph layout, subsetting glue, limits and a stable API.

## Used by

Fonts is the shared font layer below these Open Tech Foundation projects; each
switches over once Fonts is released.

| Project | Uses |
| --- | --- |
| [**ES-Runtime**](https://github.com/Open-Tech-Foundation/ES-Runtime) | Text measurement and PDF creation; later Canvas `measureText` and `FontFace` |
| [**PDF**](https://github.com/Open-Tech-Foundation/PDF) | Embedded font cmaps for text extraction; shaping, layout and subsetting to create PDFs; outlines to render them |
| [**2D-Engine**](https://github.com/Open-Tech-Foundation/2D-Engine) | Glyph outlines, colour glyphs and emoji, shaping and fallback for glyph runs |
| [**Pixels**](https://github.com/Open-Tech-Foundation/Pixels) | Text in its drawing API, through 2D-Engine |

## Install

```sh
cargo add otf-fonts
```

| Feature | Adds |
| --- | --- |
| `shape` (default) | Shaping, itemization, bidi and fallback (`otf-fonts-shape`) |
| `layout` (default) | Paragraph layout: line breaking, wrapping, alignment, ellipsis (`otf-fonts-layout`) |
| `complex-scripts` (default) | Dictionary line breaking for Thai, Lao, Khmer and Myanmar (adds ICU dictionary data) |
| `subset` (default) | Subsetting for embedding (`otf-fonts-subset`) |
| `woff` (default) | WOFF and WOFF2 decoding (`otf-fonts-woff`) |
| `system` | Find installed fonts on Linux, macOS and Windows (`otf-fonts-system`) |
| `bundled-fallback` | Noto Sans (Latin, Greek, Cyrillic, Devanagari) and 235 symbols (arrows, math, ✓, shapes, signs) compiled in, about 0.9 MB, for machines with no fonts (`otf-fonts-bundled`, OFL-1.1) |

Requires Rust 1.98.1+.

## API

| Item | Purpose |
| --- | --- |
| `Font` | One font from a `.ttf`, `.otf`, `.ttc` or `.otc`; `count` the fonts in a file |
| `FontInfo`, `Style`, `Axis`, `OutlineFormat` | Names, weight, stretch, style, variation axes, outline format and bounding box |
| `Embedding`, `EmbeddingPermission` | `OS/2` `fsType` rights: may this font be embedded, or subset? |
| `Font::glyph_id`, `Font::chars` | Character coverage and the cmap |
| `Variations`, `Instance` | A size and a position on the variation axes, by tag or as one value per axis in `fvar` order (`from_coordinates`) |
| `Metrics`, `Decoration` | Ascent, descent, line gap, x and cap height, underline and strikeout |
| `Pen`, `Path`, `PathCommand` | Glyph outlines as path commands; `Path::to_svg` for SVG path data |
| `Instance::paint_color`, `ColorPainter`, `Brush`, `CompositeMode` | `COLRv1`/`COLRv0` colour glyphs as paint callbacks, with variations; `color_format` and `color_clip_box` |
| `Font::palette`, `Palette`, `Rgba` | `CPAL` palettes |
| `Font::bitmap`, `Bitmap`, `BitmapData` | Emoji images from `sbix` and `CBDT`: the PNG and where it goes; `bitmap_sizes` |
| `GlyphId`, `Tag`, `Error` | Glyph indices, OpenType tags and the error type |
| `Collection`, `Query`, `Match` | CSS Fonts 4 matching by family, weight, width and style; `match_char` fallback; `stack` for shaping |
| `add_system_fonts`, `ScanOptions` | Installed fonts, loaded only when matched (feature `system`) |
| `Shaper`, `shape_text` | Shape one run with one font, or mixed text across a font stack |
| `ShapeOptions`, `Feature`, `Direction` | Size, OpenType features, base direction, script and language |
| `ShapedText`, `GlyphRun`, `Glyph` | Runs in logical and visual order, positioned glyphs, uncovered text |
| `layout`, `LayoutOptions`, `Align`, `LineHeight`, `WordBreak`, `OverflowWrap` | Wrap a paragraph to a width, align or justify it, cut it with an ellipsis |
| `Layout`, `Line`, `PositionedRun`, `PositionedGlyph` | Lines with baselines and metrics; glyphs at their final positions; `glyph_texts` for what each glyph stands for |
| `subset`, `GlyphSet`, `SubsetOptions`, `Subset` | Keep the glyphs used, optionally pinning a variable font's instance; get the font file, old → new glyph map, `ToUnicode` text, widths, bounding box and CIDs |
| `decode_woff`, `web_font_format`, `WoffOptions` | WOFF and WOFF2 to OpenType for `Font::from_bytes` (feature `woff`) |

## Crates

| Crate | Role |
| --- | --- |
| [`otf-fonts`](https://crates.io/crates/otf-fonts) | **Start here.** The facade over everything below, by feature |
| [`otf-fonts-core`](https://crates.io/crates/otf-fonts-core) | Load, inspect, metrics, cmap, outlines, colour glyphs and emoji, variations |
| [`otf-fonts-shape`](https://crates.io/crates/otf-fonts-shape) | Shaping, script itemization, bidi, fallback |
| [`otf-fonts-layout`](https://crates.io/crates/otf-fonts-layout) | Paragraphs: line breaking, wrapping, alignment, ellipsis |
| [`otf-fonts-subset`](https://crates.io/crates/otf-fonts-subset) | Subsetting for embedding |
| [`otf-fonts-system`](https://crates.io/crates/otf-fonts-system) | Optional system font discovery |
| [`otf-fonts-bundled`](https://crates.io/crates/otf-fonts-bundled) | Fallback fonts compiled in |
| [`otf-fonts-woff`](https://crates.io/crates/otf-fonts-woff) | WOFF and WOFF2 decoding, byte-identical to fontTools |

## Design

| Pillar | In one line |
| --- | --- |
| **Bytes in, no I/O** | The core takes font data as bytes and never opens a file; discovery is a separate, optional crate. |
| **Hostile input is normal** | No `unsafe`, no panics, every loop over font data bounded. |
| **Our types at the boundary** | Fontations is pre-1.0; its types never reach callers. |
| **Free-threaded** | Fonts and instances are immutable, cheap to clone, `Send + Sync`. |
| **Deterministic** | Same input and fonts, same glyphs and positions on every platform. |
| **Lazy** | Only the table directory is checked at load; each call reads the tables it needs, so stripped fonts embedded in PDFs still work. |

## Documentation

| Doc | Purpose |
| --- | --- |
| [00-proposal.md](https://github.com/Open-Tech-Foundation/Fonts/blob/main/docs/00-proposal.md) | Scope, design principles, crate layout and phases F0–F6 |
| [DECISIONS.md](https://github.com/Open-Tech-Foundation/Fonts/blob/main/docs/DECISIONS.md) | One entry per decision, appended as they are made |
| [UPSTREAM.md](https://github.com/Open-Tech-Foundation/Fonts/blob/main/docs/UPSTREAM.md) | Bugs found in dependencies, workarounds and reporting status |
| [CHANGELOG.md](https://github.com/Open-Tech-Foundation/Fonts/blob/main/CHANGELOG.md) | What changed, per release |
| [corpus/fonts](https://github.com/Open-Tech-Foundation/Fonts/tree/main/corpus/fonts) | The committed test fonts and where they come from |

## Develop

```sh
tsr ci            # fmt, clippy, readmes, tests, docs
tsr corpus:fetch  # the external test corpus, at pinned commits
tsr fonttools     # compare everything read with fontTools (needs fonttools)
tsr harfbuzz      # compare shaping with HarfBuzz (needs uharfbuzz)
tsr subset        # check subsets with OTS, fontTools and hb-subset
tsr pdf-cff       # render bare CFF subsets in PDFs with poppler and Ghostscript
tsr test:system   # scan this machine's fonts, verify every face and its emoji font
tsr apple-emoji   # Apple Color Emoji placement vs Core Text (macOS; Pillow, pyobjc)
tsr compare       # random paragraphs against the last release, to the bit
tsr bench         # what a line costs, by the length of its paragraph
tsr speed         # what paragraphs cost, against 0.11.0 (on an idle machine)
tsr fuzz          # a short run of every fuzz target (nightly + cargo-fuzz)
tsr msrv          # build on Rust 1.98.1
tsr deny          # licences, advisories and the single Fontations pin
```

Tasks are defined in `tasks.toml` and run with [tsr](https://tsr.opentechf.org).

## License

Apache-2.0 — see [LICENSE](https://github.com/Open-Tech-Foundation/Fonts/blob/main/LICENSE) and [NOTICE](https://github.com/Open-Tech-Foundation/Fonts/blob/main/NOTICE).
