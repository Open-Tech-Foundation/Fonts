# otf-fonts — Decisions

ADR-style log. New decisions are appended; superseded ones are marked, not deleted.
The plan these decisions implement is [00-proposal.md](00-proposal.md).

## D1: The proposal is the plan of record
The workspace follows `docs/00-proposal.md`: its scope (§2), the decision to
build on Fontations and HarfRust (§3), principles P1–P6 (§4), crate split
(§5) and phases F0–F6 (§8). Where a later decision here differs from it, the
decision wins. The proposal is still marked Draft; F0 asks for its formal
acceptance as ADR-0001.

## D2: Dependency allowlist
Runtime dependencies are the proposal §7 table, pinned exactly in the root
`Cargo.toml` `[workspace.dependencies]`, at the versions in D5. Nothing else
may be added without an entry here first. `cargo deny` (`deny.toml`) enforces
licences (a subset of ES-Runtime's allowlist), sources (crates.io only) and
bans. Dev-only tooling that never ships, such as `libfuzzer-sys` in the
separate `fuzz` workspace, is outside the allowlist.

## D3: MSRV 1.88 (closes Q-05) (superseded by D28)
Verified against crates.io metadata on 2026-12-01: `read-fonts`, `skrifa` and
`harfrust` declare 1.85; `icu_properties`/`icu_segmenter` 2.3+ declare 1.88;
`skera` declares none. 1.88 matches PDF and is at or below 2D-Engine (1.93) and
ES-Runtime (1.97), so every consumer can build us. Checked by `tsr msrv`.

## D4: Crates join when first needed, under `crates/`
Like PDF, a crate joins the workspace in the phase that first needs it, so
merged code carries no empty stubs. F0 ships with `otf-fonts-core` alone; the
facade `otf-fonts` arrives with the second crate. Crates live under `crates/`
(as in PDF and Pixels) rather than at the root as drawn in proposal §5.

## D5: Fontations generation: read-fonts 0.47 (supersedes proposal §7 versions)
`skera` 0.10, the subsetter chosen for Q-03, depends on `read-fonts` 0.47 and
`skrifa` 0.50. The proposal pinned 0.46/0.49/`harfrust` 0.15 to match PDF,
which would block F4 under the one-`read-fonts` rule. We pin the newer
generation instead:

| Crate | Version |
|---|---|
| `read-fonts` | 0.47.0 |
| `skrifa` | 0.50.0 |
| `harfrust` | 0.16.2 (when `shape` lands) |
| `skera` | 0.10.0 (when `subset` lands) |

`harfrust` 0.16 also drops 0.15's exact `icu_properties = 2.2.0` pin.
`deny.toml` fails the build on a second `read-fonts` or `skrifa`. (The
original consequence, that PDF and 2D-Engine bump to this generation in a
coordinated release, is superseded by D8.)

## D6: Committed OFL test fonts
Two small OFL fonts (one TrueType, one CFF2 variable) are committed in
`corpus/fonts` with provenance and checksums, so `tsr test` needs no network.
Collections are built from them in tests. The large F1 corpus is fetched, not
committed. Reference values come from fontTools.

## D7: Font validation at load (superseded by D9)
`Font::from_bytes` checks the file signature (`0x00010000`, `OTTO`, `true`,
`ttcf`), the table directory, `head` (non-zero `unitsPerEm`) and `maxp`.
Other tables are read lazily, and damage there shows up as absent data
(`None`, empty iterators), never as a panic. A wrong signature is
`Error::NotAFont`; damage behind a valid signature is `Error::Malformed`.
WOFF/WOFF2 signatures are `NotAFont` here; decoding belongs to `otf-fonts-woff`.

## D8: Fonts is the ecosystem's only Fontations consumer
PDF, 2D-Engine, Pixels and ES-Runtime get font functionality from the
`otf-fonts-*` crates and do not depend on `read-fonts`, `skrifa`, `harfrust`
or `skera` directly. Fonts' allowlist (D2, D5) is the single pin, so one
`read-fonts` per build holds by construction and a Fontations upgrade is a
Fonts release, not a coordinated multi-repo bump. Together with P3 (no
Fontations types in our API), consumers never see Fontations at all.

Today only PDF is affected: `otf-pdf-font` uses `skrifa` to read embedded
TrueType/OpenType cmaps for text extraction. `Font::chars` and
`Font::glyph_id` cover that use (including the symbol-font `0xF000 + code`
lookup, as those are valid `char`s). PDF switches once `otf-fonts-core` is
published, since PDF consumes ecosystem crates from crates.io (PDF D14), and
then removes Fontations and `harfrust` from its own allowlist. Anything a
consumer needs that Fonts lacks is added here, not worked around downstream.

## D9: Load lazily; only the table directory is required
Supersedes D7's `head`/`maxp` requirement. Fonts embedded in PDFs are often
subsets stripped to a few tables, and text extraction needs only their
`cmap`, which PDF reads today without `head` or `maxp`. Rejecting such fonts
would make D8's switch a regression. `Font::from_bytes` therefore checks only
the signature and the table directory; each call reads the tables it needs,
reports absent data for anything missing, and `Font::metrics` fails with
`Error::MissingTable(head)` (or `Malformed` for a zero `unitsPerEm`) when it
cannot scale. The rest of D7 stands.

## D10: Outline precision follows skrifa (and FreeType)
Two measured differences from fontTools, both under one design unit, are
accepted rather than worked around:
- **CFF/CFF2 fractions.** Where a charstring carries fractional operands
  (Source Sans 3 VF has some; 5 of its 2478 glyphs are affected), skrifa
  draws points at whole design units; fontTools keeps the fraction (−40
  against −39.6). read-fonts keeps the fraction through `blend`; the rounding
  happens in skrifa's CFF drawing, which follows FreeType.
- **Scaled outlines.** At any size other than the font's units per em,
  coordinates are quantized to 1/64 unit (26.6 fixed point, as FreeType).

Both are invisible at rendering sizes, and they match what Chrome draws.
`Instance::outline` documents them; callers who need exact geometry draw at
`units_per_em` and scale themselves. The fontTools check allows 1 unit for
CFF/CFF2 outlines and 0.02 for TrueType.

## D11: F1 acceptance is a fontTools comparison over a pinned corpus
`scripts/check-fonttools.py` (`tsr fonttools`, its own CI job) compares names,
units per em, glyph count, fsType, axes, the full cmap, line metrics, x/cap
height, every advance and every outline with fontTools, at the default
instance and at each axis's minimum and maximum. The corpus is
`corpus/fonts` plus `corpus/external`, fetched at pinned commits
(`corpus/sources.tsv`): Noto Sans (static and variable, upright and italic),
Noto Sans Tamil, Devanagari, Arabic, Hebrew and Thai; Source Sans 3 (CFF,
TrueType, CFF2 and TrueType variable); Source Serif 4. There is no small,
freely licensed collection to fetch, so the check builds a `.ttc` and an
`.otc` with fontTools, tables shared between members. The Rust side is the
`dump` example, so the comparison runs the public API.

## D12: Unicode data from ICU4X `~2.2`; bidi from `unicode-bidi` (ICU version superseded by D19)
Added to the allowlist (D2) for F2:
- `icu_properties` and `icu_segmenter` `~2.2` (Unicode 17 data): script,
  script extensions, bidi class, default-ignorable, grapheme clusters, and
  line breaks in F3. Pinned with `~2.2` rather than exactly: ES-Runtime
  reaches ICU through `icu_collator`, which requires `icu_properties ~2.2.0`,
  so a newer minor here would put two ICU generations, with two Unicode
  versions, into its build.
- `unicode-bidi` 0.3.18 (Servo; MIT/Apache-2.0; no required dependencies) for
  the Unicode Bidirectional Algorithm, which ICU4X does not provide. Its
  input is text, not a binary format, so it is not on the primary attack
  surface; it has no RustSec advisories and one sound `unsafe` block (a
  `repr(transparent)` slice cast). It runs on ICU's bidi classes through
  `icu_properties`' `unicode_bidi` adapter, so every Unicode property comes
  from one version; bracket pairs come from its own small table.
- `harfrust` keeps its `icu` feature off and uses its own Unicode tables.

## D13: Itemization and fallback rules
`shape_text` splits text into runs of one bidi level, script and font:
- **Bidi:** UAX #9, each paragraph treated as one line (rule L1 applied per
  paragraph; F3 re-applies it per broken line). Base direction from
  `ShapeOptions::direction`, else the first strong character, else LTR.
- **Script:** Common and Inherited characters take the previous script when
  it is at the same bidi level, else the next real script, so a space
  between an embedded phrase and the text around it joins the text around it.
- **Font:** per grapheme cluster, the first font in the stack covering every
  visible character (default-ignorables, controls and format characters need
  not be covered). Clusters of only Common/Inherited characters prefer the
  previous cluster's font at the same level, so spaces and punctuation do not
  split a run; otherwise the CSS rule applies (first font in the list). A
  cluster no font covers fully goes to the first font covering its first
  visible character, so marks stay with their base; if none, it is listed in
  `ShapedText::missing` and shaped as `.notdef`.
- **Context:** each run is shaped with up to 5 characters on each side, as
  HarfBuzz keeps.
`Shaper::shape`, a single run, guesses direction and script exactly as
HarfBuzz's `guess_segment_properties` does (direction from the script), so it
matches `hb-shape` on the same text.

## D14: F2 acceptance
`scripts/check-harfbuzz.py` (`tsr harfbuzz`, its own CI job) shapes cases in
Latin (TrueType, CFF, CFF2 and TrueType variable; ligatures, kerning, `liga`
off, `smcp`, Serbian `locl`), Tamil, Devanagari, Arabic (joining, lam-alef,
digits), Hebrew with points, Thai and Japanese, plus four mixed-script
fallback cases, and requires glyph IDs, clusters, advances and offsets to be
identical to HarfBuzz 15 (uharfbuzz). Mixed cases reshape each of our runs
with HarfBuzz from the same substring and context, so itemization's choices
are checked too. The Unicode 17 `BidiCharacterTest.txt`, fetched with a
pinned SHA-256, runs as a unit test through the same bidi path: all 91,707
lines match. Noto Sans JP joins the fetched corpus for CJK.

## D15: Keep the SHA-256 object format
The GitHub repository was created with SHA-256 object IDs, unlike the other
Open Tech Foundation repositories (SHA-1). Decided 2026-12-01 to keep it.
Consequences, and what covers each:
- `actions/checkout` supports SHA-256 from v6.0.3; CI uses `@v6`.
- Cargo (libgit2) cannot open the repository, so `cargo publish` still works
  but omits `.cargo_vcs_info.json` (the commit a crate was built from) and
  does not refuse uncommitted changes. `tsr release:clean`
  (`scripts/check-clean-tree.sh`) runs before every publish instead, and the
  release tag records the commit.
- Other git tooling (the shared `release` tool included) is checked against
  SHA-256 before the first release.

