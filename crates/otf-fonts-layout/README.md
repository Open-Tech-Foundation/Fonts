<div align="center">

# otf-fonts-layout

***Lay out paragraphs: line breaking, wrapping, bidi, alignment and ellipsis***

[crates.io](https://crates.io/crates/otf-fonts-layout) | [Docs](https://docs.rs/otf-fonts-layout) | [Fonts](https://github.com/Open-Tech-Foundation/Fonts)

</div>

<div align="right">

*An [Open Tech Foundation](https://opentechf.org/) project*

</div>

> Text and a font stack in, positioned glyphs out: lines broken at UAX #14
> opportunities to fit a width, each reordered for display on its own, aligned
> or justified, with an ellipsis where text is cut. Plain styled text, not
> HTML or CSS: what PDF creation, text boxes and canvas text need.

> [!TIP]
> **Want everything in one dependency?** Use [`otf-fonts`](https://crates.io/crates/otf-fonts):
> it re-exports this crate with shaping and font loading.

## Use it

```rust
use otf_fonts_core::{Font, Variations};
use otf_fonts_layout::{Align, LayoutOptions, layout};
use otf_fonts_shape::Shaper;

let load = |path: &str| -> Result<Shaper, Box<dyn std::error::Error>> {
    let font = Font::from_bytes(std::fs::read(path)?.into(), 0)?;
    Ok(Shaper::new(&font, &Variations::new())?)
};
let stack = [load("NotoSans-Regular.ttf")?, load("NotoSansArabic-Regular.ttf")?];

let options = LayoutOptions::new(12.0).width(200.0).align(Align::Justify).max_lines(4, "…");
let block = layout(&stack, "Invoice 1042: paid in full — شكرا لك", &options)?;
for line in &block.lines {
    for run in &line.runs {
        for glyph in &run.glyphs {
            // Draw glyph.id from stack[run.font] with its origin at (glyph.x, glyph.y).
        }
    }
}
println!("{} lines, {} × {}", block.lines.len(), block.width, block.height);
```

Coordinates start at the top left with y growing downwards, as in a canvas;
each glyph's `y` is on its line's baseline.

## API

| Item | Purpose |
| --- | --- |
| `layout` | Lay out text across a font stack |
| `LayoutOptions` | Size and shaping, width, alignment, line height, line limit, ellipsis, wrapping, tab size |
| `Align`, `LineHeight` | Start, end, left, right, centre, justify; normal, relative or fixed line height |
| `Layout`, `Line` | Lines with their text range, position, width, baseline and metrics; block size, whether text was cut, uncovered text; `glyph_texts` gives each glyph's text for a PDF `ToUnicode` map or a font subset |
| `PositionedRun`, `PositionedGlyph` | Runs in visual order with a font each; glyphs at their final position |
| `Error` | Shaping errors and invalid widths or spacing |

## Behaviour

| Topic | Rule |
| --- | --- |
| **Line breaks** | UAX #14 for Unicode 18 (ICU4X), matching every line of Unicode's `LineBreakTest.txt`; hard breaks at line feed, CR LF, U+2028, U+2029 |
| **Wrapping** | Greedy fill; spaces at the end of a line hang outside the width; a word wider than the line breaks between grapheme clusters (`break_words`) |
| **Bidi** | Levels per paragraph, rules L1 and L2 per line, so trailing spaces and run order are right for each line |
| **Alignment** | Start and end follow each paragraph's direction; justify widens word spaces on all but a paragraph's last line |
| **Ellipsis** | With `max_lines`, or `no_wrap` and a width: text is cut at a grapheme boundary and the ellipsis placed at the line's end in its direction |
| **Line height** | `Normal` uses the largest ascent, descent and gap of the fonts on the line; the rest is shared above and below (CSS half-leading) |
| **Tabs** | Stops every `tab_size` spaces of the first font |

## Features

| Feature | Default | Adds |
| --- | --- | --- |
| `complex-scripts` | Yes | Dictionary line breaking for Thai, Lao, Khmer and Myanmar, which do not put spaces between words. Without it they break only at spaces and punctuation |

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
