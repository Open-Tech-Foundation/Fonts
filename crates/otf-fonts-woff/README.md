<div align="center">

# otf-fonts-woff

***Decode WOFF and WOFF2 web fonts to OpenType, byte-identical to fontTools***

[crates.io](https://crates.io/crates/otf-fonts-woff) | [Docs](https://docs.rs/otf-fonts-woff) | [Fonts](https://github.com/Open-Tech-Foundation/Fonts)

</div>

<div align="right">

*An [Open Tech Foundation](https://opentechf.org/) project*

</div>

> Turns the fonts web pages serve, `.woff` and `.woff2`, back into the
> TrueType or CFF font they were made from, ready for `Font::from_bytes`.
> WOFF2's transformed `glyf`, `loca` and `hmtx` tables are rebuilt glyph by
> glyph. Output matches fontTools' decompression byte for byte. Bytes in,
> bytes out: no other Fonts crate is needed.

> [!TIP]
> **Want everything in one dependency?** Use [`otf-fonts`](https://crates.io/crates/otf-fonts),
> whose default `woff` feature re-exports this crate as `decode_woff`.

## Use it

```rust
let web = std::fs::read("NotoSans-Regular.woff2")?;
let sfnt = otf_fonts_woff::decode(&web)?;
let font = otf_fonts_core::Font::from_bytes(sfnt.into(), 0)?;
```

## API

| Item | Purpose |
| --- | --- |
| `decode` | WOFF or WOFF2 to OpenType, with the default limits |
| `decode_with`, `Options` | The same, with a different `max_size` |
| `format`, `Format` | Which container the bytes claim to be, from the signature |
| `Error` | `NotWoff`, `Malformed`, `TooLarge` or `Unsupported` |

## Behaviour

| Topic | Rule |
| --- | --- |
| **Output** | Byte-identical to `fonttools ttLib.woff2 decompress`: the directory sorted by tag, tables in OpenType's recommended order, padded to 4 bytes, checksums and `head.checkSumAdjustment` recomputed |
| **WOFF2 transforms** | `glyf` and `loca` rebuilt as fontTools compiles them: shortest coordinate forms, repeat counts, component formats chosen from the values, glyphs padded to even lengths when short offsets fit. A transformed `hmtx` takes omitted bearings from each glyph's `xMin` |
| **One difference** | A rebuilt `hmtx` keeps the font's `numberOfHMetrics`. fontTools trims trailing equal advances without updating `hhea`, which the OpenType Sanitizer rejects |
| **Limits** | 300 MiB of decompressed data and output by default; past 1 MiB, no more than 100 times the compressed size. Both are checked before decompressing |
| **Hostile input** | Every length is checked; damage is an `Error`, never a panic. Fuzzed |
| **Not decoded** | WOFF2 collections (`ttcf`) and reserved transform versions are `Unsupported`. Metadata and private data blocks are ignored |

## Dependencies

[`otf-compress`](https://crates.io/crates/otf-compress) for zlib and Brotli.
Its Brotli decoder is Dropbox's pure-Rust port of Google's, with `unsafe`
off and an output limit.

## Part of Fonts

| Crate | Role |
| --- | --- |
| [`otf-fonts`](https://crates.io/crates/otf-fonts) | The facade most users want |
| [`otf-fonts-core`](https://crates.io/crates/otf-fonts-core) | Load, inspect, metrics, cmap, outlines, variations, matching |
| [`otf-fonts-shape`](https://crates.io/crates/otf-fonts-shape) | Shaping, itemization, bidi, fallback |
| [`otf-fonts-layout`](https://crates.io/crates/otf-fonts-layout) | Paragraph layout |
| [`otf-fonts-subset`](https://crates.io/crates/otf-fonts-subset) | Subsetting for embedding |
| [`otf-fonts-system`](https://crates.io/crates/otf-fonts-system) | System font discovery |
| [`otf-fonts-bundled`](https://crates.io/crates/otf-fonts-bundled) | Fallback fonts in the binary |
| [`otf-fonts-woff`](https://crates.io/crates/otf-fonts-woff) | WOFF and WOFF2 decoding |

## License

Apache-2.0 — see [LICENSE](https://github.com/Open-Tech-Foundation/Fonts/blob/main/LICENSE).
