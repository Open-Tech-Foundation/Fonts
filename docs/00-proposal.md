# otf-fonts — Proposal and Plan

**Status:** Draft for review · 2026-11-30
**Project:** otf-fonts (Open Tech Foundation)
**Crates:** `otf-fonts` and friends (§5)

---

## 1. Why this project exists

Four projects need fonts, and today each solves its slice alone or not at all:

| Project | Needs | Today |
|---|---|---|
| **ES-Runtime** (first priority) | Text measurement, PDF creation, later Canvas `measureText` and `FontFace` | Nothing |
| **PDF** | Shaping and subsetting to *create* PDFs; outlines to *render* them | `otf-pdf-font` uses `skrifa` for cmap/Unicode only; `harfrust` pinned but unused |
| **2D-Engine** | Outlines for glyph runs (M4, T4.1); shaping, bidi, fallback (T6.6) | `otf-2d-engine-text` is a 5-line placeholder |
| **Pixels** | Text in the drawing API (`draw` feature, through `otf-2d-engine-draw`) for watermarks and captions | Nothing |

Putting fonts inside 2D-Engine would force PDF creation — which never rasterizes —
to depend on a renderer. Putting them inside PDF would force the renderer to
depend on a PDF library. Fonts are the shared leaf below all of them.

### Real-world jobs this unlocks (the acceptance targets in §8 come from these)

1. **Generating PDFs** — invoices, receipts, tickets, certificates, reports —
   without Puppeteer/Chromium.
2. **Complex-script PDFs** — Tamil, Devanagari, Arabic, Hebrew. pdf-lib and
   jsPDF do not shape, so these come out wrong in the JS ecosystem today.
3. **PDF form filling** with correct appearance streams in any script.
4. **Server-side text measurement** — fitting, truncation, layout before render.
5. **Font tooling** — inspecting uploaded fonts (names, coverage, embedding
   rights), subsetting web fonts.
6. **Text to outlines** — SVG path data for logos, plotters, laser cutters.
7. Later, through 2D-Engine: watermarks, OG images, charts via Canvas, PDF and
   SVG rendering.

---

## 2. Scope

### In scope

- **Load and inspect:** TrueType, OpenType/CFF/CFF2, collections (`.ttc`/`.otc`),
  variable fonts; names, metrics, cmap coverage, `OS/2` embedding rights (`fsType`).
- **Outlines:** glyph outlines through a pen callback, with variation coordinates.
  Colour glyph data (COLRv0/v1, D32) and colour bitmaps (`sbix`, `CBDT`, D33)
  exposed as data, not painted.
- **Shaping:** text + font + size + features + script/language/direction →
  positioned glyphs with clusters.
