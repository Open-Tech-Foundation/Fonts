<div align="center">

# Fonts

***Load, shape, lay out and subset fonts: pure Rust, built for untrusted input***

[crates.io](https://crates.io/crates/otf-fonts-core) | [Docs](https://docs.rs/otf-fonts-core) | [Plan](https://github.com/Open-Tech-Foundation/Fonts/blob/main/docs/00-proposal.md)

</div>

<div align="right">

*An [Open Tech Foundation](https://opentechf.org/) project*

</div>

> Fonts take bytes and return plain values: names, metrics, glyph outlines and,
> as the phases land, shaped runs, laid-out paragraphs and subsets. No file I/O,
> no `unsafe`, and a malformed font is an error, never a panic.

```rust
use otf_fonts_core::{Font, Tag, Variations};

let font = Font::from_bytes(std::fs::read("NotoSans[wdth,wght].ttf")?.into(), 0)?;
println!("{:?} has {} glyphs", font.info().family, font.info().glyph_count);

let bold = font.instance(16.0, &Variations::new().set(Tag::new(b"wght"), 700.0))?;
let a = font.glyph_id('A').ok_or("no A")?;
println!("advance {:?}, path {}", bold.advance(a), bold.path(a)?.to_svg(2));
```

One `Instance` resolves the variation location once; metrics, advances and
outlines from it are then cheap, and both `Font` and `Instance` can be shared
across threads.

> [!NOTE]
> **In development, not yet released.** Phase F1 (load, inspect, outlines) is
> under way; the API can change before 1.0. See the
> [changelog](https://github.com/Open-Tech-Foundation/Fonts/blob/main/CHANGELOG.md).

## Why Fonts

| Need | How Fonts meets it |
| --- | --- |
| 🧩 **One font stack for the ecosystem** | PDF, 2D-Engine, Pixels and ES-Runtime all get fonts from here, so there is one parser, one shaper and one version of each in every build. |
| 🦀 **Pure Rust** | No FreeType, HarfBuzz or fontconfig; builds the same on every platform. |
| 🔒 **Safe on hostile input** | `unsafe` is forbidden; malformed fonts are errors, never panics; every target is fuzzed. |
| 🧪 **Checked against references** | Names, metrics, cmaps, advances and every glyph outline are compared with fontTools across a pinned corpus. |
| 📦 **Stable types** | Our own types at the API, so a Fontations upgrade is a release here, not a breaking change for you. |

## Compared with other libraries

| | **Fonts** | FreeType + HarfBuzz | Fontations (`skrifa`, `harfrust`) |
| --- | --- | --- | --- |
| **Written in** | Rust | C / C++ | Rust |
| **Memory-safe** | Yes, no `unsafe` | No | Yes |
| **Scope** | Load, shape, lay out, subset, match | Load, render, hint, shape, subset | Parse, outlines, shape |
| **Paragraph layout and fallback** | Planned (F2, F3) | No | No |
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
| [**2D-Engine**](https://github.com/Open-Tech-Foundation/2D-Engine) | Glyph outlines, shaping and fallback for glyph runs |
| [**Pixels**](https://github.com/Open-Tech-Foundation/Pixels) | Text in its drawing API, through 2D-Engine |

## Install

```sh
cargo add otf-fonts-core
```

Requires Rust 1.88+.

## API

| Item | Purpose |
| --- | --- |
| `Font` | One font from a `.ttf`, `.otf`, `.ttc` or `.otc`; `count` the fonts in a file |
| `FontInfo`, `Style`, `Axis`, `OutlineFormat` | Names, weight, stretch, style, variation axes and outline format |
| `Embedding`, `EmbeddingPermission` | `OS/2` `fsType` rights: may this font be embedded, or subset? |
| `Font::glyph_id`, `Font::chars` | Character coverage and the cmap |
| `Variations`, `Instance` | A size and a position on the variation axes |
| `Metrics`, `Decoration` | Ascent, descent, line gap, x and cap height, underline and strikeout |
| `Pen`, `Path`, `PathCommand` | Glyph outlines as path commands; `Path::to_svg` for SVG path data |
| `GlyphId`, `Tag`, `Error` | Glyph indices, OpenType tags and the error type |

## Crates

| Crate | Role | Phase |
| --- | --- | --- |
| [`otf-fonts-core`](https://crates.io/crates/otf-fonts-core) | Load, inspect, metrics, cmap, outlines, variations | F1, in progress |
| `otf-fonts-shape` | Shaping, script itemization, bidi, fallback | F2 |
| `otf-fonts-layout` | Paragraphs: line breaking, wrapping, alignment, ellipsis | F3 |
| `otf-fonts-subset` | Subsetting for embedding | F4 |
| `otf-fonts-system` | Optional system font discovery | F5 |
| `otf-fonts-woff` | WOFF and WOFF2 decoding | F6 |
| `otf-fonts` | **Start here** once released: the facade over everything above | With F2 |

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
| [CHANGELOG.md](https://github.com/Open-Tech-Foundation/Fonts/blob/main/CHANGELOG.md) | What changed, per release |
| [corpus/fonts](https://github.com/Open-Tech-Foundation/Fonts/tree/main/corpus/fonts) | The committed test fonts and where they come from |

## Develop

```sh
tsr ci            # fmt, clippy, readmes, tests, docs
tsr corpus:fetch  # the external test corpus, at pinned commits
tsr fonttools     # compare everything read with fontTools (needs fonttools)
tsr fuzz          # a short run of every fuzz target (nightly + cargo-fuzz)
tsr msrv          # build on Rust 1.88
tsr deny          # licences, advisories and the single Fontations pin
```

Tasks are defined in `tasks.toml` and run with [tsr](https://tsr.opentechf.org).

## License

Apache-2.0 — see [LICENSE](https://github.com/Open-Tech-Foundation/Fonts/blob/main/LICENSE) and [NOTICE](https://github.com/Open-Tech-Foundation/Fonts/blob/main/NOTICE).
