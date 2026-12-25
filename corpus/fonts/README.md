# Test fonts

Small fonts the unit and integration tests load, and the seeds for every fuzz
target (`scripts/fuzz.sh`). All are licensed under the SIL Open Font License
1.1 ([OFL.txt](OFL.txt)); see the repository `NOTICE`.

| File | Format | Source | SHA-256 |
|---|---|---|---|
| `NotoSansHebrew-Regular.ttf` | TrueType (`glyf`), static | Debian `fonts-noto-core` 20201225-2 | `436900d5ad77d33e4234247f3076eaecd25b92b9bea0519514f684140e3566a7` |
| `Cantarell-VF.otf` | CFF2, variable (`wght` 100–800) | Debian `fonts-cantarell` 0.303.1-4 | `2b77edbd4fef6bb2683dd25dba4c7ba285ad07d6566291623a4225af789a3aaf` |
| `NotoSansTamil-Regular.ttf` | TrueType, static, Tamil shaping | notofonts.github.io `7a35fe34`, `fonts/NotoSansTamil/full/ttf/` | `0afbc221964b6048c6d771c525be474d21b288a621dce0fafedd695cc5c98e4e` |
| `NotoSansArabic-Regular.ttf` | TrueType, static, Arabic joining | notofonts.github.io `7a35fe34`, `fonts/NotoSansArabic/full/ttf/` | `7ed3fe069312aceac454f17cf613a30f95271d6ed7ce58005ed4d016bd3823d7` |
| `LongContext-Test.ttf` | TrueType, static: boxes for `a`, `b`, `x`, `y` and the space, with contextual rules that reach over 24 letters | `scripts/make-context-test-font.py`, from nothing | `7fcdfeb534ecbab983d2c965d037651465833f182c1fa69a77ea9c46f6e4e60c` |
| `NotoSansJP-Subset.otf` | CID-keyed CFF, static; CIDs differ from glyph IDs | noto-cjk `f8d15753`, `Sans/SubsetOTF/JP/NotoSansJP-Regular.otf`, cut by `scripts/make-test-fonts.py` | `c54483d88ce3f590b98fcf5647d0f3c8e0e6af959f0c14bf42e889f4afc6354c` |
| `NotoSansVF-Colr.ttf` | `NotoSansVF-Subset.ttf` with `COLR` (v0 and v1, variable) and `CPAL` (two palettes) added: every brush, transforms, glyph clips and clip boxes, composites, `PaintColrGlyph`, the foreground colour, a variable paint and clip box, a v0-only and a v0-and-v1 glyph. Valid: OTS and HarfBuzz accept it. Its broken-on-purpose twin, with a cycle and a too-deep graph, is `crates/otf-fonts-core/tests/fixtures/NotoSansVF-ColrDamaged.ttf`, kept out of this directory | `scripts/make-colr-test-font.py`, which lists every glyph's paint | `fb286227a7b0a6f2c604edf094c28db09feb2091b1dce2dd505d0ce7edc42eba` |
| `NotoColorEmoji-Subset.ttf` | `CBDT`/`CBLC` colour emoji (one 109 ppem strike of PNGs), `GSUB` flag ligature: 😀, 👍, 🇮🇳 | Debian `fonts-noto-color-emoji` 2.051-0+deb13u1, cut by `scripts/make-bitmap-test-fonts.py` | `7da7453a20c212217fe6fa0fa5fd162b93be62edb108efd9c9a4e513e79b2c6f` |
| `NotoSansVF-Sbix.ttf` | `NotoSansVF-Subset.ttf` with an `sbix` table: 32 and 64 ppem strikes of PNGs with origin offsets, plus a JPEG and a `dupe` entry | `scripts/make-bitmap-test-fonts.py` | `d9b135fac2ec645c8b1bbed67b5b4e1a97993cc2d8f2508b971fa64d5ffb1f22` |
| `NotoSansVF-Subset.ttf` | TrueType, variable (`wdth` 62.5–100, `wght` 100–900; `gvar`, `HVAR`, `MVAR`, `avar`), composites | notofonts.github.io `7a35fe34`, `fonts/NotoSans/unhinted/variable-ttf/`, cut by `scripts/make-test-fonts.py` | `8568597f48a4ffbf808e9eb2e37cfdb6366aba3763fef37a9fce98b347e72331` |

Expected values in the tests come from fontTools and HarfBuzz on these exact files. A
collection (`.ttc`) is built from both inside the tests rather than committed.

The larger corpus (Noto families, Source Sans 3, Source Serif 4) is listed in
[`corpus/sources.tsv`](../sources.tsv) and fetched at pinned commits with
`tsr corpus:fetch`; `tsr fonttools` checks everything against fontTools
(docs/DECISIONS.md D11).