- **Itemization and bidi:** split a string into runs by script, direction (UAX #9)
  and available font (fallback).
- **Paragraph layout:** line breaking (UAX #14), wrapping to a width, alignment,
  ellipsis, line metrics. Plain styled text — not CSS.
- **Subsetting** for embedding: keep the used glyphs, return the old → new glyph map
  and the data a PDF needs for `ToUnicode` and `W` arrays.
- **Font matching:** CSS Fonts 4 matching (family, weight, stretch, style) over a
  collection the caller builds.
- **System font discovery** (optional, `std` only): scan the standard font
  directories on Linux, macOS and Windows. No fontconfig.
- **Web fonts:** WOFF and WOFF2 decoding (see Q-04 for Brotli).

### Explicitly out of scope

| Not our problem | Belongs to |
|---|---|
| Rasterization, glyph caches, atlases | 2D-Engine (M4) |
| Hinting | Nobody — 2D-Engine D-05 |
| Painting colour glyphs | 2D-Engine (T4.4) |
| Type1, Type3, PDF encodings and CMaps | PDF (`otf-pdf-font`) |
| HTML/CSS layout, rich text, editing, selection | Consumers |
| Hyphenation | Later, if a consumer asks (Q-06) |
| Font editing or design tools | Non-goal |
| Writing our own OpenType parser or shaper | Non-goal — see §3 |

---

## 3. Key decision: build on Fontations and HarfRust

Unlike the Pixels codecs, we **do not write our own parser or shaper**.

- Fonts are among the most attacked file formats; Fontations (`read-fonts`,
  `skrifa`) is memory-safe, fuzzed, and runs in Chrome on untrusted fonts.
- HarfRust is the HarfBuzz project's Rust port, built on the same `read-fonts`.
  Matching HarfBuzz's shaping across scripts is years of work we would only
  be reproducing.
- It matches existing choices: PDF already ships `skrifa`, and 2D-Engine's
  plan says "Do not write a font parser" (T4.1, Q-03).

What we **own** is the layer people actually call: loading, matching, fallback,
itemization, paragraph layout, subsetting glue, limits, and a stable API.
Fontations is pre-1.0 and changes often; consumers never see its types (§6, P3).

**Fonts is the only project that depends on Fontations or HarfRust.** PDF,
2D-Engine, Pixels and ES-Runtime consume font functionality through the
`otf-fonts-*` crates and never pin `read-fonts`, `skrifa`, `harfrust` or
`skera` themselves. PDF's direct `skrifa` dependency is replaced by
`otf-fonts-core` (§8, Downstream). This makes "one `read-fonts` in the
ecosystem" true by construction rather than by coordinated releases.

---

## 4. Design principles

**P1 — Bytes in, no I/O.** The core takes font data as bytes (`Arc<[u8]>` or a
borrowed slice) and never opens a file. Discovery is a separate, optional crate.
Same embedding model as PDF and Pixels.

**P2 — Hostile input is normal.** `#![forbid(unsafe_code)]`. Malformed fonts are
errors, never panics. Every loop over font data has a limit; shaping and layout
accept a budget so a caller can stop runaway work, as with PDF's `Budget` and
Pixels' `Cancel`.

**P3 — Our types at the boundary.** Glyph IDs, positions, metrics and outlines
come out as plain `otf-fonts` types. Upgrading Fontations is a patch release here,
not a breaking change for four projects.

**P4 — Free-threaded.** Public types are `Send + Sync`. A loaded font is
immutable and cheap to clone. Shaping takes `&self`.

**P5 — Deterministic.** Same input, same fonts → same glyphs and positions on
every platform. System discovery is the only platform-dependent part, and it
only decides *which* fonts are in the collection.

**P6 — Small, pinned dependency set.** A closed allowlist (§7), checked by
`cargo deny`, compatible with ES-Runtime's licence policy.

---

## 5. Crate layout

```
Fonts/
├── otf-fonts-core/     Load, inspect, metrics, cmap, outlines, variations   (read-fonts, skrifa)
├── otf-fonts-shape/    Shaping, script itemization, bidi, fallback          (harfrust, ICU4X)
├── otf-fonts-layout/   Paragraphs: line breaking, wrapping, alignment       (ICU4X segmenter)
├── otf-fonts-subset/   Subsetting for embedding                             (Q-03)
├── otf-fonts-system/   OPTIONAL: system font discovery (std only)
├── otf-fonts-woff/     WOFF / WOFF2 decoding                                (Q-04)
└── otf-fonts/          Facade: re-exports, feature flags per crate
```

Why split: each consumer pulls only what it needs. PDF rendering needs only
`core`; 2D-Engine needs `core` + `shape`; PDF creation needs `layout` + `subset`;
ES-Runtime takes everything.

---

## 6. API sketch (Rust, illustrative)

```rust
use otf_fonts::{Collection, Font, Query, ShapeOptions, Paragraph, Align};

// Load
let font = Font::from_bytes(bytes.into(), 0)?;          // index 0 in a .ttc
let info = font.info();                                  // names, weight, style, fsType, coverage
let m = font.metrics(16.0);                              // ascent, descent, line gap, x/cap height
font.outline(glyph_id, 16.0, &variations, &mut pen)?;    // move_to / line_to / quad_to / curve_to / close

// Collections, matching and fallback
let mut fonts = Collection::new();
fonts.add(font.clone());
fonts.add_system_fonts()?;                               // otf-fonts-system, optional
let face = fonts.match_font(&Query::family("Noto Sans Tamil").weight(700))?;

// Shape one run
let run = face.shape("வணக்கம்", &ShapeOptions::new(16.0))?;  // glyphs: id, x_advance, x/y offset, cluster

// Lay out a paragraph with fallback across the collection
let para = Paragraph::new(&fonts, "Invoice 1042 — வணக்கம் — مرحبا")
    .size(12.0)
    .width(400.0)
    .align(Align::Start)
    .layout()?;
for line in para.lines() {
    for run in line.runs() { /* run.font(), run.glyphs(): (id, x, y) — maps 1:1 to 2D-Engine GlyphRec */ }
}
let width = para.width();                                // measureText

// Subset for embedding
let subset = otf_fonts::subset(&font, para.used_glyphs(&font))?;
// subset.bytes, subset.glyph_map (old → new), subset.to_unicode, subset.widths
```

Output shapes are chosen to fit the consumers directly:

| Consumer | Uses | Maps to |
|---|---|---|
| 2D-Engine | `Font` in its font registry; `run.glyphs()` | `FontRef`, `GlyphRunDesc` + `GlyphRec { id, x, y }` |
| PDF create | `Paragraph`, `subset` | Content-stream `TJ` operators, `FontFile2`/`FontFile3`, `W`, `ToUnicode`, `CIDToGIDMap` |
| PDF render | `Font::outline` | Paths into 2D-Engine |
| `otf-2d-engine-draw` | `Paragraph` for text boxes | Glyph runs in a `Scene`, drawn over images by Pixels |
| ES-Runtime | facade, through PDF and later Canvas | `runtime:pdf` creation, later Canvas `TextMetrics` and `FontFace` |

---

## 7. Dependencies (closed allowlist)

| Crate | Version today | Purpose | Licence |
|---|---|---|---|
| `read-fonts` | 0.47 | Table parsing | MIT / Apache-2.0 |
| `skrifa` | 0.50 | Metrics, outlines, colour data | MIT / Apache-2.0 |
| `harfrust` | 0.16 | Shaping | MIT |
| ICU4X (`icu_properties`, `icu_segmenter`, `icu_casemap`, `icu_locale_core`) | 2.4 (Unicode 18; ES-Runtime moves to it with Fonts, D19) | Script, bidi class, line breaks, case mapping by language (D39) | Unicode-3.0 |
| `skera` | 0.10 (fontations repo) | Subsetting | MIT / Apache-2.0 |
| `otf-compress` (ecosystem) | 0.3, `deflate` + `brotli` (Dropbox's `brotli-decompressor`, with `alloc-no-stdlib`) | WOFF zlib, WOFF2 Brotli (Q-04, D24) | Apache-2.0; MIT / BSD-3-Clause |

All licences are already on ES-Runtime's `deny.toml` allowlist. This table is
the ecosystem's only Fontations pin: consumers depend on `otf-fonts-*`, not on
these crates, so upgrading them is a release of Fonts alone (DECISIONS.md D8).
Versions are the `skera` 0.10 generation (DECISIONS.md D5).

---

## 8. Phases and acceptance targets

Each phase is usable on its own and ends with something ES-Runtime can ship.

### F0 — Repository
Workspace, CI (fmt, clippy, test, deny, MSRV), fuzz targets wired, this proposal
accepted as ADR-0001.

### F1 — Load, inspect, outlines (`core`)
**Done when**
- Loads the test corpus (Noto families, Source Sans/Serif, a CFF2 variable font,
  a `.ttc`) and reports names, metrics, coverage and `fsType` matching `fonttools`.
- Outlines match `fonttools` pen output for every glyph in the corpus, with and
  without variations.
- Fuzzing on malformed fonts: no panics, bounded time and memory.
- **Unlocks:** font inspection (job 5), text to SVG path (job 6), 2D-Engine T4.1.

### F2 — Shaping, itemization, bidi, fallback (`shape`)
**Done when**
- Shaped output matches `hb-shape` (glyph IDs, advances, offsets, clusters) on a
  corpus of Latin, Tamil, Devanagari, Arabic, Hebrew, Thai and CJK text.
- Mixed-script strings fall back to the right font per run; missing glyphs are
  reported, not silently dropped.
- **Unlocks:** text measurement (job 4); replaces 2D-Engine T6.6's text crate.

### F3 — Paragraph layout (`layout`)
**Done when**
- Line breaks match ICU's UAX #14 reference on its test data (met: Unicode
  18 `LineBreakTest.txt`, every line, DECISIONS.md D19).
- Wrapping, alignment (start, end, centre, justify) and ellipsis have golden tests,
  including RTL and mixed-direction paragraphs.
- **Unlocks:** the layout PDF creation and `otf-2d-engine-draw` text boxes need.

### F4 — Subsetting (`subset`)
**Done when**
- Subsets of TrueType and CFF fonts pass the OpenType Sanitizer and `fonttools`
  validation, and draw the same outlines as the originals (met: 218 subsets,
  TrueType, CFF, CID-keyed CFF and CFF2, static and variable, also matching
  hb-subset's glyph map; DECISIONS.md D21).
- Fonts whose `fsType` forbids embedding are refused with a clear error (met:
  `Error::NotEmbeddable`).
- **Unlocks**, together with work in the PDF repo: **PDF creation (jobs 1–3)**. Its
  gate lives there: a Tamil + English invoice passes `qpdf --check`, renders in
  poppler, and its text extracts back exactly — through poppler *and* through
  otf-pdf's own extractor.

### F5 — System fonts (`system`)
**Done when**
- Discovers fonts on Linux, macOS and Windows CI runners; matching follows the
  CSS Fonts 4 algorithm on a golden table (golden table met; discovery met on
  Linux, with the macOS and Windows CI jobs in place, DECISIONS.md D23).
- Works in an empty container (no fonts installed) without failing — see Q-02
  (met locally, CI job in place; bundled fallback in `otf-fonts-bundled`, D22).

### F6 — Web fonts (`woff`)
**Done when** WOFF and WOFF2 from the corpus decode byte-identical to `fonttools`
decompression (met: 183 files, `tsr woff`; a rebuilt `hmtx` deliberately keeps
the font's `numberOfHMetrics` where fontTools breaks it; D24, D25).

### Downstream (tracked in their own repos)
- **ES-Runtime:** no `runtime:fonts` module. Fonts are internal plumbing and
  reach JS through APIs users already need: PDF creation in `runtime:pdf` after
  F4 (users pass font bytes; shaping, layout and subsetting happen inside), and
  later Canvas (`measureText` / `TextMetrics`, `FontFace` / `FontFaceSet`), which
  are web standards. A `runtime:fonts` tooling module (inspect, subset, text to
  path) is added only if a user asks for it. Adopting Fonts with the
  bundled fallback needs an OFL-1.1 exception for `otf-fonts-bundled` in its
  `deny.toml` (D22), and its tests run on ICU 2.4 (D19).
- **PDF:** replace the direct `skrifa` dependency in `otf-pdf-font` (embedded
  TrueType/OpenType cmap → Unicode for text extraction) with `otf-fonts-core`
  once it is on crates.io, and drop `skrifa`, `read-fonts` and `harfrust` from
  PDF's allowlist. Then a creation API (`docs/PLAN.md` "not yet" list) after
  F4, on `otf-fonts-layout` and `otf-fonts-subset`; rendering after 2D-Engine
  M4, with outlines from `otf-fonts-core`.
- **2D-Engine** is the generic home for drawing; front-ends are optional crates
  in its repo that the core never depends on (signed off 2026-12-01):
  - remove `otf-2d-engine-text`; shaping and fallback come from `otf-fonts-shape`;
  - T4.1 uses `otf-fonts-core` for outlines;
  - add `otf-2d-engine-draw`: a small declarative drawing API (rect, ellipse,
    path, text box with wrapping and ellipsis, opacity, rotation, blending)
    that turns a list of drawing steps into one `Scene`, using
    `otf-fonts-layout` for text. No files, no image formats;
  - later `otf-2d-engine-canvas`: the Canvas 2D adapter, recording stateful
    calls into scenes and reusing the draw crate's helpers;
  - update §1 of its architecture doc and `docs/02` §1 to match.
- **Pixels:** thin glue only, behind an optional `draw` feature: open the image,
  render the `otf-2d-engine-draw` scene per tile over it, keep metadata, encode.
  Needs 2D-Engine's first crates.io release (shapes can come before M4; text
  after M4).
- **ES-Runtime:** `runtime:images` exposes `Image.open(…).draw([...])` and
  `Image.create(…)`; Canvas (`OffscreenCanvas`) later, on `otf-2d-engine-canvas`.

---

## 9. Risks

**R1 — Fontations churn.** Pre-1.0, frequent breaking releases. *Mitigation:* P3
(no Fontations types in our API); consumers depend only on `otf-fonts-*`, so a
Fontations upgrade is a Fonts release and never touches their manifests.

**R2 — Scope creep into layout.** Consumers will ask for rich text, CSS and
editing. *Mitigation:* §2 is the boundary; `Paragraph` takes plain styled text only.

**R3 — Empty servers.** Containers often have no fonts, so "default font" output
breaks in production. *Mitigation:* Q-02.

**R4 — Embedding rights.** Embedding a font whose licence forbids it is a legal
problem for users. *Mitigation:* honour `fsType` by default; overriding it is an
explicit, documented option.

---

## 10. Open questions

| # | Question | Recommendation |
|---|---|---|
| ~~Q-01~~ | ~~Name~~ | **Closed:** `otf-fonts` |
| ~~Q-02~~ | Ship a fallback font in the binary? Noto Sans + Noto Sans Tamil + Noto Sans Arabic adds a few MB to ES-Runtime | **Closed:** yes, `otf-fonts-bundled` behind `otf-fonts-system`'s default-on `bundled-fallback`; OFL-1.1 allowed for that crate only (D22). Now Noto Sans and 235 symbols, about 0.9 MB; no regional scripts (D35) |
| ~~Q-03~~ | Subsetting: Fontations' `skera` (formerly `klippa`; a Rust port of HarfBuzz's `hb-subset`, 0.10 on crates.io, handles TrueType and CFF1/CFF2 including CID fonts and `--retain-gids`) or our own? | **Closed:** `skera`, checked against `hb-subset` (D20, D21) |
| ~~Q-04~~ | WOFF2 needs Brotli. `otf-pixels-compress` has none today. Add an owned Brotli decoder there, or use a crate? | **Closed:** the ecosystem's `otf-compress` (0.2; the Compress repo) decodes Brotli, through Dropbox's pure-Rust decoder under its own limits; Pixels and ES-Runtime can share it (D24) |
| ~~Q-05~~ | ~~MSRV: Pixels 1.85, PDF 1.88, 2D-Engine 1.93, ES-Runtime 1.97~~ | **Closed:** 1.88 (D3), then 1.98.1, the one Rust version the organisation now uses (PDF D36; D28) |
| Q-06 | Hyphenation in F3? | No; add when a consumer asks |
| Q-07 | Does the Go GUI toolkit use this over a C ABI, or stay independent? | Stay independent for now |
