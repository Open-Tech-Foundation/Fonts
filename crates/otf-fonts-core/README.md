<div align="center">

# otf-fonts-core

***Load and inspect fonts: names, metrics, coverage, outlines and variations***

[crates.io](https://crates.io/crates/otf-fonts-core) | [Docs](https://docs.rs/otf-fonts-core) | [Fonts](https://github.com/Open-Tech-Foundation/Fonts)

</div>

<div align="right">

*An [Open Tech Foundation](https://opentechf.org/) project*

</div>

> The bottom of the Fonts stack. A `Font` holds a TrueType, OpenType/CFF/CFF2
> or collection file as shared bytes and answers questions about it; an
> `Instance` fixes a size and a variation location for metrics, advances,
> outlines and colour glyphs. No I/O, no `unsafe`, no panics on malformed
> input.

## Use it

```rust
use otf_fonts_core::{Font, Tag, Variations};

let bytes = std::fs::read("NotoSans[wdth,wght].ttf")?;
let font = Font::from_bytes(bytes.into(), 0)?;

let info = font.info();
println!("{:?} {:?}, weight {}", info.family, info.subfamily, info.weight);
if let Some(rights) = info.embedding {
    println!("may embed a subset: {}", rights.allows_subset_embedding());
}

let bold = font.instance(16.0, &Variations::new().set(Tag::new(b"wght"), 700.0))?;
let metrics = bold.metrics()?;
let a = font.glyph_id('A').ok_or("no A")?;
println!("ascent {}, advance {:?}", metrics.ascent, bold.advance(a));
println!("{}", bold.path(a)?.to_svg(2));
```

Only the table directory is checked at load. Each call reads the tables it
needs, so a stripped subset, such as a font embedded in a PDF with little
more than `cmap` and `glyf`, still loads and answers what it can.

## Colour glyphs and emoji

Colour fonts are read as data for your renderer to draw, in font units, y up:

- **`COLRv1` and `COLRv0`:** `Instance::paint_color` walks a glyph's paint
  graph into your `ColorPainter`, with variations applied. The callbacks cover
  fills (solid, linear, radial, sweep), transforms, glyph and box clips, and
  layers with every composite mode. `Font::palette` gives the `CPAL` colours.
- **`sbix` (Apple Color Emoji) and `CBDT` (Noto Color Emoji on Linux and
  Android):** `Font::bitmap(glyph, ppem)` gives the PNG of the nearest size
  and the rectangle it covers.

```rust
use otf_fonts_core::{BitmapData, Font, Variations};

let emoji = Font::from_bytes(std::fs::read("NotoColorEmoji.ttf")?.into(), 0)?;
let grin = emoji.glyph_id('😀').ok_or("no 😀")?;
let instance = emoji.instance(64.0, &Variations::new())?;
match instance.color_format(grin)? {
    Some(format) => println!("{format:?}: walk it with instance.paint_color"),
    None => {
        if let Some(bitmap) = emoji.bitmap(grin, 64.0)? {
            if let BitmapData::Png(png) = bitmap.data {
                println!("{} PNG bytes over {:?}", png.len(), bitmap.rect);
            }
        }
    }
}
```

Damaged tables, paint cycles and runaway graphs are errors, and a walk or a
bitmap lookup allocates nothing. Not read: `SVG ` glyphs, monochrome `EBDT`
bitmaps and `sbix` images that are not PNG.

## API

| Item | Purpose |
| --- | --- |
| `Font` | One font from a `.ttf`, `.otf`, `.ttc` or `.otc`; `Font::count` for collections |
| `Font::from_static`, `Collection::add_static`, `FontData` | Fonts compiled into the program, used where they are without a copy |
| `FontInfo`, `Style`, `Axis`, `OutlineFormat` | Names, weight, stretch, style, variation axes and outline format |
| `Embedding`, `EmbeddingPermission` | `OS/2` `fsType` embedding rights |
| `Font::fingerprint` | A 64-bit FNV-1a fingerprint of the whole file, computed once and shared by clones; pair it with `Font::index` to catch fonts in the wrong order or the wrong collection (not a security measure) |
| `Font::glyph_id`, `Font::chars` | Character coverage and the cmap |
| `Variations`, `Instance` | A size and a position on the variation axes, by tag or as one value per axis in `fvar` order (`from_coordinates`) |
| `Metrics`, `Decoration` | Line metrics, x and cap height, underline and strikeout |
| `Pen`, `Path`, `PathCommand` | Glyph outlines as path commands, and SVG path data |
| `Instance::paint_color`, `ColorPainter`, `Brush`, `CompositeMode` | `COLRv1` and `COLRv0` colour glyphs walked as data, with variations applied: transforms, clips, layers and solid, linear, radial and sweep fills; `color_format` and `color_clip_box` |
| `Font::palette`, `Palette`, `Rgba` | `CPAL` palettes as straight-alpha sRGB |
| `Font::bitmap`, `Bitmap`, `BitmapData` | Colour bitmap glyphs (`sbix`, `CBDT`), as most emoji fonts store them: the PNG of the nearest strike and where it goes |
| `GlyphId`, `Tag`, `Error` | Glyph indices, OpenType tags and the error type |
| `Collection`, `Query`, `Match`, `Descriptors` | CSS Fonts 4 font matching over fonts you add, with ranges for variable fonts; `match_char` and `stack` for fallback; `add_deferred` and `FontSource` for faces loaded on first use |

## Part of Fonts

| Crate | Role |
| --- | --- |
| [`otf-fonts`](https://crates.io/crates/otf-fonts) | The facade most users want |
| [`otf-fonts-core`](https://crates.io/crates/otf-fonts-core) | Load, inspect, metrics, cmap, outlines, colour and bitmap glyphs, variations, matching |
| [`otf-fonts-shape`](https://crates.io/crates/otf-fonts-shape) | Shaping, itemization, bidi, fallback |
| [`otf-fonts-layout`](https://crates.io/crates/otf-fonts-layout) | Paragraph layout |
| [`otf-fonts-subset`](https://crates.io/crates/otf-fonts-subset) | Subsetting for embedding |
| [`otf-fonts-system`](https://crates.io/crates/otf-fonts-system) | System font discovery |
| `otf-fonts-woff` | Web fonts (planned) |

Built on [Fontations](https://github.com/googlefonts/fontations); none of its
types appear in this API.
| [`otf-fonts-woff`](https://crates.io/crates/otf-fonts-woff) | WOFF and WOFF2 decoding |

## License

Apache-2.0 — see [LICENSE](https://github.com/Open-Tech-Foundation/Fonts/blob/main/LICENSE).
