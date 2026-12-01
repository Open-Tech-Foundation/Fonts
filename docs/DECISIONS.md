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

## D3: MSRV 1.88 (closes Q-05)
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

## D12: Unicode data from ICU4X `~2.2`; bidi from `unicode-bidi`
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
