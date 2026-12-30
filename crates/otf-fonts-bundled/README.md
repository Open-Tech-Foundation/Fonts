<div align="center">

# otf-fonts-bundled

***Fallback fonts in the binary, for machines with no fonts installed***

[crates.io](https://crates.io/crates/otf-fonts-bundled) | [Docs](https://docs.rs/otf-fonts-bundled) | [Fonts](https://github.com/Open-Tech-Foundation/Fonts)

</div>

<div align="right">

*An [Open Tech Foundation](https://opentechf.org/) project*

</div>

> Server containers often have no fonts at all, so anything that draws text
> fails or prints boxes. This crate compiles Noto Sans and 235 symbols into
> the binary, about 0.9 MB: Latin, Greek, Cyrillic and Devanagari text,
> currency and punctuation, plus arrows, math, check marks, shapes and
> signs. `otf-fonts-system` adds them after the system's own fonts through
> its default `bundled-fallback` feature.

> [!TIP]
> **Want everything in one dependency?** Use [`otf-fonts`](https://crates.io/crates/otf-fonts):
> its default features include system fonts with this fallback.

## Use it

```rust
use otf_fonts_core::{Collection, Query};

let mut fonts = Collection::new();
otf_fonts_bundled::add_to(&mut fonts);
// Noto Sans draws ₹ and नमस्ते; fallback finds ✓ and → in the symbol fonts.
let check = fonts.match_char(&Query::family("Noto Sans"), '✓');
```

The fonts are never copied to the heap: the system loads what is used of them
from the binary, once for all processes of the program. To use one yourself,
pass its `data` in `FONTS` to `Font::from_static`.

## What it covers

| Covered | From |
| --- | --- |
| Latin, Greek, Cyrillic; Devanagari (Hindi, Marathi, Nepali, …) with its conjuncts | Noto Sans |
| Currency (₹ € £ ¥ ₩ ₽ …), punctuation and typography (© ® ™ § • … – —), measurement (℃ № µ Ω) | Noto Sans |
| Arrows (← → ⇒ ↻ ➜), math (≤ ≥ ≠ ≈ ∞ √ ∑ ∫), check marks and boxes (✓ ✗ ☐ ☑), shapes (● ■ ▲ ▶ ★), numbers in circles (① ❶ ⓘ), signs (⚠ ⚙ ☎ ✉ ♥ ☀), keyboard and media keys (⌘ ⌥ ⇧ ⌫ ⏎ ⏯ ⏻) | Subsets of Noto Sans Symbols 2, Noto Sans Math and Noto Sans Symbols, listed in [`symbols.txt`](https://github.com/Open-Tech-Foundation/Fonts/blob/main/crates/otf-fonts-bundled/symbols.txt) |

**Not bundled:** other scripts (Tamil, Arabic, Hebrew, Thai, CJK, …),
emoji, box drawing, serif and monospaced faces. A server that needs them
installs fonts (for example Debian's `fonts-noto-core` and
`fonts-noto-cjk`), which `otf-fonts-system` finds, or loads font files
itself with `Collection::add_data`. Characters no font covers are reported
by shaping and layout, not dropped.

## Fonts

| File | Family | Version | Source | SHA-256 |
| --- | --- | --- | --- | --- |
| `NotoSans-Regular.ttf` | Noto Sans | 2.015 | [notofonts.github.io](https://github.com/notofonts/notofonts.github.io) `7a35fe34`, `fonts/NotoSans/full/ttf/`, unmodified | |
| `NotoSansSymbols2-Subset.ttf` | Noto Sans Symbols 2 | 2.008 | same commit, `fonts/NotoSansSymbols2/full/ttf/`, subset | `e8a0adceef9eb5dcf624d6430f9ed7a294fb8e0f9dd81ac83f081bf93ca8b8d8` |
| `NotoSansMath-Subset.ttf` | Noto Sans Math | 3.000 | same commit, `fonts/NotoSansMath/full/ttf/`, subset | `398829f8bedae70d41c3237e11ef1f3cdf87c7580cf58cdd3255b630c6ca1806` |
| `NotoSansSymbols-Subset.ttf` | Noto Sans Symbols | 2.003 | same commit, `fonts/NotoSansSymbols/full/ttf/`, subset | `27f70dcbb5732a11f86800ab330f675e5780fd1edc683cd559766d17e8083e77` |

The subsets keep only the symbols in `symbols.txt`, with hinting, and are
made by [`scripts/make-bundled-symbols.py`](https://github.com/Open-Tech-Foundation/Fonts/blob/main/scripts/make-bundled-symbols.py)
with this project's own subsetter; it checks the sources' SHA-256 and
refuses a symbol Noto Sans already has. Rebuilding gives the same bytes.
All four fonts allow subset embedding (`fsType` 0) and declare no Reserved
Font Name. Noto Sans and the Symbols fonts are Copyright 2022 The Noto
Project Authors; Noto Sans Math is Copyright 2022 Google LLC.

## License

The code is Apache-2.0 — see [LICENSE](https://github.com/Open-Tech-Foundation/Fonts/blob/main/LICENSE).
The fonts are licensed under the [SIL Open Font License 1.1](https://github.com/Open-Tech-Foundation/Fonts/blob/main/crates/otf-fonts-bundled/fonts/OFL.txt),
available as `otf_fonts_bundled::LICENSE`; ship it with binaries that include them.
