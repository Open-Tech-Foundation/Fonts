# Changelog

All notable changes to the `otf-fonts` crates are documented in this file. The crates
release in lockstep: one version, one tag, one set of notes. Prefix each entry with the crate it
touches.
Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/);
versioning: [SemVer](https://semver.org/).

## [Unreleased]

### Changed
- Root and crate READMEs follow the Pixels layout.

### Added
- Workspace, `tsr` tasks, CI (fmt, clippy, test, doc, MSRV 1.88, `cargo deny`,
  fuzz) and the decision log `docs/DECISIONS.md` (F0).
- **otf-fonts-core:** `Font::from_bytes` and `Font::count` load TrueType,
  OpenType/CFF/CFF2 and `.ttc`/`.otc` collections from shared bytes; a foreign
  file is `Error::NotAFont`, a damaged one `Error::Malformed`.
- **otf-fonts-core:** Fonts stripped to a few tables, as PDF producers embed
  them, load and answer what they can; `Font::metrics` reports a missing
  `head` (D9).
- Fonts is the ecosystem's single Fontations pin: consumers depend on
  `otf-fonts-*` only (D8).
- **otf-fonts-core:** `Font::info` reports names, weight, stretch, style,
  outline format, variation axes and `OS/2` embedding rights (`Embedding`,
  with `allows_embedding` and `allows_subset_embedding`).
- **otf-fonts-core:** `Font::metrics` (ascent, descent, line gap, x and cap
  height, decorations) scaled to a size; `Font::glyph_id` and `Font::chars`
  for character coverage.
- **otf-fonts-core:** Glyph outlines: `Font::instance` fixes a size and a
  `Variations` location (resolved once, with `avar`); `Instance::outline`
  draws into a `Pen`, `Instance::path` records a `Path` with `to_svg`, and
  `Instance::advance` and `Instance::metrics` apply `HVAR` and `MVAR`.
  `Error::NoOutline` for glyphs with nothing to draw.
- **otf-fonts-core:** `load` fuzz target, drawing outlines and advances at the
  default instance and each axis's extremes.
- External corpus (`corpus/sources.tsv`, `tsr corpus:fetch`) and the F1
  acceptance check against fontTools (`tsr fonttools`, D11).
