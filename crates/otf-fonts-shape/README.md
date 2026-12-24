<div align="center">

# otf-fonts-shape

***Shape text with font fallback: script itemization, bidi and HarfBuzz-compatible shaping***

[crates.io](https://crates.io/crates/otf-fonts-shape) | [Docs](https://docs.rs/otf-fonts-shape) | [Fonts](https://github.com/Open-Tech-Foundation/Fonts)

</div>

<div align="right">

*An [Open Tech Foundation](https://opentechf.org/) project*

</div>

> Unicode text in, positioned glyphs out. Mixed text is split into runs by
> bidi level (UAX #9), script (UAX #24) and font, as a browser does for a
> `font-family` list, and each run is shaped with HarfRust, the HarfBuzz
> project's Rust port. Text no font covers is reported, never dropped.

> [!TIP]
> **Want everything in one dependency?** Use [`otf-fonts`](https://crates.io/crates/otf-fonts):
> it re-exports this crate and `otf-fonts-core`.

## Use it

```rust
use otf_fonts_core::{Font, Variations};
use otf_fonts_shape::{ShapeOptions, Shaper, shape_text};

let load = |path: &str| -> Result<Shaper, Box<dyn std::error::Error>> {
    let font = Font::from_bytes(std::fs::read(path)?.into(), 0)?;
    Ok(Shaper::new(&font, &Variations::new())?)
};
let stack = [load("NotoSans-Regular.ttf")?, load("NotoSansTamil-Regular.ttf")?, load("NotoSansArabic-Regular.ttf")?];

let shaped = shape_text(&stack, "Invoice 1042 — வணக்கம் — مرحبا", &ShapeOptions::new(12.0))?;
for run in shaped.visual_runs() {
    println!("font {} {} level {}: {} glyphs", run.font, run.script, run.level, run.glyphs.len());
}
println!("width {}, uncovered {:?}", shaped.width(), shaped.missing);
```

Each glyph carries its ID, its cluster (a byte offset into the text), its
advance and offset, and whether a line may break before it without
reshaping.

## API

| Item | Purpose |
| --- | --- |
| `Shaper` | A font at one variation location, ready to shape; `shape` for a single run |
| `shape_text` | Itemize and shape mixed text across a font stack |
| `shape_line`, `shape_segments`, `Segment` | Shape one line of a paragraph for layout; `shape_segments` gives each part of the line its own stack and options |
| `ShapedParagraph` | Shape a paragraph once and take its lines from it, as `shape_segments` gives them |
| `ShapeOptions`, `Feature`, `Direction` | Size, OpenType features, base direction, script and language |
| `ShapedText`, `GlyphRun`, `Glyph` | Runs in logical order, `visual_runs` for display order, positioned glyphs |
| `Error` | Font errors, over-long text, an empty font stack |

## How text is split

| Step | Rule |
| --- | --- |
| **Bidi** | UAX #9 with ICU's Unicode data; base direction from `ShapeOptions::direction` or the first strong character |
| **Script** | ICU `Script`; Common and Inherited characters take the script before them at the same bidi level, else the one after |
| **Font** | Per grapheme cluster: the first font in the stack that covers all of it; spaces and punctuation stay in the run before them at the same level; marks fall back with their base |
| **Shape** | One HarfRust call per run, with up to 5 characters of context on each side |

## Checked against references

| Check | Result |
| --- | --- |
| HarfBuzz 15 on Latin (TrueType, CFF, CFF2, variable), Tamil, Devanagari, Arabic, Hebrew, Thai and Japanese, plus mixed-script fallback | Identical glyphs, clusters, advances and offsets |
| Unicode 18 `BidiCharacterTest.txt` | All 91,707 lines, levels and display order |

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
