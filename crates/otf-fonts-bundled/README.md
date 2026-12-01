<div align="center">

# otf-fonts-bundled

***Fallback fonts in the binary, for machines with no fonts installed***

[crates.io](https://crates.io/crates/otf-fonts-bundled) | [Docs](https://docs.rs/otf-fonts-bundled) | [Fonts](https://github.com/Open-Tech-Foundation/Fonts)

</div>

<div align="right">

*An [Open Tech Foundation](https://opentechf.org/) project*

</div>

> Server containers often have no fonts at all, so anything that draws text
> fails or prints boxes. This crate compiles three Noto fonts into the
> binary: Noto Sans (Latin, Greek, Cyrillic), Noto Sans Tamil and Noto Sans
> Arabic, about 1.2 MB. `otf-fonts-system` adds them after the system's own
> fonts through its default `bundled-fallback` feature.

> [!TIP]
> **Want everything in one dependency?** Use [`otf-fonts`](https://crates.io/crates/otf-fonts):
> its default features include system fonts with this fallback.

## Use it

```rust
use otf_fonts_core::{Collection, Query};

let mut fonts = Collection::new();
otf_fonts_bundled::add_to(&mut fonts);
let tamil = fonts.match_char(&Query::family("Noto Sans"), 'வ');
```

## Fonts

| File | Family | Version | Source |
| --- | --- | --- | --- |
| `NotoSans-Regular.ttf` | Noto Sans | 2.015 | [notofonts.github.io](https://github.com/notofonts/notofonts.github.io) `7a35fe34`, `fonts/NotoSans/full/ttf/` |
| `NotoSansTamil-Regular.ttf` | Noto Sans Tamil | 2.004 | same commit, `fonts/NotoSansTamil/full/ttf/` |
| `NotoSansArabic-Regular.ttf` | Noto Sans Arabic | 2.013 | same commit, `fonts/NotoSansArabic/full/ttf/` |

All three are unmodified, allow subset embedding (`fsType` 0), and are
Copyright 2022 The Noto Project Authors.

## License

The code is Apache-2.0 — see [LICENSE](https://github.com/Open-Tech-Foundation/Fonts/blob/main/LICENSE).
The fonts are licensed under the [SIL Open Font License 1.1](https://github.com/Open-Tech-Foundation/Fonts/blob/main/crates/otf-fonts-bundled/fonts/OFL.txt),
available as `otf_fonts_bundled::LICENSE`; ship it with binaries that include them.