## D16: Line breaking from ICU4X 2.2 (UAX #14 as of Unicode 15.1) (superseded by D19)
Line break opportunities come from `icu_segmenter`'s `LineSegmenter`.
ICU4X 2.2 implements UAX #14 as of Unicode 15.1 (its own test data is a
modified 15.1 `LineBreakTest`); 2.3 implements Unicode 17. ICU stays at
`~2.2` because ES-Runtime's `icu_collator` 2.2 requires `icu_collections
~2.2.0` and `icu_segmenter` 2.3 requires `~2.3.0`: Cargo cannot hold both,
so a bump here would stop ES-Runtime building (D12). Against Unicode 17's
`LineBreakTest.txt`, 321 of 19,338 lines differ, all from rules added after
15.1, and in every ordinary-text case ICU offers fewer breaks, not wrong ones:
- LB28a Brahmic orthographic syllables (AK, AP, AS, VF, VI)
- LB20.1 word-initial hyphen and LB21a Hebrew hyphen; the HH class
- LB15c `SP ÷ IS NU` (".35" after a space) and Unicode 16's LB25 numeric
  changes (`)` ÷ `%`, `%` ÷ `(`, `/` ÷ digit)
- LB19a East Asian quotation marks
- LB1 SA marks after a non-SA base; unassigned Extended_Pictographic
The conformance test names each category and fails on anything else, or if
the count grows. Bump ICU to 2.3+ with ES-Runtime and the list goes away.

Dictionary breaking for Thai, Lao, Khmer and Myanmar (which do not separate
words with spaces) uses ICU's dictionary data, several megabytes, behind the
default-on `complex-scripts` feature of `otf-fonts-layout` and `otf-fonts`.
Without it those scripts break only at spaces and punctuation.

## D17: Layout rules
`otf-fonts-layout` lays out plain styled text, one size and font stack per
call:
- **Paragraphs** come from `BidiParagraphs` (CR LF is one break). Bidi levels
  are resolved per paragraph; rule L1 and L2 reordering run per line
  (`shape_line`), so trailing spaces and run order are right for each line.
- **Breaking** is greedy over UAX #14 opportunities. Widths come from one
  shaping of the paragraph, summed per cluster; each chosen line is then
  shaped again on its own, so contextual forms at line edges are correct.
- **Whitespace** at the end of a line hangs: it is not drawn or measured.
  A word wider than the line breaks between grapheme clusters
  (`break_words`, CSS `overflow-wrap: break-word`), with spaces left over
  hanging on that line rather than making a line of their own.
- **Alignment**: `Start`/`End` follow the paragraph's direction. `Justify`
  widens word separators (CSS Text 3 §7.1) on all but a paragraph's last
  line; lines without spaces (CJK, Thai) are aligned to the start.
- **Line height**: `Normal` is the largest ascent + descent + gap of the
  fonts on the line (the first font for an empty line); relative and fixed
  heights share the difference above and below (CSS half-leading).
- **Tabs** stop every `tab_size` spaces of the first font. Shapers give a tab
  `.notdef`, as HarfBuzz does; layout draws the font's space glyph instead.
- **Ellipsis**: with `max_lines`, or with `no_wrap` and a width, the last
  kept line is cut at a grapheme boundary so it and the ellipsis fit, and the
  ellipsis is placed at the line's end in the paragraph's direction (left in
  RTL).
- **Coordinates**: origin top left, y down; a glyph's `y` is its line's
  baseline minus its vertical shaping offset.

## D18: F3 acceptance (Unicode 18 numbers in D19)
- Unicode 17 `LineBreakTest.txt` (fetched with a pinned SHA-256): every
  difference is one of D16's named categories, at most 321.
- Unicode 17 `BidiCharacterTest.txt`: levels and visual order (rule L2,
  `bidi::visual_order`) match on all 91,707 lines.
- Golden tests (`tests/golden/*.txt`, regenerated with `UPDATE_GOLDEN=1` and
  reviewed) cover wrapping with start, end, centre and justify alignment;
  RTL paragraphs (start and justify), a forced RTL box, an Arabic paragraph
  with digits and English; ellipsis by `max_lines` (LTR and RTL) and
  `no_wrap`; long words with and without `break_words`; hard breaks and
  empty lines; relative and fixed line height; tab stops; Tamil. Each was
  also drawn with the `svg` example and checked by eye.
- Property tests: lines tile the text, fit the width (or hold one grapheme),
  stack without gaps, and justified lines fill the width; Thai breaks at
  dictionary word boundaries.
- The `layout` fuzz target: hostile text and options, lines always tile.

## D19: ICU4X 2.4 and Unicode 18; UAX #14 without exceptions
Supersedes D12's ICU version and D16. D12 and D16 assumed ES-Runtime was
held at ICU 2.2. It is not: `turso_core` asks for `icu_collator ^2.2.0`, and
only ES-Runtime's lock file was at 2.2.1. A dry-run `cargo update` there
moves the whole ICU family to 2.4.0 cleanly, and a scratch project
depending on both `otf-fonts` and `turso_core` 0.8.3 resolves to one ICU
2.4 family. So:
- `icu_properties` is `~2.4` (Unicode 18.0 data). ICU crates require `~`
  of their siblings, so every ICU crate in a build must share one minor; ES-
  Runtime moves its lock to 2.4 when it adds `otf-fonts` (and should run its
  tests on that), and the two then share one copy of ICU's data.
- `icu_segmenter` is `=2.4.0` with its `unstable` feature: the `neo` line
  segmenter implements UAX #14 for Unicode 18, while ICU's default
  constructors still follow 15.1. Unstable API can change in any release, so
  the pin is exact; ES-Runtime does not use `icu_segmenter`, so it cannot
  clash. Dictionary data for Thai, Lao, Khmer and Myanmar is loaded onto the
  same segmenter (`complex-scripts`, as in D16).
- Conformance (Unicode 18 files, pinned SHA-256): `LineBreakTest.txt` matches
  on every one of its lines with plain UAX #14. With the dictionary, only
  two artificial complex-script (SA) lines differ (a Thai mark at the start
  of text, a doubled Myanmar vowel sign): UAX #14 leaves SA to dictionaries.
  `BidiCharacterTest.txt` matches on all 91,707 lines, levels and order.
  The golden layouts, HarfBuzz parity and fontTools checks are unchanged.

## D20: Subsetting with `skera` 0.10, behind a panic guard
Closes Q-03. `otf-fonts-subset` wraps `skera =0.10.0`, Fontations' port of
hb-subset, on the same `read-fonts` 0.47 and `skrifa` 0.50 pins. It brings
`write-fonts` 0.56, `hashbrown`, `foldhash`, `thiserror` and `log` (MIT /
Apache-2.0 / Zlib, all on the allowlist); it has no `unsafe` and builds on
Rust 1.88. None of its types reach our API (P3).
- **Defaults are for embedding.** A document has already shaped its text,
  so `GSUB`, `GPOS`, `GDEF`, `BASE`, `MATH` and `JSTF` are dropped and there
  is no layout or bidi-mirroring closure: exactly the glyphs asked for, plus
  `.notdef` and what they need (composite components, `seac` accents).
  Everything else is hb-subset's default (tables, names 0–6 in English,
  hinting kept). `SubsetOptions::layout` restores web-font behaviour.
- **Text for `ToUnicode` comes from shaping**, not from reversing `cmap`:
  `GlyphSet` records the text each glyph stands for, and
  `Layout::glyph_texts` gives each cluster's text to its first glyph and
  `""` to the rest. A glyph added without text falls back to `cmap`.
- **`fsType` is honoured** (R4): restricted, no-subsetting and bitmap-only
  fonts are `Error::NotEmbeddable`; `ignore_embedding_permissions` is the
  explicit, documented override. A font with no `OS/2` states no restriction.
- **Panic guard.** Fuzzing found five panics in skera 0.10 on damaged fonts
  within minutes: an `expect` on a missing `maxp` (`lib.rs:1251`), an
  `unwrap` on the glyph map when `cmap` points outside the font
  (`lib.rs:650`), and integer overflows in `cmap` format 4 and 12 handling
  (`cmap.rs:1346`, `cmap.rs:1380`) and in simple-glyph end points
  (`glyf_loca.rs:260`). The overflows panic only with overflow checks, which
  ES-Runtime enables in release. So `subset` runs skera under
  `catch_unwind` and returns `Error::Subset`; that needs `panic = "unwind"`
  (Rust's default, and what ES-Runtime, PDF and Pixels use). A missing
  `maxp` is caught before skera runs. The five reproducers are seeds in
  `fuzz/seeds/subset/skera-*`, replayed by a test. The `subset` fuzz target
  lets panics from skera's source unwind to the guard and aborts on every
  other panic, so it still finds stack overflows, hangs, memory blow-ups and
  bugs in our code. Each skera bug is listed in `docs/UPSTREAM.md` and should
  be reported upstream; keep the guard even after fixes.
- **Variable fonts stay variable** (superseded by D27: we instance them
  ourselves). skera 0.10 has no instancer (hb-subset's
  `pin_axis_location`), so a subset of a variable font keeps its variations
  and its widths are at the default location. PDF viewers draw the default
  instance, so a PDF using a non-default instance needs an instancer first:
  later work, when a consumer asks.

## D21: F4 acceptance
`tsr subset` (`scripts/check-subset.py`) subsets every font in the corpus,
each with two glyph selections (sample text across scripts; every n-th glyph
and `.notdef`) and five option sets (default, no hinting, retained IDs,
layout tables, desubroutinized CFF). Every subset must pass the OpenType
Sanitizer (OTS 9.2; every original passes), read in fontTools 4.69 with
every table decompiled, draw every kept glyph with the original's outline at
the default location and each axis's extremes, keep each advance (and report
it in `widths`), map every kept character to its glyph's new ID, give each
requested glyph its `cmap` character as `to_unicode` text, and keep the same
glyphs with the same new IDs as hb-subset (HarfBuzz 15 through uharfbuzz,
same request and flags). Result: 218 subsets of 22 fonts and collection members (Noto Sans static
and variable across seven scripts, Source Sans 3 and Source Serif 4 in CFF,
TrueType and CFF2, CID-keyed Noto Sans JP, Cantarell CFF2, and two
collections), no failures. A damaged subset is rejected by OTS, so the check
bites. PDF creation itself is gated in the PDF repo.

## D22: Font matching in core; system discovery and bundled fallback
- **Matching lives in `otf-fonts-core`** (`Collection`, `Query`,
  `Descriptors`), so it works on fonts a caller loads and needs no I/O.
  It follows CSS Fonts 4 §5.2 step 4: width, then style, then weight, each
  narrowing the family's faces, with ranges for variable fonts (`wght`,
  `wdth`, `slnt`, `ital`). A match returns the variation settings that give
  the requested values. Ties go to the face added first, so matching is
  deterministic (P5). Family names match case-insensitively against every
  ID 16 and ID 1 name in every language (`FontInfo::family_names`).
  `add_as` gives a face caller-chosen family and descriptors, as
  `@font-face` (and later Canvas `FontFace`) does. No synthesis: no fake
  bold or oblique.
- **Reading of the spec.** The "…, then below, until 0" style steps
  exclude 0: 0° is upright and has its own later step. Including it would
  let an upright face beat an italic one for `oblique`, against the
  spec's own italic → oblique → normal order. For a negative oblique angle
  the oblique values are mirrored and italic values are not, since italic
  values are not angles.
- **Faces load lazily.** `Collection::add_deferred` takes a face described
  by a small "probe" font and a `FontSource` that loads the file on the
  first match. A source that fails is remembered and the face is passed
  over. Coverage is kept as code-point ranges for `match_char` and
  `stack`, which builds a font stack for `shape_text` and `layout`.
- **`otf-fonts-system` scans directories itself**: no fontconfig, no
  platform APIs, std only. It reads the table directory and then only
  `name`, `OS/2`, `head`, `hhea`, `maxp`, `post`, `cmap` and `fvar`,
  rebuilt into a small font (the other tables keep an empty entry, so the
  outline format still shows). The walk follows symlinks, skips loops and
  repeats, goes in name order, and is bounded (files, depth, file size). It
  never fails; unreadable files are reported. Generic families are set per
  platform.
- **Bundled fallback (Q-02)** is a separate crate, `otf-fonts-bundled`
  (`Apache-2.0 AND OFL-1.1`): unmodified Noto Sans, Noto Sans Tamil and
  Noto Sans Arabic Regular, about 1.2 MB. Static Regular, not the variable
  Noto Sans: bold would need an instancer to embed in a PDF (D20). As a
  separate crate it is not compiled in by builds that turn it off, and its
  licence is stated exactly. `otf-fonts-system` turns it on by default and
  adds the fonts last, ending every generic family's list. `deny.toml`
  allows OFL-1.1 for that crate only; ES-Runtime's `deny.toml` needs the
  same exception when it adopts Fonts. In the facade, `system` and
  `bundled-fallback` are off by default: discovery reads the file system,
  and 2D-Engine and others should not carry 1.2 MB of fonts unasked.
  (D35 replaced Tamil and Arabic with symbol subsets.)

## D23: F5 acceptance
- Matching: `crates/otf-fonts-core/tests/golden/matching.txt`, 66
  expectations derived from CSS Fonts 4 §5.2 (weight's 400–500 rule, width
  either side of 100%, every style order including negative angles, slnt
  and ital axes, ranges, ties), all met; plus matching on real fonts
  (variable weights to `wght`, generics, `match_char` fallback, stacks,
  lazy loading and failed sources).
- Discovery: on Linux (this machine), 425 files and 426 faces in 24 ms;
  every face's description from the probe equals the full font's
  (`examples/fonts --verify`). CI runs `tsr test:system` on
  `ubuntu-latest`, `macos-latest` and `windows-latest` with
  `OTF_FONTS_EXPECT=system` (faces found; `sans-serif`, `serif` and
  `monospace` match), and in a `rust:slim` container with
  `OTF_FONTS_EXPECT=none` (no faces; generics match the bundled Noto Sans).
  Both CI jobs are new and have not run yet, because nothing is pushed.
  Locally, the empty case was run with every font directory pointing
  nowhere, and the macOS and Windows code paths type-check.
- `probe` fuzz target: 1.6 million runs, no crashes.

## D24: WOFF and WOFF2 in `otf-fonts-woff`, on `otf-compress`
- **Crate:** `otf-fonts-woff` takes bytes and returns bytes. It depends on
  no other Fonts crate (proposal §5: "woff (bytes only)"). The facade
  re-exports it as `decode_woff` behind a `woff` feature that is on by
  default, because it is pure computation and small.
- **Compression (Q-04, closed):** `otf-compress` 0.2, the ecosystem's
  compression crate from the Compress repo. We use its `deflate` feature
  (zlib) and its `brotli` feature, which wraps Dropbox's pure-Rust
  `brotli-decompressor` with `unsafe` off, an output limit and RFC 7932's
  16 MiB window. The Brotli decoder now lives there, not in
  `otf-pixels-compress` as Q-04 first suggested, so Pixels (JPEG XL) and
  ES-Runtime can share it.
  - **Version:** caret `0.2.0`, not an exact pin like the Fontations crates.
    It is our own crate, and one copy per build is the goal.
  - **Licence:** its allocator dependency `alloc-no-stdlib` is BSD-3-Clause,
    allowed in `deny.toml` for that crate only. ES-Runtime allows
    BSD-3-Clause outright.
  - **Since Fonts 0.10:** `otf-compress` 0.4, whose Brotli decoder is its own
    code, written from RFC 7932. `brotli-decompressor` and `alloc-no-stdlib`
    are gone, and with them that exception. The API is the same, and so is
    every font `tsr woff` decodes.
- **Target is fontTools' output:** `fonttools ttLib.woff2 decompress`, byte
  for byte, as F6's acceptance says. That fixes every choice a decoder
  otherwise makes freely:
  - **Table layout:** data in OpenType 1.4's order (`DSIG` last), each table
    padded to 4 bytes, the directory sorted by tag, and `searchRange` 16 for
    zero tables.
  - **Rebuilt `glyf`:** each glyph recompiled the way fontTools compiles it.
    Flags are packed greedily, with a repeat count from the third equal
    flag. Component argument and scale formats are chosen from the values,
    and instructions are flagged on the last component. Glyphs get a pad
    byte when that lets the offsets fit a short `loca`; an all-empty `glyf`
    is one zero byte.
  - **Rebuilt `loca`:** in the transform's `indexFormat`.
- **One deliberate difference:** fontTools recompiles a transformed `hmtx`
  and drops trailing equal advances, but leaves `hhea.numberOfHMetrics`
  unchanged. A font with redundant long metrics then decodes to an `hmtx`
  shorter than `hhea` claims, and the OpenType Sanitizer rejects it
  (docs/UPSTREAM.md). We keep the font's own count, so our output is the
  original table. Fonts whose count is already minimal, which covers the
  whole corpus, decode the same either way.
- **Limits:**
  - **fontTools' limits:** at most 300 MiB of decompressed data, and past
    1 MiB no more than 100 times the compressed size. Both are checked
    against the directory's claims before anything is decompressed.
    `Options::max_size` lowers the cap, and it also bounds the rebuilt
    `glyf` and the output.
  - **Damaged input:** every read is checked. Where fontTools would slice
    short data silently, we return `Malformed`.
  - **Not decoded:** WOFF2 collections (`ttcf`), which fontTools does not
    read either, are `Unsupported`, as are reserved transform versions.
- **Tests:**
  - **Fixtures:** `tests/fixtures`, from `scripts/make-woff-fixtures.py`.
    These are subsets of Noto Sans (hinted, with composites given every
    scale and anchor form), Cantarell (CFF2), a variable Noto Sans with
    overlap flags, and a Tamil font with redundant metrics. Each is encoded
    with every transform set, along with the fonts they must decode to. The
    source glyphs are written padded to 4 bytes with their widest flags, so
    the rebuilt `glyf` differs from the source.
  - **Robustness:** every prefix and many single-byte changes of the
    fixtures are tested, plus hand-built hostile headers and the `woff`
    fuzz target.

## D25: F6 acceptance
- **`scripts/check-woff.py` (`tsr woff`):** 183 files decode byte-identical
  to `fonttools ttLib.woff2 decompress` (fontTools 4.69.0), with 0
  failures.
  - 76 are the WOFF and WOFF2 releases of Source Sans 3 and Source Serif 4
    (CFF, TrueType and variable; made by Adobe's tools, pinned in
    `corpus/sources.tsv`).
  - The rest are every corpus font, including collection members, encoded
    by fontTools as WOFF and as WOFF2 with no transforms, glyf/loca,
    glyf/loca/hmtx, and hmtx alone.
  - Two deliberate breaks of the decoder each failed the check: no
    even-length padding, and a narrower short delta range. So the
    comparison is sensitive.
- **The one difference (D24):** shown on a constructed font. fontTools'
  output fails OTS (`hmtx: Failed to read metric 575`); ours passes and
  equals the source `hmtx`.
- **`woff` fuzz target:** 1.4 million runs in 10 minutes, seeded with the
  fixtures, with no crashes.
- **Platforms:** the crate also builds for `wasm32-unknown-unknown`.

## D26: CIDs and the bounding box for PDF embedding
Requested by PDF.
- **`Subset::cid(new)` and `Subset::is_cid_keyed()`.** A PDF shows a
  CID-keyed CFF font (`FontFile3`/`CIDFontType0C`) by CID: CFF fonts ignore
  `CIDToGIDMap`, and a viewer looks each code up in the font's `charset`.
  After subsetting, CIDs and glyph IDs differ, so writing glyph IDs shows the
  wrong glyphs. The CIDs are read from the subset's own `charset` when the
  `Subset` is built, so `cid` is what the embedded font says. Other fonts give
  `None`. We do not rewrite the `charset` to identity (CID = glyph ID): that
  would mean changing skera's CFF writer.
- **`FontInfo::bounds` and `Subset::bounds()`**: `head`'s xMin, yMin, xMax,
  yMax in design units, the PDF `FontBBox`; `None` without `head`. For a
  variable font it is the default instance's, as `head` states it.
- **Checks:** `tsr fonttools` compares `bounds` with fontTools' `head` over
  the corpus; `tsr subset` compares each CID-keyed subset's `cid` with
  fontTools' `cidNNNNN` glyph names. `NotoSansJP-Subset.otf`, cut from Noto
  Sans JP by `scripts/make-test-fonts.py`, gives the unit tests CIDs that are
  not glyph IDs. Whether the glyphs then show correctly in poppler and pdf.js
  is checked in the PDF repo.

## D27: Our own instancer (`SubsetOptions::instance`)
Supersedes D20's "Variable fonts stay variable". PDF needs one instance of a
variable font, and skera 0.10 cannot pin axes (only TODOs: `lib.rs:1114`,
`1480`, `1505`, `fvar.rs:7`). So `otf-fonts-subset` has its own instancer
(`src/instance/`). It runs on skera's output, so it only sees the kept glyphs.
It follows fontTools' `varLib.instancer` with every axis pinned, which is the
reference it is checked against:
- **Location.** Axes not given stay at their defaults; values are clamped
  to the axis. Normalisation and `avar` 1 maps work in floating point, then
  round to F2Dot14, as fontTools does. An unknown axis is
  `Error::UnknownAxis`, and so is any axis on a static font. Pinning no axes
  on a static font returns the subset unchanged; on a variable font it gives
  the default instance.
- **TrueType.** `gvar` deltas, with IUP for points left out, are summed in
  floating point and rounded once per point. Advances and side bearings come
  from the phantom points. `cvar` is applied to `cvt`, `MVAR` to `OS/2`,
  `hhea` and `post`, and `glyf` gets fontTools' overlap flags. Result:
  outlines, advances, side bearings, `head`, `hhea`, `OS/2` and `post` equal
  fontTools'.
- **CFF2 becomes CID-keyed CFF** (`Adobe-Identity-0`, CID = glyph ID, one
  FD per CFF2 Font DICT). PDF cannot embed CFF2, and CFF has no variations
  to keep. Charstrings are blended, desubroutinized, and rounded as
  fontTools does (points of blended glyphs; Private DICT values except
  BlueScale, ExpansionFactor and the stem widths). Advances come from
  `HVAR`. **Deliberate difference:** side bearings and `hhea`'s side-bearing
  extents come from the instance's outlines. fontTools keeps the default
  instance's for CFF2, which are wrong for the instance.
- **Dropped:** `fvar`, `avar`, `gvar`, `cvar`, `HVAR`, `VVAR`, `MVAR`,
  `CFF2`, and `STAT`, `hdmx`, `VDMX`, `LTSH` and `DSIG`, which no longer
  describe the font. fontTools keeps a filtered `STAT`, but a static font
  has no use for one.
- **Refused** with `Error::Instance`, never silently wrong: `avar` 2; `VARC`;
  vertical metrics that vary (`VVAR`, or `vmtx` in a TrueType font, whose
  vertical phantom points we do not apply); and, when `layout` keeps them,
  a `GDEF` variation store or `GSUB`/`GPOS` `FeatureVariations`, a `BASE`
  variation store, or `COLR` v1 variations. Without `layout`, which is the
  default for embedding, the layout tables are already gone.
- **`OS/2`** `usWeightClass` and `usWidthClass` follow `wght` and `wdth`
  only when those axes are given, and `post.italicAngle` follows `slnt`;
  `xAvgCharWidth` is recalculated.
- **Hostile input.** The instancer is our code on hostile bytes, outside
  skera's panic guard. It uses checked reads and no panicking indexing,
  bounds composite depth (64) and stack sizes, and the `subset` fuzz target
  instances half its inputs.

## D28: Rust 1.98.1 (supersedes D3)
The organisation now builds every project with one Rust version, 1.98.1
(PDF D36). `rust-version`, `tsr msrv` and CI follow it. This raises what
users need, so it goes in the next minor release.

## D29: Instancing and CID acceptance
- **`tsr subset`** now also pins every variable font in the corpus at each
  axis's extremes and at one mixed interior position, with and without
  retained IDs. That makes 76 instances of 6 variable fonts: Noto Sans
  upright and italic, Source Sans 3 as TrueType and as CFF2, Cantarell, and
  `NotoSansVF-Subset.ttf`. Each must pass OTS and match
  fontTools 4.69's instancer, run on the same subset with every axis pinned.
  Outlines are compared after merging collinear line points, because
  fontTools' charstring specializer joins consecutive lines. Advances, side
  bearings (TrueType only, see D27), `widths`, and the `head`, `hhea`,
  `OS/2` and `post` fields are compared too. The run also checks CIDs
  against the charset and `bounds` against `head`. Result: 312 subsets, 0
  failures.
- **Unit and integration tests** check:
  - advances and weight/width classes at three positions against fontTools'
    values, including a position through `avar`;
  - `MVAR` metrics, clamping, and pinning at the default;
  - each refusal, and damaged fonts.
- **Fuzzing:** the `subset` target, with instancing, ran 35k inputs in
  3 minutes without a crash.

## D30: CFF subsets are embedded as bare CFF (`Subset::cff`)
Requested by PDF (its D42). D26 said a CID-keyed CFF font is shown by CID,
but `Subset::data` is the whole OpenType file, and its docs called that
"ready to embed" as `FontFile3 /OpenType`. For a CID-keyed font whose CIDs
differ from its glyph IDs, readers disagree on that form. With
`NotoSansJP-Subset.otf` we see what PDF saw:

| `FontFile3` | Codes | poppler 25.03 | Ghostscript 10.05.1 |
|---|---|---|---|
| `/OpenType` (whole file) | CIDs | draws nothing | correct |
| `/OpenType` (whole file) | glyph IDs | correct | draws nothing |
| `/CIDFontType0C` (bare CFF) | CIDs | correct | correct |

- **`Subset::cff()`** returns the subset's `CFF ` table, a slice of `data`
  read when it is called, so it cannot go stale if a caller changes `data`.
  It is `None` for TrueType and for CFF2 left variable. PDF cannot embed
  CFF2; an instanced CFF2 font is CFF (D27). This is what Adobe's own CJK
  PDFs embed, and every reader finds a CID-keyed font's glyphs in it through
  the font's `charset`.
- **The `data` docs** now say to embed `data` for TrueType (`FontFile2`)
  and `cff()` for CFF.
- **Check: `tsr pdf-cff`** (`scripts/check-pdf-cff.py`, its own CI job).
  It builds PDFs in each form for five subsets:
  - Noto Sans JP, plain, with retained IDs, and desubroutinized;
  - Cantarell pinned at `wght` 700;
  - name-keyed Source Sans 3.

  Each is rendered with poppler and Ghostscript and compared cell by cell
  with a page that draws fontTools' outlines of the original font as paths.
  The bare form must match in both renderers. A control with every code
  moved to the next glyph must match nowhere, which shows the comparison can
  tell glyphs apart: right glyphs differ by at most about 0.3 of their ink,
  wrong ones by at least about 0.5, and the threshold is 0.4. The
  OpenType-wrapped forms are reported, not required. They reproduce the
  table above, and agree only when CID = glyph ID (pinned CFF2) or the font
  is name-keyed. Result: 5 subsets, 0 failures.

## D31: Variation coordinates by position (`Variations::from_coordinates`)
Requested by 2D-Engine, whose D-90 gives a glyph run's variations as one
value per axis, in the font's `fvar` order and own units (`wght` 700).
Missing axes take their defaults, and too many values are refused. PDF
assumed the same. `Variations` is keyed by tag instead: order does not
matter, setting a tag again replaces it, missing axes stay at their
defaults, values are clamped to the axis, and tags the font lacks are
ignored by core and shaping. `SubsetOptions::instance` refuses them
(`Error::UnknownAxis`, D27): a pinned instance at a misspelt axis would
silently be the default.
- **`Variations::from_coordinates(&font, &[f32])`** implements D-90's rule
  on top of that. The values go to `FontInfo::axes` in order (`fvar`
  order, hidden axes included). Axes past the last value keep their
  defaults. More values than axes is `Error::TooManyCoordinates { given,
  axes }`, so a static font takes only `[]`. Out-of-range values are
  clamped, like every setting.
- **NaN and infinite values are refused** (`Error::InvalidCoordinate`)
  wherever settings are used: by `from_coordinates`, `Font::instance` and
  `Shaper::new`, the last two covering drawing, metrics, shaping and layout.
  `SubsetOptions::instance` already refused them (`Error::Instance`).
  - **Why:** before, NaN gave the axis minimum and ±infinity its ends,
    which is a silently wrong instance. A NaN almost always means a bug
    upstream (a 0/0 in an animation curve, a bad parse), and a silent
    fallback to the default would hide it too.
  - **Where:** `set` still accepts any value. It is a builder returning
    `Self`, and making it fallible would break every chained call; the
    constructors that use the settings already return `Result`.
  - **What counts:** infinity is refused, not clamped, so the rule is
    simply "finite values only". A value for a tag the font lacks is
    refused too, since it is the caller's bug whatever font it reaches.
- **Docs:** the `Variations` type documents the tag rule and points to
  `from_coordinates` for the positional one.
- **Tests** check, on `NotoSansVF-Subset.ttf` (`wght`, `wdth`), that
  positional and tag settings give the same advances, matching fontTools'
  instancer. They also cover too few values, too many, clamping, NaN and
  infinity (in `from_coordinates`, `Font::instance` and `Shaper::new`), a
  static font, ignored tags and replaced settings.

## D32: Colour glyphs as data (`Instance::paint_color`)
Requested by 2D-Engine, for its T4.4. The proposal (§2) already puts colour
glyph data in core and painting in 2D-Engine. skrifa does the work:
`ColorGlyphCollection` finds a glyph's paint, preferring v1 over v0 as
browsers do, and `ColorGlyph::paint` walks it, with variations, into a
`ColorPainter`. Core passes that walk on in its own types (P3).
- **API.** These live on `Instance`, which already holds the resolved
  location, `avar` included, so outlines and paints agree:
  - `color_format(glyph) -> Result<Option<ColorFormat>>`;
  - `paint_color(glyph, &mut impl ColorPainter) -> Result<Option<ColorFormat>>`;
  - `color_clip_box(glyph) -> Result<Option<Rect>>`.

  Palettes do not depend on the location, so they are on `Font`:
  `palette_count()` and `palette(i) -> Result<Option<Palette>>` (colours as
  straight-alpha sRGB `Rgba`, in the file's order, and the light and dark
  background flags). Choosing a palette is the caller's job.
  `FOREGROUND_COLOR` (0xFFFF) is passed through for the caller to replace.
- **Units.** Every paint coordinate is in font units with y up, whatever
  the instance's size, as skrifa gives them and 2D-Engine asked. A clip or
  fill glyph is an outline from `Instance::outline`, which is in the same
  units at a size of `units_per_em`.
- **Callbacks.** These are skrifa's, minus `paint_cached_color_glyph`:
  - `PaintColrGlyph` is always walked;
  - `fill_glyph` has the same default (clip, fill, pop);
  - `pop_layer` takes no mode;
  - a composite arrives as `push_layer(SrcOver)`, backdrop,
    `push_layer(mode)`, source, then two pops.
- **Normalization.** Brushes are as skrifa normalizes them: stops from 0 to
  1, the geometry adjusted to match, and a linear gradient's third point
  folded into `p0`–`p1`. There is one exception: skrifa gives sweep angles
  clockwise (`360 − angle`, for Skia), with the stops reversed when that
  swaps the ends. Core turns them back into the font's own convention, so a
  `SweepGradient` means what the `COLR` spec says: degrees counter-clockwise
  from +x with y up, the 1.9.1 bias removed, `start ≤ end`. A 0°→90° sweep
  in the font is 0..90 here. Unknown values follow the spec: an unknown
  extend is `Pad`, an unknown composite mode is `Clear`.
- **Errors, never panics.** skrifa reads a damaged `COLR` header, base glyph
  list or clip list, and a damaged `CPAL`, as "no data". Core checks those
  parts itself and returns `Error::Malformed`. A walk's own errors are
  `Malformed` too, with the reason:
  - a damaged paint;
  - a cycle;
  - nesting deeper than 64, or more than 16 384 paints (skrifa's limits);
  - `PaintColrGlyph` of a glyph without a v1 paint.

  A glyph without colour data is `Ok(None)`. A failed walk can stop between
  a push and its pop, so the caller discards it. Damage to the variation
  store is still read as "no deltas", as FreeType does.
- **No allocation.** skrifa resolves up to 32 gradient stops inline. Core
  copies them to a stack array of the same size, which also handles the
  sweep reversal, and allocates only for longer gradients, as skrifa then
  does too. The `alloc-check` crate's test proves zero allocations, under a
  counting global allocator, for every brush, transform, clip, composite,
  reuse, v0 and variable glyph of the test font, with a control showing
  the counter sees one. It is an unpublished workspace member because the
  allocator needs `unsafe`, which the published crates forbid.
- **Test font.** `corpus/fonts/NotoSansVF-Colr.ttf` is
  `NotoSansVF-Subset.ttf` (`wght`, `wdth`) with `COLR` and `CPAL` added by
  `scripts/make-colr-test-font.py`. We built our own rather than take
  Google's `color-fonts` test fonts: it stays OFL like the rest of
  `corpus/fonts`, needs no new source, and every expected value can be read
  off the script. It has:
  - each brush kind, transforms, a glyph clip and clip boxes;
  - nested composites (Multiply, Xor, HslHue) and `PaintColrGlyph` reuse;
  - the foreground colour;
  - a `wght`-variable translate, alpha and clip box;
  - a v0 glyph, a glyph with both formats, and a glyph without colour data;
  - two palettes (light, dark).

  It is valid: OTS and HarfBuzz accept it, so the corpus checks and other
  projects can use it. The error tests need a paint cycle and a graph too
  deep to walk, and those make OTS (the cycle) and HarfBuzz (the depth)
  reject the whole `COLR` table. That made `hb-subset` drop the table and
  disagree with our subsetter's glyph closure. So the cycle (`r`) and the
  too-deep graph (`u`) live in a twin,
  `crates/otf-fonts-core/tests/fixtures/NotoSansVF-ColrDamaged.ttf`, made by
  the same script and kept out of `corpus/fonts`. It is also a `load` fuzz
  seed. With the clean font, our subset keeps the same glyphs as
  `hb-subset`, including `H` for `n`'s `PaintColrGlyph`.
- **Corpus checks.** Two refusals are by design, and `tsr subset` now
  requires them where before it reported failures:
  - the instancer refuses variable `COLR` (D27);
  - the subsetter refuses a font with no outlines, such as the `CBDT`
    emoji font (D33), with `Error::NoOutlines`.

  `tsr fonttools` checks such a font's advances against `hmtx` and that
  every glyph reports no outline; fontTools has no glyph set to draw.

  `tests/color.rs` expects walks written from the script's definitions,
  not recorded from our own output. It also covers:
  - `wght` 900 (and by position, D31);
  - every size, which gives the same font-unit walk;
  - damaged `COLR` and `CPAL` headers and offsets;
  - a sweep that sets bytes of both tables to 0x00, 0x7F and 0xFF, at
    every third offset.
- **Fuzzing.** The `load` target now reads palettes and, for every glyph
  and location, the format, the clip box and the walk. It asserts that a
  successful walk's pushes and pops balance.
  It ran 17k inputs in 3 minutes, seeded with `corpus/fonts`, without a
  crash.

## D33: Bitmap glyphs (`Font::bitmap`)
Colour emoji fonts store their glyphs as embedded images, not outlines or
`COLR`:
- Apple Color Emoji (macOS, iOS) uses `sbix`;
- Noto Color Emoji as Debian (`fonts-noto-color-emoji` 2.051), most Linux
  distributions and Android ship it uses `CBDT`/`CBLC`;
- only Windows' Segoe UI Emoji is `COLR`.

Without these tables, emoji shape and lay out correctly but draw nothing on
macOS and on a typical Linux machine, this one included. skrifa reads both
(`BitmapStrikes`), so core wraps them as it wraps `COLR` (D32).
- **API.**
  - `Font::bitmap(glyph, ppem) -> Result<Option<Bitmap>>` returns the
    glyph's image from the strike that best fits `ppem`: exact, else the
    nearest larger, else the largest smaller (skrifa's rule, so the image
    is scaled down rather than up).
  - `Font::bitmap_sizes()` lists the strikes.
  - It lives on `Font`, not `Instance`: bitmaps do not vary, and the
    caller's pixel size, not an instance's, picks the strike.
  - `sbix` wins when a font has both tables, as skrifa and CoreText do. A
    glyph with `COLR` data should be painted from that instead, since it is
    vector; the docs say so.
- **Image data.** The image is borrowed from the font, not decoded:
  `BitmapData::Png`, or `Bgra` (premultiplied, top row first) for `CBDT`'s
  raw 32-bit formats. Decoding belongs to the renderer: 2D-Engine, or
  Pixels' PNG codec.
- **Not exposed.** These are `None`, documented:
  - `sbix` JPEG and TIFF images, which skrifa does not read either, and
    which would need decoders nobody in the organisation has;
  - `dupe` and `mask` entries;
  - grayscale and monochrome bitmaps (`EBDT`, and `CBDT` below 32 bits),
    which are legacy bitmap text fonts, not emoji.
- **Placement, resolved.** skrifa gives raw numbers: bearings partly in
  font units and partly in pixels, and an origin at the top-left (`CBDT`)
  or bottom-left (`sbix`). Core turns them into one `Bitmap::rect` in font
  units, y up, relative to the glyph origin, the space of outlines and
  `COLR` paints. The caller stretches the image over it.
  - **`CBDT`:** the image's top-left corner is at (`BearingX`, `BearingY`)
    pixels, scaled by `units_per_em / ppem`.
  - **`sbix`:** the bottom-left corner is at the glyph's left side bearing
    and `glyf` yMin, plus the image's origin offset in pixels. That is
    skrifa's rule, taken from Skia and checked by them against CoreText.

  Every factor is bounded (`units_per_em` is a u16, a strike is at least 1
  ppem), so the rectangle is always finite and ordered.
- **Errors.** skrifa reads a damaged table as "no bitmaps", so core checks
  the table headers itself. These are `Error::Malformed`:
  - a damaged `sbix`, `CBLC` or `CBDT` header;
  - `CBLC` without `CBDT`, or `CBDT` without `CBLC`;
  - a PNG whose signature or `IHDR` size does not match the index;
  - BGRA data of the wrong length.

  A `ppem` that is not a positive number is `Error::InvalidSize`. Damage
  inside a strike's index still reads as no bitmap for that glyph, as in
  skrifa.
- **No allocation**, checked by `alloc-check` for every glyph of both test
  fonts.
- **Test fonts**, made by `scripts/make-bitmap-test-fonts.py`:
  - `NotoColorEmoji-Subset.ttf` (17 KB, OFL) is cut from Debian's Noto
    Color Emoji and holds 😀, 👍 and the 🇮🇳 flag ligature. It is a real
    `CBDT` font as users have it.
  - `NotoSansVF-Sbix.ttf` adds a synthetic `sbix` to `NotoSansVF-Subset.ttf`:
    32 and 64 ppem strikes, origin offsets, a JPEG and a `dupe`. Apple's
    font cannot be committed.

  Expected sizes and rectangles are computed from fontTools' reading of the
  `CBLC` metrics, `hmtx` and `glyf`. The tests also cover:
  - strike choice;
  - the unread entries;
  - damaged headers, a broken PNG signature and `IHDR`;
  - a byte sweep over `sbix`, `CBLC` and the start of `CBDT`.

  `otf-fonts-shape` checks that the flag shapes to one `GSUB` glyph and
  that every shaped emoji has a bitmap. The `emoji` example drew 😀 from the
  full system font on this machine.
- **Fuzzing.** The `load` target looks up every glyph's bitmap at three
  sizes and asserts the rectangle is ordered. It ran 14k inputs in 3
  minutes, seeded with `corpus/fonts` (now with both bitmap fonts), without
  a crash.

## D34: Platform emoji fonts in CI
D33's `sbix` test font is synthetic, because Apple Color Emoji cannot be
committed. Its placement rule is skrifa's, which Skia checked against
CoreText, but our code had never met Apple's font. GitHub's macOS runners
have that font, so CI reads it there, at test time, and never copies it.
Windows runners have Segoe UI Emoji (`COLR`), so CI checks that too.
- **Smoke test.** `otf-fonts-shape/tests/system_emoji.rs`, run by `tsr
  test:system` in the existing per-platform job.
  - **Fonts:**
    - macOS: Apple Color Emoji (`sbix`), required;
    - Windows: Segoe UI Emoji (`COLR`), required;
    - Linux: Noto Color Emoji (`CBDT`), checked where installed, since
      runner images do not promise it.

    Elsewhere, and outside CI (`OTF_FONTS_EXPECT` unset), a missing font
    skips the test.
  - **Each of 28 emoji** from across the emoji blocks:
    - with a bitmap: a placed image of about an em around the advance;
    - with `COLR`: a walk that fills something and balances its pushes and
      pops.
  - **Sequences** (a flag, a ZWJ family, a skin tone and a keycap) must
    shape to one cluster in which something draws and every glyph that does
    not draw has no advance, so no leftover joiner shows as a gap or a box.
    - Bitmap fonts must also precompose each sequence into one glyph:
      Apple with `morx` (AAT), Noto with `GSUB`.
    - Segoe UI Emoji does not: the first Windows run showed its ZWJ family
      as three `COLR` glyphs (man, woman, girl) in one cluster, overlapped
      by `GPOS` offsets. That is the font's design, so the first version of
      the test, which required one glyph, was too strict.
    - Segoe UI Emoji has no flags, so Windows skips that one.
  - **Locally** it passed against this machine's Noto Color Emoji
    (Debian 2.051, `CBDT`).
- **Placement against Core Text.** `tsr apple-emoji`
  (`scripts/check-apple-emoji.py`) is its own macOS job. For each emoji:
  - Core Text draws it at 96 ppem (one of Apple's strikes) into a
    transparent bitmap at a known origin, through pyobjc;
  - the check finds the box of the visible pixels (alpha over 64);
  - it finds the same box in our PNG, mapped through `Bitmap::rect` at the
    same size and origin;
  - the boxes must agree within 2 px.

  A control moves our rectangle a tenth of an em: it must match nowhere,
  so the comparison can tell placements apart. The face is chosen by
  PostScript name, as Core Text's order of a collection's faces need not
  be the file's.
- **Verification.** The script's coordinate conventions and control were
  checked locally: a stand-in for Core Text (Pillow drawing our PNG into
  its rectangle on a canvas laid out like a CG bitmap context) matched
  within a pixel, and the control failed everywhere. The Core Text calls
  themselves only run on macOS, so CI is their first run.
- **Result.** The first macOS run passed both checks. Apple Color Emoji's
  placement matched Core Text within the tolerance, the shifted control
  matched nowhere, and HarfRust's `morx` (AAT) shaping joined every
  sequence (flag, ZWJ family, skin tone, keycap) into one glyph. Windows
  passed once the sequence check allowed Segoe UI Emoji's composed
  families.

## D35: The bundled fallback is Noto Sans and symbols
D22 bundled Noto Sans, Noto Sans Tamil and Noto Sans Arabic. The bundle is
for servers with no fonts, and the organisation's projects do not need
regional scripts there, so it is now Noto Sans and symbols only. No cargo
features choose scripts: grouping by region was considered (Indic, Middle
East, Southeast Asia, one feature per CJK region) and dropped, since
adding a feature later breaks nobody but removing one would. A browser,
when it comes, uses system fonts and web fonts as browsers do, not bundled
script fonts.
- **Noto Sans covers more than Latin.** Version 2.015 has Latin, Greek,
  Cyrillic and the whole Devanagari block with its shaping rules
  (`deva`, `dev2`), so Hindi, Marathi and Nepali render from the bundle.
  `tsr harfbuzz` checks Devanagari with the bundled file, and its
  currency (₹ € ₩ ₽ …), punctuation and measurement signs are listed in
  `symbols.txt` so the bundle's tests hold them.
- **Symbols are subsets.** Noto Sans has no arrows, check marks, shapes
  or keyboard signs; Noto's symbol fonts are 1.2 MB (Symbols 2), 1.0 MB
  (Math) and 0.26 MB (Symbols). `crates/otf-fonts-bundled/symbols.txt`
  lists 235 hand-picked symbols, grouped by use, each taken from the
  first of Symbols 2, Math and Symbols that has it; the three subsets
  are 60 KB together. They keep their families' names: the OFL allows
  modified versions under the same name when, as here, no Reserved Font
  Name is declared, and the subsets' glyphs are Noto's, unmodified. A
  machine with the full font installed matches that first, since the
  bundle is added last.
- **Made by our own subsetter.** `scripts/make-bundled-symbols.py`
  downloads the three sources at the commit Noto Sans comes from, checks
  their SHA-256, and runs the `subset` example (hinting kept, layout
  tables dropped: symbols need no shaping features). It refuses a symbol
  Noto Sans has, one no source has, and a line naming the wrong source;
  `--fill` completes a line given as a bare `U+XXXX`. Rebuilding gives
  the same bytes. The subsets pass OTS, and every listed glyph draws.
- **Left out:** box drawing (the sources have 18 of 160, and it lines up
  only in a monospaced font: Noto Sans Mono has the full set), emoji
  (D33), and every other script.
- **Tests:** every listed symbol draws from the font `symbols.txt` names;
  each subset holds exactly its listed symbols and nothing Noto Sans has;
  mixed text with symbols and Devanagari shapes through `Collection::stack`
  and `shape_text` with nothing missing; Tamil, Arabic, Hebrew, Thai and
  CJK are uncovered. `tsr harfbuzz` shapes the same mixed text across the
  four bundled files.
- **Consumers.** Breaking for whoever relied on Tamil or Arabic in the
  bundle (`FONTS` also grows from three to four). PDF's tests, examples
  and fuzz target do, and pin 0.3.0; when PDF upgrades, it adds the two
  OFL fonts to its own `corpus/fonts`, as it does for Devanagari and
  Japanese, and loads them there. Its shipped code does not use the
  bundle.

## D36: Paragraphs with mixed styles and inline objects (`layout_spans`)
Typeset turns Tailwind into PDF, SVG and images, so one paragraph holds
bold words, larger headings inline, links in another colour, and inline
images. `layout` took one style per call. `layout_spans` takes the text,
a base style and a list of spans, and `layout` becomes a one-span call to
it, so there is one layout implementation. Typeset must match what
browsers render, since templates are written against browsers and
Tailwind's classes depend on CSS's line box rules; where this entry
follows CSS, that is why.
- **Input.** `layout_spans(text, base, spans, options)`. `base` is the
  paragraph's own `Style` (CSS's root inline box): it sets the strut and
  the ellipsis. Each `Span` covers a byte range and carries a `tag: u32`
  and either a `Style` or an `Atom`:
  - `Style`: the font stack (`&[Shaper]`), size, letter spacing, OpenType
    features and an optional line height (`None`: a span takes the base
    style's; the base takes `LayoutOptions::line_height`). Variations
    (weight, width) are the stack's: a
    `Shaper` is a font at one location in its variation space (D13), so a
    bold span names a stack of shapers built at `wght` 700. Building
    shapers inside layout would need fonts rather than shapers and a cache
    keyed on variations, for no gain: the caller builds each stack once
    (Typeset caches one per family, weight and style).
  - `Atom`: an inline object (image, inline-block) written as U+FFFC in
    the text, with a width, an ascent and a descent. It is never shaped;
    it breaks as UAX #14 breaks U+FFFC (class CB: a break opportunity on
    each side) and is one grapheme, so `overflow_wrap` (then
    `break_words`, D38) never splits it, and
    an ellipsis cut removes it whole.
  - `tag` is the caller's: colour, decoration, a link. Fonts copies it to
    the output's span index and never reads it.
  - Paragraph-wide settings stay in `LayoutOptions`: width, alignment,
    the default line height, limits, ellipsis text, base direction,
    language and the length limit. `LayoutOptions::shape`'s size and
    features are what `layout` turns into its one style, used as both the
    base and the span; `layout_spans` ignores them.
- **Spans tile the text.** They must be in order, non-empty, on character
  boundaries, inside the text, without overlaps or gaps, covering all of
  it; an atom's range is exactly one U+FFFC. Anything else is
  `Error::InvalidSpan { index, problem }` (`index` is `spans.len()` when
  the spans stop before the text does). A style with no fonts, a size that
  is not finite and positive, a non-finite letter spacing, a negative or
  non-finite line height, or an atom whose measures are not finite is also an `InvalidSpan`; the same faults in the
  base style are `Error::InvalidBase(problem)`, checked even for empty
  text. Requiring a tiling, rather than filling gaps with a
  default style, keeps one rule for every byte; Typeset's spans tile
  anyway. Empty text takes no spans. Errors, never panics.
- **Whole-paragraph analysis.** Bidi levels and line break opportunities
  come from the whole text, as before, whatever the spans.
- **Shaping groups.** Consecutive text spans whose style is equal except
  for `tag` form one group, and each group is shaped as one piece, so
  kerning and ligatures survive a colour change; glyphs are then split
  back into one run per span by their cluster. A ligature across a
  tag-only boundary takes the span of its first character (the `ﬁ` of
  "f|i" with a red `i` is the colour of the `f`), as no glyph can be two
  colours. Styles that differ in fonts, size, spacing or features start a
  new group, so no ligature or kerning crosses a weight change. Line
  height does not affect shaping, so it does not split a group.
- **Stacks compare by identity, as a documented contract** (`Style`'s
  and `layout_spans`' API docs): two stacks are the same only if they are
  the same slice, address and length. Shapers have no equality, and
  comparing fonts would cost a scan per span. Stacks built separately
  never join, even from the same fonts at the same variations. Typeset
  reuses one stack per distinct style, so matching styles share it.
- **Shaping a line** (`otf_fonts_shape::shape_segments`): the line's bidi
  levels (L1 for where it ends) and its script resolution are computed
  once over the whole line, then each segment is itemized and shaped with
  its own stack and options, with the text on either side as context.
  Runs never cross a segment. `shape_line` is the one-segment case, so
  shaping also keeps one implementation. Atoms are gaps between segments.
- **Letter spacing** is added after each cluster, in measuring and
  placing alike, and, as CSS Text 3 asks, turns off the optional
  ligatures (`liga`, `clig`, `dlig`, `hlig`) unless the style sets them.
- **Line height** follows CSS's line box. Each piece of a line is a box
  around the shared baseline:
  - the **strut**: the base style's first font at the base size and line
    height, on every line, even one of only smaller text. Tailwind relies
    on it: `<p class="text-base leading-7">` with a `text-xs` span inside
    still gets 28 px lines, and lines of one paragraph keep even spacing;
  - each style's text on the line: its fonts' largest ascent and descent
    (since D38, its first font's, adding fallback fonts only under
    `Normal`) at its size, with its own line height (`Normal` adds its gap,
    `Relative` is a multiple of its size, `Fixed` is the height), the
    difference shared evenly above and below (half-leading). Tailwind's
    `text-*` classes set size and line height together, so a larger span
    makes its line taller;
  - each atom: its ascent and descent, no leading.

  The line runs from the highest top to the lowest bottom, with the
  baseline below the highest top. An empty line adds the style of the
  span it starts in. A fixed line height is therefore a minimum, not an
  exact height, when boxes sit differently around the baseline: mixed
  sizes (and, until D38, fallback fonts whose ascent and descent differ
  from the strut's font). That holds for `layout` too (its base is its
  one style): a line of only fallback-font text is now at least as tall
  as the stack's first font, where before it took only the fallback
  font's metrics. Browsers do the same. The old goldens put each
  script's font first and are unchanged; `fallback_strut` pins the new
  case.
- **Ellipsis** is set in the base style, as CSS sets it in the block's,
  whatever text it replaces, so there is always a style for it. Its run
  has no span (`span: None`).
- **Tabs** stop every `tab_size` spaces of the first font of the tab's
  own style.
- **Output.** The same `Layout`, `Line`, `PositionedRun`:
  - each run gains `span: Option<usize>` (`None` for the ellipsis), and
    the `underline` and `strikeout` placement of its font at its size, as
    the font gives them (y up, offset from the baseline to the top of the
    line). A run's `font` indexes its span's stack, or for the ellipsis
    the base style's.
  - each line gains `atoms`: `PositionedAtom` with its span, range, bidi
    level, left edge `x`, the `baseline` it sits on, and its size. Atoms
    are placed in visual order among the runs, move with alignment, and
    are not stretched by justification.
  These fields are breaking for code that builds the structs, which is
  allowed before 1.0 and noted in the changelog.
- **Tests:** mixed sizes on one line; an RTL span in LTR text; a ligature
  across a colour-only boundary (forms) and a weight change (does not);
  atoms at line ends; wrapping and ellipsis with spans; the strut (28 px
  lines around 12 px text) and per-span line heights against the CSS
  formula; the ellipsis in the base style; empty, overlapping,
  out-of-range and misplaced spans, and bad base styles, as errors. The
  old golden layouts are unchanged byte for byte; `fallback_strut` and
  `fallback_strut_fixed` are new. The `layout_spans` fuzz target
  builds spans from the input, valid and not, and checks that lines tile
  the text and every atom in a kept line comes out once.

## D37: A font fingerprint (`Font::fingerprint`)
Typeset saves scenes as bytes that refer to fonts by position in a list
it passes back in when the scene is drawn. Nothing caught a scene drawn
against a different list, or a list in a different order: glyph IDs from
one font drawn with another give wrong glyphs and no error. A scene now
stores each font's fingerprint, and checks it on load.
- **API.** `Font::fingerprint() -> u64`. It covers the whole file's
  bytes (`Font::data`), not one font of a collection, so the fonts of a
  `.ttc` share it; callers pair it with `Font::index` for a face.
- **Lazy and shared.** A `Font` now holds an `Arc` of the file: its
  bytes and a `OnceLock<u64>`. The first call computes the value; clones,
  the other fonts of a collection loaded by `Collection::add_data`, and
  the fonts `Collection::font` returns (a clone of the added font, or of
  the deferred face's one load) all see it. `Font::from_bytes` does not
  read the bytes, so loading is as fast as before; it allocates one more
  small `Arc`. No unsafe code. Two `from_bytes` calls on separate copies
  of a file compute it twice and agree.
- **Algorithm: 64-bit FNV-1a**, written in `font.rs` (a dozen lines), no
  new crates. It is published, simple to check by hand and in any
  language, and has test vectors of its own. It reads one byte at a
  time, about 1 GB/s in a release build (10 ms for the 11 MB Noto Color
  Emoji), so a 20 MB CJK font takes about 20 ms, once per file. Faster
  hashes (xxHash, wyhash, SipHash from `std`) were passed over: `std`'s
  `DefaultHasher` may change between Rust releases, and the others mean
  a crate or a longer port, for a value computed once per file.
- **Stability.** The algorithm is fixed within a `0.x` minor version.
  Changing it needs a minor version bump and a changelog entry, because
  scenes saved as bytes store the value. Tests pin values for fixed
  files, so a change fails the build.
- **Not a security measure.** It catches mistakes (the wrong font order,
  the wrong collection, a font file updated on disk). FNV-1a is not
  cryptographic and collisions can be made on purpose; it says nothing
  about a font's integrity or origin. The docs say so.
- **`add_data` is all or nothing.** Building the faces of a collection
  from one shared file, `add_data` now checks every index before adding
  any, where before a bad index left the earlier faces added.
- **Tests:** the published FNV-1a vectors; fixed values for two corpus
  fonts and a table-less font; clones, siblings, `add_data` faces, `add`
  and deferred faces share one computation (unit tests see the shared
  `OnceLock` filled after one call); separate loads of the same bytes
  agree; six corpus files and a one-byte edit all differ; every font of a
  collection has the file's fingerprint, different from its members'.

## D38: Inline boxes as CSS sets them: baseline shift, first-font line height, inline edges, `word-break`
Typeset found four places where `layout_spans` (D36) and a browser
disagree on the same Tailwind template. Each follows CSS here; where CSS
leaves a value to the browser, Chrome's is used, as Typeset compares
against Chrome.
- **Baseline shift** (`vertical-align`). `Style::baseline_shift` takes a
  `BaselineShift`: `Baseline` (the default), `Sub`, `Super`, `Middle` or
  `Length(f32)` (positive raises). Spans do not nest, so CSS's parent box
  is the base style:
  - `Sub` lowers by `base size / 5 + 1`, `Super` raises by
    `base size / 3 + 1`: Chrome's offsets (Blink's inline box state). CSS
    leaves them to the browser; Firefox reads the font's `OS/2`
    sub- and superscript offsets instead.
  - `Middle` puts the middle of the span's box (its first font's ascent
    and descent) at the base baseline plus half the base font's x-height
    (half an em of the base size if the font has none).
  - The shifted box moves with the text, so a line grows to fit it, as
    in CSS. Tailwind's preflight sets `sub`/`sup` to `line-height: 0`
    and moves them with relative positioning, which does not change the
    line; Typeset can draw that offset itself, or pass `Fixed(0.0)` with
    a shift, whose box then rarely reaches past the strut.
  - The base style's shift is ignored (CSS ignores `vertical-align` on the
    root inline box) but must still be finite. The ellipsis and strut
    never shift.
  - Spans with different shifts never shape together: one glyph cannot
    sit at two heights, so `ﬁ` does not form across a superscript `i`.
  - Each `PositionedRun` reports its `baseline` (the line's, moved by the
    shift); glyph `y` and the font's decorations are measured from it.
- **Line height from the first font.** CSS gives an inline box the ascent
  and descent of its first available font, whatever fonts its glyphs come
  from; with `line-height: normal` browsers also count the fallback fonts
  in use. So a span's box now uses its stack's first font, adding the
  fallback fonts its text uses only under `LineHeight::Normal`. With a
  fixed or relative height, fallback glyphs never make a line taller:
  Tailwind's `leading-6` with Hebrew in a Latin-first stack gives exactly
  24 px lines, which Typeset's ignored test checks. D36 had boxes from the
  fonts in use, so `Fixed(10)` lines of Tamil, Arabic or Hebrew text
  under Cantarell came out 10.1 to 12.7 high; the golden
  `fallback_strut_fixed` now has each at exactly 10. `Line::ascent` and
  `descent` still report the fonts actually drawn, shifted, so callers
  can see glyphs that overflow the line box, as in CSS.
- **Inline boxes.** Margin, border and padding belong to an `InlineBox`: a
  byte range of the text with an `InlineEdge` (margin, border and padding
  widths, from the outside in) at its start and end. Boxes are a list of
  their own beside the spans, which carry only style. In 0.7 and 0.8 the
  edges were on `Span`; spans tile the text and cannot nest, so an element
  with a bold word inside had no one place for its edges, and none could
  be inside another. A box covers any range: several spans, part of one,
  atoms. Margins may be negative; border and padding must be finite and
  not negative (`BoxProblem::InvalidEdge`).
  - **Nesting.** Boxes nest to any depth and never partly overlap
    (`BoxProblem::PartialOverlap`, which names both), as elements do. They
    may be listed in any order; layout sorts them by start, longest first,
    and of equal ranges the earlier is the outer, so document order always
    works. An empty box is an error, as an empty span is.
  - **Breaking.** At every level, the start edge counts with the box's
    first character and the end edge with its last visible one (trailing
    white space hangs at a line end, and the edge stays with the text
    before it), in measuring and placing alike. So no line break separates an
    edge from its character: a start edge wraps with the first word, and
    an end edge too wide for the line pushes its last word down.
  - **A box that starts with the space a line breaks at** starts on the
    line that holds the space, with its start edge there, as in Chrome:
    `some words that are[ longerwords]`. The edge takes room on that line,
    so if it does not fit, `are` wraps with it. CSS Text 3 suggests this
    without saying it: the break is after the space (§5.1), so the box is
    open before it, and the space is removed only once the line is broken
    (§4.1.2). In 0.9 the box started on the next line, and before that its
    start edge was lost. `tsr compare` starts such boxes after the space,
    and counts them.
    Where there is no earlier place to wrap, and the word has room but the
    edge has not, the line ends before the box, and the box starts on the
    next line without the space: `word[ word]`. Chrome has the same, and
    before that the edge overflowed. §5.1 has a break at a box's start be
    before its edge. It holds for whatever is in the box; Chrome leaves
    the edge where it overflows if an image follows the space.
  - **Slicing.** A box over several lines gets its start edge only on its
    first line and its end edge only on its last (CSS's default
    `box-decoration-break: slice`); D39 adds `clone`.
  - **Direction.** Boxes have no direction of their own, so an edge is on
    the paragraph's side: in left-to-right text the start edge sits left
    of the box's leftmost piece on the line and the end edge right of its
    rightmost (CSS 2.1 §9.10); right-to-left mirrors it. A Hebrew box in
    English text gets its start edge on its left. Edges do not take part
    in bidi, so they never reorder the text.
  - **Shaping.** Text never shapes across an edge with a margin, border or
    padding (Blink breaks shaping there too). A box end without any does
    not stop shaping, so kerning survives a background, except inside a
    ligature or other cluster: that is shaped apart, so the background
    covers its own glyphs and no others. Chrome keeps the ligature and
    cuts the background through it. Layout finds these places by shaping
    first, so only text that has one is shaped again.
  - **Output.** `Line::boxes` lists the line's `BoxFragment`s, outer
    before inner and otherwise in text order, so painting in that order
    puts each box over the one around it. A fragment has its box's index,
    its extent, and the edge on its `left` and `right`: `None` where the
    box goes on elsewhere, and present even without any width where the
    box ends, since rounded corners go there. `margin_box()`,
    `border_box()`, `padding_box()` and `content_box()` give each extent.
    A box whose text bidi pulls apart has a fragment for each piece, with
    the edges on the outermost, as browsers paint it. A hard break in it
    is at the end of the line in the paragraph's direction (UAX #9 L1), so
    text of the other direction before it is a piece of its own. Runs are split where
    boxes start and end. The vertical extent is Typeset's, as a box has no
    font: its element's first font's ascent and descent around the
    baseline, plus its own vertical padding and border.
- **`word-break`.** `LayoutOptions::word_break` takes `WordBreak::Normal`,
  `BreakAll` or `KeepAll`, passed to ICU4X's line segmenter, which
  implements all three (`LineBreakWordOption`), so `KeepAll` needs no
  tailoring of ours and ships now. `break_words` was CSS's
  `overflow-wrap`, not `word-break`, and is renamed `overflow_wrap`: it
  breaks only a word too wide for a line, while `word_break` changes the
  break opportunities themselves. (Since D40 it is an enum.)
- **Atoms shift too.** `Atom::baseline_shift` takes the same
  `BaselineShift`, by the same rules: `Sub` and `Super` from the base
  size, a length as given, and `Middle` centring the atom's box (its
  ascent and descent) on half the base font's x-height, so an icon lines
  up as CSS `vertical-align: middle` puts an image, and an atom with
  some text's ascent and descent moves exactly as that text does.
  Typeset can drop its own icon alignment. The line grows to fit, and
  `PositionedAtom::baseline` is the shifted baseline. A length that is
  not finite is `SpanProblem::InvalidBaselineShift`.
- **Tests** (`tests/inline.rs`, plus unit tests in `breaks.rs`): sub,
  super and lengths shift by the expected amounts from the base size,
  grow the line by exactly the shift, and put glyphs on the run's
  baseline; `middle` centres the box on half the x-height; a
  zero-line-height superscript leaves the line alone; shifts split
  ligatures; the base's shift and the ellipsis stay on the baseline;
  Hebrew under `Fixed(24)` and `Relative(1.5)` gives exactly 24-unit
  lines through both entry points, while `Normal` still grows with
  Tamil; a span's line box uses its first font; edges sit around their box
  with each layer reported; a start edge wraps with its word and an end
  edge pushes its word down; a wrapped box has its start on the first
  line and end on the last; edges follow the paragraph's direction in
  RTL text and around an RTL box in LTR text; edges stop ligatures and
  sit around atoms; edges move with alignment and negative margins pull
  in; bad shifts and edges are errors; atoms shift by the same amounts,
  grow the line by exactly the shift and stay inside it, `Middle`
  centres an icon on half the x-height and moves an atom with text's
  metrics as that text, shifted atoms wrap whole with their edges, and
  bad atom shifts are errors; `BreakAll` fills lines inside
  words, `KeepAll` keeps Japanese and Korean words whole. Both layout fuzz
  targets try every word-break mode; `layout_spans` also gives spans
  and atoms shifts, and generates nested boxes (D39).

## D39: A language per span, and cloned inline boxes
Two gaps left between `layout_spans` and CSS for Typeset: HTML's `lang`
on an inline element, and `box-decoration-break: clone`.
- **Language per span.** `Style::language` is an optional BCP 47 tag. It
  inherits as the line height does: a span without one takes the base
  style's, and the base style takes `LayoutOptions::shape.language`. It is
  a property of the style, not of `Span`, since it changes glyphs.
  - **Shaping.** Each group is shaped with its language, so the font's
    language systems apply (in Cantarell, Turkish has no `fi` ligature).
    Languages are compared after inheriting, without regard to case, and a
    difference starts a new group even if the font treats both alike: the
    rule does not depend on the font.
  - **Invalid tags** have no effect, as in `ShapeOptions`; they still
    differ from other tags when grouping.
- **Line breaking by language.** ICU4X tailors breaks by language only for
  Chinese and Japanese, and only below `strict`, its default, so passing
  the language alone would do nothing. Text in those languages therefore
  uses `normal`, which lets a line start with small kana, `ー`, `〜` and
  `゠`, as CSS Text 3 describes `line-break: normal` and as ICU's own
  locale data does. Everything else stays `strict`, plain UAX #14, so the
  conformance test and every golden are unchanged. This changes
  paragraphs already marked Japanese or Chinese.
  - The rules run over the whole text, once for each set in use (at most
    twice), so context crosses spans; each place then takes the answer of
    the set that decides it. Between text under different rules the
    paragraph's language decides: CSS leaves this open for `line-break`,
    and decides soft wraps at element boundaries by the nearest common
    ancestor for `white-space`; spans do not nest, so that is the base.
  - `icu_locale_core` (the language type ICU takes) joins the allowlist
    (D2), at `~2.4` with the other ICU crates (D19). It is pure Rust under
    Unicode-3.0, and already in the tree under `icu_segmenter`.
- **No case mapping.** 0.9.0 had `change_case`, a function that mapped a
  range of the text to upper, lower or title case by a language's rules,
  on `icu_casemap`. 0.9.1 removed both: it ran before layout and shared
  nothing with it, and had no users. A caller changes case before layout,
  by each span's language, and gives layout the result. A transform inside
  layout stays out: mapping changes lengths (`ß` to `SS`), so ranges and
  clusters would point into text the caller does not have.
- **Cloned boxes.** `InlineBox::decoration_break` is `Slice` (the default,
  D38) or `Clone`. With `Clone`, every line that shows some of the box has
  both of its edges, whatever spans and boxes are inside it.
  - They take room: every place a line could end is measured with both
    edges of each cloned box on the line, so the end edge never overflows.
    Nested boxes add up, and a cloned box takes room only on its lines.
  - "Shows" counts the space that the box starts with, also if the line
    ends there (D38), and since D40 an empty line inside the box.
  - A line cut by the ellipsis closes its cloned boxes, inner first,
    before the ellipsis, which belongs to the block. A sliced box cut
    there is left open, as its end is not shown.
  - **Output** is the same for both modes: a fragment draws the edges it
    lists (D38).
  - **Cost.** Each line lists every box on it, so the output grows with
    the lines times the depth; measuring a line looks boxes up by binary
    search, whatever the depth.
  - `decoration_break` was first added to `Span`, on the way to 0.9, and
    moved with the edges before release: a cloned element with a bold word
    inside would have repeated only the edges of the span that had them.
- **Tests:** `tests/inline.rs` through layout: languages; nested boxes
  sliced, cloned and mixed; a styled run inside a cloned box over three
  lines; nested boxes in right-to-left text; an ellipsis inside nested
  boxes, in both directions; a box bidi pulls apart; overlaps and other bad
  boxes as errors. Unit tests for the break rules, language tags, and the
  order, nesting, visible ends and widths of boxes. The `layout_spans`
  target gives spans and paragraphs languages, valid and not, and generates nested boxes. It checks that each line
  is as wide as what is on it; that a box is on exactly the lines that show
  it, inside a fragment of every box around it, listed before; and that a
  cloned box has both edges once a line and a sliced one once in all. It
  also gives invalid boxes, which must be errors. Every golden is
  unchanged;
  the `layout` target gives the paragraph a language.

## D40: Paragraphs prepared once and laid out line by line (`Paragraph`)
The OTF Web Browser sets text beside floats. There every line can have
another width, and a line's height decides whether a float narrows it, so a
line may have to be laid out twice. `layout_spans` has one width for all.
- **`Paragraph::new`** takes what `layout_spans` takes and does, once, all
  that does not depend on the width: validation, bidi levels, break
  opportunities, shaping and measuring. It copies the spans, boxes and
  options and borrows the text and what the styles refer to, so it has one
  lifetime. It is immutable, `Send` and `Sync`; font metrics are read when a
  line first needs them, behind a `OnceLock`.
- **`Paragraph::line(at, options)`** gives the line that starts at byte `at`
  and where the next one starts. There is no state to commit or roll back:
  trying a line in another width is calling it again. The place is a plain
  byte offset, as line breaking is greedy and needs nothing else of the
  lines before; callers can keep it, and any character boundary will do.
- **`LineOptions`** has the line's width, its left edge and top, and whether
  it is the `last` there is room for. The paragraph's `width` and
  `max_lines` are not used by `line`. The left edge is there since tab stops
  are the block's, not the line's (CSS Text 3), and to spare callers moving
  every glyph.
- **The ellipsis** is only on a `last` line that text follows, so a caller
  can pass `last` without knowing how much text is left.
- **Indent.** `LayoutOptions::indent` is new, for both ways: the first line
  of the text (byte 0), not of each paragraph after a hard break, as CSS
  `text-indent` without `each-line`. The line has that much less room on its
  paragraph's start side. `Layout::width` counts it.
- **One implementation.** `layout` and `layout_spans` prepare a `Paragraph`
  and loop over the same function; only alignment waits for the last line
  when there is no width, as it needs the widest. Their output is that of
  0.9.1 to the bit, but for the fixes below. No golden moved.
- **`tsr compare`** (`compare/`) checks that: it lays out random texts,
  styles, boxes and options with the published 0.9.1 and with this, and
  compares everything. It accepts only the differences it lists by name, each
  with what must hold for it, and prints how many of each it saw; any other
  fails it, and its own tests check that. They are:
  - a line that ends earlier where 0.9.1's overflowed, also before an
    ellipsis, and a line that 0.9.1 cut though it fits: one with tabs, or with
    letters that no font has, which it measured with another font than it drew;
  - the boxes on a line of only spaces, which 0.9.1 left out, with all else
    on that line the same;
  - a box with a piece at the hard break in it, on a line with the same
    glyphs, edges and width; the lines after it are compared as well;
  - a line before U+2028 that 0.9.1 justified, and that is now as 0.9.1 gives
    it when aligned to the start (D42);
  - a no-break space at the end of a line, which 0.9.1 left out, so that the
    line has more text up to the same end, or ends earlier;
  - rounding: 0.9.1 gives the same line in a width 0.003 more or less. More
    than one in a thousand texts fails.

  Three more are made equal first, and counted: right-to-left lines that
  overflow are moved to the right edge, no box is put over an empty line, and
  one that starts with spaces starts after them (D38).
  After a line that ends elsewhere, it goes on at the next place where both
  have a line start. Heights are then compared from the top of each line, to
  0.02, as there can be another number of lines above; all else still to the
  bit. The lines before that place hold other text, and so does a last line
  that only one of the two cuts. They are counted and not compared: about 1% of
  all, and 16% when it stopped at the first such line.
- **Reusing glyphs** (`ShapedParagraph` in `otf-fonts-shape`). Until now each
  line was shaped whole after breaking. Now a line is still split into runs
  anew, since where it ends decides its levels (rule L1) and the script of
  punctuation at its start, but a run's glyphs are copied from the
  paragraph's.
  - Where the shaper says a break is safe at both of the run's ends
    (`unsafe_to_break` not set), as at nearly every space, nothing is
    shaped. Otherwise the line's whole run is, with the text around it as
    context, just as when shaping the line alone.
  - Shaping only from the end to the first safe place inside the line would
    be less work, but is not exact. HarfBuzz says where a text can be cut,
    not where parts of two texts can be joined. Its `UNSAFE_TO_CONCAT` flag,
    meant for that, also counts rules that were tried and did not apply; in
    Noto Sans, which kerns the space, it is on nearly every letter. A first
    version checked instead that the 16 bytes past the join matched the
    paragraph's glyphs. A rule that reaches further and applies only because
    of where the line ends got past it: `corpus/fonts/LongContext-Test.ttf`
    (`scripts/make-context-test-font.py`) has two, over 24 letters.
  - A run the paragraph does not have, such as a line of only digits out of
    Arabic text, is shaped whole. That is never more than the line.
- **Cost.** A line costs by its own length and, for finding places, the
  logarithm of the paragraph's. In `cargo bench -p otf-fonts-layout`, a line
  takes 4 to 15 microseconds, and a paragraph a thousand times longer adds
  up to a fifth, from caches. Shaping whole runs in place of the 16-byte check
  changed nothing for lines broken between words. For lines broken inside
  words (`break-all`) it costs up to 8% more in Latin and 30% in Arabic, and
  for Arabic lines of some 200 letters 50%. `Boxes::on` finds the boxes of
  any line by the box around each, where `layout_spans` used to sweep down
  the lines.
- **A line fits if it is drawn within its width.** The widths of the text in
  the whole paragraph only pick where a line may end. Cut there, a letter
  can lose its kerning or its joined shape and be wider, so the line is then
  set, and if it is too wide a shorter one is tried: the place before, then
  steps that double, so that even a line full of tabs, whose widths are only
  known when set, takes few tries. The first try nearly always fits, and is
  the line that is returned. CSS Text 3 §5: "the UA must minimize the amount
  of content overflowing a line". 0.9.1 did not check.
- **Text too wide for its line** is aligned to the start and overflows at the
  end, whatever the alignment (CSS Text 3 §6.1), so right-to-left lines get a
  negative `x`. 0.9.1 put them at 0.
- **Line breaks in boxes.** Every box edge stays with one character, which
  puts it on that character's line. That was a visible one, so a box
  starting with a line break started a line late, and one holding nothing
  else was lost. A break now counts if nothing else on its line is in the
  box, since a preserved line feed is content (CSS Text 3 §4.1.3). A box
  without text on a line is placed at the end of it as a run without glyphs,
  at the paragraph's level. This gives the pieces of Chrome's
  `getClientRects`, on empty lines too.
- **Empty boxes** stay with the character before them, or, after a hard break
  or at the start of the text or of the box around them, with what follows.
  A box boundary is no place to break (CSS Text 3 §5.1), and this puts each on
  the line where Chrome has it, at the bidi level of the text that follows. A
  range does not say on which side of another box's edge an empty box is, so
  `inside` does, and it is outside by default. One with edges makes a line
  where there is no text for one, and one without does not (CSS 2.1 §9.4.2);
  that line starts at the end of the text, and its `next` is one past it.
- **Spaces at the end of a line** go by `WhiteSpace`, with the values of CSS
  `white-space` (CSS Text 3 §3, §4.1.3). Collapsing stays with the caller, who
  has the text of the neighbouring elements, so `PreLine` is as `Normal`.
  Until now every line dropped its last spaces, which is right only for the
  values that collapse, and for `pre-wrap` where a line wraps. Before a hard
  break and at the end of the text, spaces under `pre-wrap` hang only if they
  must: the line keeps them and is no wider than its width, with what is over
  outside. They count in the largest width and not in the smallest (§8.2).
  Padding or a border after them, on the same line, keeps them from hanging
  (§8.2), so they are kept there. Spaces that hang are out of the line's width
  and alignment, and justification does not widen them, but they are on the
  line and in the boxes around them, whose backgrounds go on under them, also
  where the line wraps. `break-spaces` breaks after each space, but
  not before a hard break, as in Chrome. An ellipsis still comes right after
  the text, whatever the spaces. A no-break space is not white space (§4) and
  is kept at the end of any line; until now it was removed. Positions are
  Chrome's, but for spaces with padding after them (see below).
- **Spaces before a bidi control** at the end of a line. White space is
  processed "ignoring bidi formatting characters […] as if they were not there"
  (CSS Text 4 §4.3.1). There are two cases, and in Noto Sans at 16 pixels:
  - *Controls that CSS inserts,* for `unicode-bidi` and `dir`: the spaces before
    them go as others do. `<span dir="ltr">I </span>` is `I ` in U+2066 and
    U+2069, and 5.44 wide. Only the caller knows that it put them there, so it
    says so with `Span::inserted_controls`. The space and the control after it
    are also no place to break, unless text follows: else a word too wide for
    its line would leave the control on an empty one. The ellipsis, justification
    and the end edge of a box go by the text before the spaces.
  - *Controls typed in the text* keep the spaces before them: `I ` and U+2069 is
    9.59 wide. The spec makes no such difference, but Chrome 159 does, and we
    follow it here. This is the default, and what 0.10.0 did for all.

  Under `pre-wrap` the spaces before an inserted control hang, and the kept
  spaces of `pre` and `break-spaces` stay, as without the control.
- **Settings by span.** `white_space`, `word_break`, `overflow_wrap` and
  `word_spacing` are on `Style`, as they are inherited in CSS; the first three
  default to the paragraph's. Where text with different ones meets:
  - *White space* follows CSS Text 3 §5.1. A space disappears at a line's end,
    so its own span decides after it. Between two other characters it is the
    nearest element that holds both. Spans are flat and do not show that, so
    `InlineBox::white_space` does: the innermost box around both sides that
    sets it decides, and where such a box starts or ends without one around,
    the paragraph. With no box, spans that agree decide, else the paragraph.
  - *`word-break` and `overflow-wrap`* are undefined there in §5.1. The text
    before decides, as in Chrome.
  - Between Chinese or Japanese and other languages it is as in D39.

  The breaks are found once for each combination in use, over the whole text,
  and each place takes those of its rules, so a paragraph with one setting
  costs and gives what it did. Word spacing follows shaping, on the glyphs of
  each span's word separators, and the base style's counts in tab stops
  (§4.2). An ellipsis on a line that is too wide goes by the paragraph's
  `white_space`.
- **The spec before Chrome.** Chrome 159 differs in four cases where CSS Text 3
  leaves no choice: three in where lines break, and one in where text is. We
  follow the spec, and `tests/css.rs` has each:
  - *Padding that does not fit.* In `bb <b style="padding-right:5px">ab </b>bb`
    with room for `ab` but not for the padding, Chrome keeps `ab` on the line
    and the padding overflows. We move `ab` down. §5 has the line wrap at an
    earlier soft wrap opportunity if there is one, to overflow the least, and
    there is one after `bb`. §5.1 has a line that ends at a box's end break at
    its margin edge, so the padding is on the line. §8.2 lets nothing hang that
    has padding between it and the line's edge, so the space does not excuse it.
    Chrome is not consistent here: with the space after the box, or the box at
    the end of the paragraph, it moves `ab` down as well. The browser met
    this as `<b style="padding-right:27px">I word </b>x` in 60 pixels: three
    lines here, two in Chrome.
  - *An empty box that does not fit.* In `bb ab<i></i>`, where only the padded
    empty box does not fit, Chrome lets the line overflow. We wrap at the space
    (§5).
  - *A break between elements.* In `<b style="white-space:normal">ab-</b>ab`
    in a `nowrap` paragraph, Chrome wraps after the hyphen. We do not: the
    nearest element around both sides is the paragraph (§5.1).
  - *Spaces with padding after them* under `pre-wrap`, as in `<b
    style="padding-right:5px">ab </b>`. Chrome lets them hang where the line
    wraps. We keep them on the line, with their width (§8.2).
- **Negative widths.** An object's margins can make its width negative, so a
  longer line can be less wide. If the first word of a line does not fit and
  cannot break, layout looks on as long as each place to wrap makes the line
  narrower, and takes the first that fits: the whole of that fits, so nothing
  has to wrap (CSS Text 3 §5). Elsewhere the first place that does not fit ends
  the line, as in Chrome, and so the cost per line stays bounded. One thing
  differs from Chrome 159: it has `words<img>` wrap before an object of negative
  width after text, though not after another object.
- **Whole-pixel line metrics** (`LayoutOptions::whole_pixels`) are what Chrome
  has, for the browser and Typeset, which compare with it. CSS 2.1 §10.8.1
  leaves the ascent and descent of a font to the browser, so this is an
  option, and off by default. Measured in Chrome 159:
  - The ascent, the descent and the line gap are rounded, each on its own.
    `line-height: normal` is their sum.
  - Half of what a line height adds goes above the text, rounded down to a
    whole pixel, so -2.5 is -3. The rest goes below. The height of the line is
    not rounded.
  - With `normal`, every font on the line has its own space above and below.
    Without the option the largest ascent, descent and gap are added up.
  - `vertical-align: middle` takes the middle of the box with that space.
  - `WholePixelMetrics` has the rule, and layout uses it. It is public as
    layout does not place everything: the browser needs the same numbers for
    the backgrounds of inline boxes and for `vertical-align`.
  - Chrome on Linux also moves a pixel from the ascent to the descent if
    rounding made the descent smaller. We do not: it moves the text and not the
    lines.
- **Content widths.** `min_content_width` and `max_content_width` lay the text
  out at width 0 and at no width, by the same function as `line`, so they
  cannot differ from the layout. They count the indent and box edges as the
  lines do, and are not kept.
  Something of negative width, or a negative indent, can make a line narrower
  than what comes first on it, so the rule is how far the text reaches:
  - The smallest width is the furthest the text reaches at width 0. Objects of
    50 and -60 fit on one line there, which reaches 50 before it goes back; in
    less than 50 it overflows, and the smallest width is there to avoid that
    (CSS Sizing 3 §5.1). Each object counts on a line of its own, so objects
    of -20 and 10 have 10. Text goes on as at width 0, so with `text-indent:
    -9999px`, which hides text behind an image, the width is 0.
  - The largest is that of the widest line without wrapping, and no less than
    the smallest: 50 for objects of 50 and -20, whose line is 30. It can be
    more than the width of a block laid out without one. With `nowrap` both
    are that of the line.
  - Chrome 159 has the same in all we measured but one: in `words <b
    style="margin-left:-90px">I</b> word` it has 38.4, though `words` reaches
    46.1. We have 46.1, by the rule.
- **`overflow_wrap` is an enum,** `OverflowWrap`, with the values of CSS Text
  3: `Normal`, `Anywhere` and `BreakWord`. It was a `bool` (D38), which had
  no way to say whether its breaks count in the smallest width. `Anywhere`
  and `BreakWord` break lines the same way; only `Anywhere`'s breaks count,
  so with `BreakWord` the smallest width is the one of `Normal`. The old
  `true` is `Anywhere`, and `LayoutOptions::new` still sets that, so that
  lines stay as they were, though CSS starts from `normal`. For that reason
  the enum has no `Default`.
- **Tests:** `tests/lines.rs` in `otf-fonts-layout`: widths that change by
  line, and equal ones against `layout_spans`; trying again narrower;
  right-to-left and mixed text; joined Arabic and a ligature at a break;
  cloned and sliced boxes; an ellipsis on a chosen line; no width at all;
  indents; threads; content widths, for each `OverflowWrap`. `tests/paragraph.rs` in `otf-fonts-shape` compares every
  cut with shaping it whole, in the long-context font too, and a unit test counts the bytes shaped again.
  The `lines` fuzz target gives each line a random width, tries it narrower,
  and compares its glyphs with shaping it whole. It reports how many inputs
  gave three lines in two widths; it is over 90%.
- **Fuzz reach.** Every fuzz target counts the inputs that reach what it
  tests, as its first lines define, and `scripts/fuzz.sh` fails one under 20%
  or without a count. `layout` counts texts that wrap, at 61 to 80%;
  `layout_spans` those that wrap in two valid spans or more with a box on a
  line, at 51 to 61%. `load`, `probe`, `shape_font` and
  `shape_text` were at 80% or more. `woff` was at 0% and `subset` at 14%, as nearly
  every change to a compressed or a whole font file makes it unusable. `woff`
  now also packs a changed font, or changed WOFF2 data, without compression
  (`scripts/make-woff-seeds.py` makes the seeds), and `subset` also takes a
  committed font with few or no changes and picks options and glyphs. They
  reach 78% and 42%.

## D41: Layout in linear time, and a limit on its work
A page with 80,000 `<span style="padding:1px">` on one line kept the browser in
one call for 2.8 s, as the time grew with the square of the boxes. A call cannot
be interrupted from outside, so both the growth and the lack of a limit are
faults.
- **What was quadratic,** all found by timing inputs of growing size:
  - `line_boxes` looked for a text box like the new one among all the line's.
    Everything it does with them is a maximum, so equal ones may be listed twice.
    Only the fonts of one group with `line-height: normal` add up, and groups
    are in text order, so it is enough to look at the last.
  - The visual pieces of a box were made from all the runs in it, so boxes in
    each other went over the same runs again. They are now joined from the
    pieces of the boxes right inside. There are at most about two for each bidi
    level.
  - The spaces at the end of a line were scanned for every place it could end.
    `Trailing` finds them by a search, and boxes that start over spaces are
    looked at once for each place.
  - Every line went through all the boxes around the last one that started
    before it, also those that had ended. Each box has a second link further out,
    as in a skip list, to pass these in a logarithm of the steps.
- **A limit on work, not a cancel check.** `LayoutOptions::max_work` counts
  steps, and a call that needs more is `Error::TooMuchWork`. A callback or a flag
  would let a caller stop at a time of its choice, but:
  - it only helps callers that remember to pass one, and a limit has a default;
  - where it stops depends on the machine and its load, so a page could lay out
    on one and not on another, and no test could pin it;
  - options are plain data (`Clone`, `PartialEq`, `Debug`), and a closure in
    them is not.
- **Why a limit is still needed.** Some output is the square of the input: with
  `n` boxes around `m` lines there are `n * m` pieces to give. No code makes that
  linear.
- **What is counted:** a step for each byte of text prepared or set on a line
  (again for each try), each span and box, each place to break looked at, and
  each piece of a box, before the work is done. Between two counts there is
  never more than a pass over the paragraph. The count does not depend on the
  machine.
- **Each call has its own budget:** `layout` and `layout_spans` for all of their
  lines, and `Paragraph::line` for one, as its caller can stop between lines.
  `Paragraph::new` and the content widths have the same, as they do as much.
- **The default,** 2^24, is over three times what the longest text allowed by
  default (1 MiB) takes at any width. A step is 0.1 to 0.25 microseconds.
- **Tests:** `tests/work.rs` in `otf-fonts-layout` times five kinds of line at
  10,000 to 80,000 pieces: eight times the size may take at most twenty times as
  long, where a square takes 64. It also counts the steps, which is exact, and
  checks that the limit stops hostile input in each of the calls. The three
  layout fuzz targets lay out again under a small limit, which must give the
  same or the error.

## D42: The alignment of the last line (`text-align-last`)
`LayoutOptions::align_last` aligns the last line of the text and each line
before a hard break apart from the others (CSS Text 3 §6.3).
- **`None` is `auto`:** such a line is aligned as `align` says, but to the start
  for `Justify`. It is an `Option` and not a value of `Align`, as `auto` means
  nothing for the other lines.
- **Every hard break makes a last line.** §6.3 has "a line right before a forced
  line break". Until now only those that end a bidi paragraph did, so a line
  before U+2028, a line tabulation or a form feed was justified. It is now at the
  start.
- **A line that `max_lines` or an ellipsis cuts** is one of them only if the text
  or a hard break ends there. It is never justified, so `Justify` puts it at
  the start.
- **A line that cannot be justified,** as it has no spaces, is at the start,
  whatever `align_last` says. This contradicts CSS Text 3 §6.4.3, "Unexpandable
  Text":

  > If the inline contents of a line cannot be stretched to the full width of the
  > line box, then they must be aligned as specified by the `text-align-last`
  > property. (If `text-align-last` is `justify`, then they must be aligned as for
  > `center`.)

  We follow the browsers here, as pages are made for what they do:
  - *Chrome 159 and Firefox 162* put it at the start. They agree in all 90 cases
    measured, in both directions, for text, images and empty elements.
  - *The web platform tests* (at 107d1ff) are not of one mind.
    `text-align/text-align-last-empty-inline.html` is about this rule and wants
    the centre; it was changed to match the spec in 2019 (wpt#17599), and Chrome,
    Edge, Firefox and Safari all fail it. `text-justify/text-justify-none-001.html`
    has lines that cannot stretch under `text-align-last: justify` and wants them
    at the start; all but Safari pass it.

  If browsers change to what the spec says, so should we.
- **Tests:** `tests/css.rs` has Chrome 159's positions for each value of
  `text-align-last` with each of `text-align`, in both directions, and with an
  indent, text that is too wide and spaces that are kept. The `layout` fuzz
  target checks that a last line is as in a block that is all aligned like it.

## D43: Boxes with a direction of their own
`InlineBox::direction` is the CSS `direction` of an element. Until now a box was
always in the paragraph's (D38), so `<span dir="rtl">` had its edges swapped in a
left-to-right paragraph.
- **It decides the sides of the edges, and only that.** `start` and `end` are the
  box's own: the start edge of a right-to-left box is right of its rightmost
  piece on its first line, and its end edge left of the leftmost on its last (CSS
  2.1 §8.6). With `Clone` each line has both. Boxes inside it have their own,
  or the paragraph's, as a flat list does not inherit.
- **It does not reorder text.** `direction` without `unicode-bidi` does not in CSS
  either. For `dir`, or `unicode-bidi`, the caller puts the control characters of
  Writing Modes §2.4.2 in the text, and outside the box's range.
- **`None` is the paragraph's direction,** as before, so nothing changes for
  callers that do not set it.
- **Spaces at the end of a line** are at the paragraph's level (UAX #9, L1), so
  under `pre-wrap` they are not between the text and the end edge of a box in the
  other direction. Such a box does not keep them from hanging (D40), as in
  Chrome.
- **Tests:** `tests/css.rs` has Chrome 159's positions in both directions, for
  boxes on one line, that wrap, with cloned edges, in each other, empty, and with
  kept spaces and hard breaks. The box fuzz targets give boxes directions and
  check the side of every edge.

## D44: Paragraphs to keep (`Paragraph::into_owned`)
A user interface wants to keep a prepared paragraph from one frame to the next, as
a new width then costs only the lines. `Paragraph<'a>` borrows its text and font
stacks, so it could not be stored beside them without `unsafe`.
- **One type, as with `Cow`.** `Paragraph::new` borrows as before, and
  `into_owned` gives a `Paragraph<'static>`: the text in an `Arc<str>`, and each
  font stack once in an `Arc<[Shaper]>`. A `Shaper` is itself a few shared
  pointers, so no font data is copied, and the cache of shape plans stays
  shared. All else was already the paragraph's own.
- **Which to use.** `Paragraph::new` alone for a paragraph that is laid out and
  dropped; `.into_owned()` for one that is stored. To share one between threads
  or owners, put it in an `Arc`; cloning it copies the glyphs.
- **Cost.** `cargo bench -p otf-fonts-layout --bench texts` has it in the column
  `own`. It is a copy of the text and a walk over the spans and groups.
- **Stacks still compare by address** (D36), but only while preparing, which is
  over by then. Stacks that were the same slice stay one.
- **`Paragraph::text`** gives a `&str` of the paragraph, no longer `&'a str`: it
  could not promise more than its own life for a text it owns.

*Rejected:* only an owned paragraph, as one that is used at once would copy its
text and stacks for nothing, and every caller's code would change; a second type,
which doubles the API and its documentation; and taking `Arc`s in `Style` and
`Span`, which would make each caller of `layout` have them.

## D45: Fonts in the program (`Font::from_static`)
A browser compiles its fonts into its binary, so that pages look the same on every
machine, and runs a process for each tab. The system loads such data when it is
touched, and has it in memory once for all of them. `Font::from_bytes` needs an
`Arc<[u8]>`, so each process copied the fonts to its heap: 160 MB for 20 tabs and
8 MB of fonts.
- **API.** `Font::from_static` and `Collection::add_static` take a `&'static [u8]`.
  `from_bytes` and `add_data` are as before. Inside, a file is a `FontData`: a
  static slice or an `Arc<[u8]>`. No unsafe code.
- **`Font::data` gives `&[u8]`** (breaking), as there may be no `Arc` to give. It was
  also used to tell whether two fonts share a file, for which
  `std::ptr::eq(a.data(), b.data())` does the same. A `Shaper` keeps a clone of the
  font for read-fonts, in place of one of the `Arc`.
- **`FontSource::load` gives a `FontData`** (breaking), so that a deferred face can
  be in the program too.
- **The fingerprint (D37)** is the same for the same bytes, and still computed once
  for a file, on first use. It reads the whole file, so it also loads all of it
  into memory, though still once for all processes.
- **`otf_fonts_bundled::FONTS` is a `static`** (breaking in constants only). The
  compiler may copy what a `const` refers to into each crate that uses it: a small
  program had Noto Sans in it twice in a release build and four times in a debug
  one. For the same reason, keep the result of `include_bytes!` in a `static`.
- **Tests** compare addresses, and measure the largest allocation from loading to
  shaping (`alloc-check`), which would show a copy anywhere on the way.

*Rejected:* `from_bytes` with `impl Into<FontData>`, as `vec.into()`, which most
callers write, would no longer say into what; and an `Arc` of the static slice
behind `data()`, `&Arc<&'static [u8]>` being another type.
