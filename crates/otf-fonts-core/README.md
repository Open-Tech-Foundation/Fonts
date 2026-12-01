# otf-fonts-core

Load and inspect fonts for the [OTF ecosystem](https://github.com/Open-Tech-Foundation/Fonts):
TrueType, OpenType/CFF/CFF2, collections (`.ttc`/`.otc`) and variable fonts.

- **Bytes in, no I/O.** A `Font` holds the font file as `Arc<[u8]>` and never opens a file.
- **Built for untrusted input.** No `unsafe`, no panics: a malformed font is an `Error`.
- **Stable types.** Names, metrics, glyph IDs and embedding rights come out as this crate's
  own types, so a Fontations upgrade is not a breaking change for you.

```rust,no_run
use otf_fonts_core::Font;

let bytes = std::fs::read("NotoSans-Regular.ttf")?;
let font = Font::from_bytes(bytes.into(), 0)?;

let info = font.info();
println!("{:?} {:?}, weight {}", info.family, info.subfamily, info.weight);

let metrics = font.metrics(16.0)?;
println!("ascent {} descent {}", metrics.ascent, metrics.descent);

if let Some(rights) = info.embedding {
    println!("may embed a subset: {}", rights.allows_subset_embedding());
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

Built on [Fontations](https://github.com/googlefonts/fontations). Licensed under Apache-2.0.
