<div align="center">

# otf-fonts-system

***Find the fonts installed on Linux, macOS and Windows, without fontconfig***

[crates.io](https://crates.io/crates/otf-fonts-system) | [Docs](https://docs.rs/otf-fonts-system) | [Fonts](https://github.com/Open-Tech-Foundation/Fonts)

</div>

<div align="right">

*An [Open Tech Foundation](https://opentechf.org/) project*

</div>

> Walks the platform's font directories and adds every face to a
> `Collection`, where CSS Fonts 4 matching picks fonts by family, weight,
> width and style. Each file is described from a few small tables, and its
> bytes are read only when a match first needs it, so scanning hundreds of
> fonts takes milliseconds. Bundled Noto fonts keep text rendering on
> machines with no fonts, such as server containers.

> [!TIP]
> **Want everything in one dependency?** Use [`otf-fonts`](https://crates.io/crates/otf-fonts)
> with its `system` and `bundled-fallback` features.

## Use it

```rust
use otf_fonts_core::{Collection, Generic, Query};

let mut fonts = Collection::new();
let report = otf_fonts_system::add_system_fonts(&mut fonts);
println!("{} faces from {} files", report.faces, report.files);

// The face CSS would pick, and the variation settings that give it.
let query = Query::family("Noto Sans").or_generic(Generic::SansSerif).weight(700.0);
let heading = fonts.match_font(&query);

// A font stack for mixed text: the query's fonts, then fallbacks.
let stack = fonts.stack(&query, "Invoice 1042 — வணக்கம் — مرحبا");
```

Build a `Shaper` from each match's `font` and `variations` and pass the
stack to `shape_text` or `layout`.

## API

| Item | Purpose |
| --- | --- |
| `add_system_fonts` | Scan the platform's directories, set generic families, add the bundled fallback |
| `add_fonts_in`, `ScanOptions` | Scan chosen directories, with limits on files, depth and file size |
| `font_dirs` | The platform's font directories |
| `set_generic_families` | `sans-serif`, `serif`, `monospace`, `system-ui`, … to the platform's usual fonts |
| `Report` | Faces and files found, files skipped and why, whether a limit was hit |
| `FileSource` | A font file read on first use and shared by its faces |

Matching itself (`Collection`, `Query`, `match_font`, `match_char`,
`stack`) is in `otf-fonts-core`, so it also works on fonts you load
yourself.

## Behaviour

| Topic | Rule |
| --- | --- |
| **Directories** | Linux: `~/.local/share/fonts`, `~/.fonts`, `fonts` in each `$XDG_DATA_DIRS`. macOS: `~/Library/Fonts`, `/Library/Fonts`, `/System/Library/Fonts`, `/Network/Library/Fonts`. Windows: the user's and `%WINDIR%\Fonts`. User fonts first |
| **Files** | `.ttf`, `.otf`, `.ttc`, `.otc`, any case; subdirectories and symlinks followed, loops and repeats skipped |
| **Order** | Directory order, then file name, so the same files give the same collection and the same matches |
| **Limits** | 50,000 files, depth 16, 512 MiB per file by default; a hit limit is reported, not an error |
| **Reading** | A face is described from `name`, `OS/2`, `head`, `hhea`, `maxp`, `post`, `cmap` and `fvar` only; the file is read in full on first match and kept |
| **Errors** | None: an unreadable file is listed in `Report::skipped`; a file removed after the scan is passed over by matching |
| **Empty machines** | With `bundled-fallback` (default), Noto Sans and the bundled symbol fonts are added last, and Noto Sans ends every generic family's list |

## Features

| Feature | Default | Adds |
| --- | --- | --- |
| `bundled-fallback` | Yes | Noto Sans (Latin, Greek, Cyrillic, Devanagari) and 235 symbols compiled in (about 0.9 MB, OFL-1.1), through [`otf-fonts-bundled`](https://crates.io/crates/otf-fonts-bundled) |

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
