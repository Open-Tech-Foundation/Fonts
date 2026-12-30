# Changelog

All notable changes to the `otf-fonts` crates are documented in this file. The crates
release in lockstep: one version, one tag, one set of notes. Prefix each entry with the crate it
touches.
Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/);
versioning: [SemVer](https://semver.org/).

## [Unreleased]

## [0.12.0] - 2026-12-30

### Added
- **otf-fonts-shape:** `ShapedParagraph::piece` gives the glyphs of a short line
  without splitting it into runs or copying them, to measure many. `ShapedPieces`
  keeps those that had to be shaped again.
- **otf-fonts-shape:** `ShapedParagraph::all` shapes every paragraph of a text,
  faster than one by one where they are short.
- **otf-fonts-layout:** `Paragraph::into_owned` gives a `Paragraph<'static>`, which
  has its own copy of the text and shares the fonts, to keep a prepared paragraph
  beside what it was made from (D44). `Paragraph::new` still borrows, for one that
  is used at once.
- **otf-fonts-core:** `Font::from_static` and `Collection::add_static` take a font
  that is compiled into the program, as with `include_bytes!`, and use it where it
  is (D45). `Font::from_bytes` with its `Arc<[u8]>` would first need a copy on the
  heap of each process. `FontData` is either kind of bytes.
- **Repository:** `tsr speed` times paragraphs in the working tree against the last
  release. Results are in `speed/RESULTS.md`.

### Changed
- **otf-fonts-layout:** `Paragraph::min_content_width` is several times faster, and
  so is `max_content_width` for text of one run a line. They measure most lines
  from the glyphs of the paragraph, and place only the others. The widths are the
  same to the last bit.
- **otf-fonts-layout:** `Paragraph::new`, `layout` and `layout_spans` are faster for
  text with many hard breaks or inline boxes. Setting up a font and its options,
  shaping a space for tab stops and measuring took a fixed time for each paragraph
  and each piece of text between boxes; now these share it, and very short runs
  that are there again are shaped once.
- **Breaking:** **otf-fonts-layout:** `Paragraph::text` returns a `&str` that
  borrows from the paragraph, not from the text given to `new`, as a paragraph can
  now own its text.
- **Breaking:** **otf-fonts-core:** `Font::data` returns a `&[u8]`, not an
  `&Arc<[u8]>`, as a font need not be in an `Arc`. To see whether two fonts share
  a file, `Arc::ptr_eq(a.data(), b.data())` becomes
  `std::ptr::eq(a.data(), b.data())`; to keep the bytes, keep a clone of the font.
- **Breaking:** **otf-fonts-core:** `FontSource::load` returns a `FontData`, which
  an `Arc<[u8]>`, a `Vec<u8>` or a `&'static [u8]` becomes with `into()`.
- **Breaking:** **otf-fonts-bundled:** `FONTS` is a `static`, not a `const`. Each
  crate that used it could put another copy of the fonts in the binary. Only code
  that needs it in a constant may need a change.
- **otf-fonts-bundled:** `add_to` no longer copies the fonts to the heap, 0.9 MB in
  each process.

## [0.11.0] - 2026-12-29

### Added
- **otf-fonts-layout:** `LayoutOptions::max_work` limits the steps that one
  call of `layout`, `layout_spans`, `Paragraph::new`, `Paragraph::line` or a
  content width may take, so that no input keeps a caller waiting (D41). A call
  that needs more is `Error::TooMuchWork`. The default,
  `LayoutOptions::DEFAULT_MAX_WORK`, is a few seconds of work at most, and
  over three times what the longest text allowed by default needs.
- **otf-fonts-layout:** `LayoutOptions::align_last` is CSS `text-align-last`:
  the alignment of the last line and of each line before a hard break. `None`,
  the default, is `auto`. A justified line without spaces is at the start
  whatever it says, as in Chrome and Firefox, and not as in CSS Text 3 §6.4.3
  (D42).
- **otf-fonts-layout:** `InlineBox::direction` gives a box its own direction, for
  an element with `dir` or `unicode-bidi`: the start edge of a right-to-left box
  is on its right, on its first line (D43).
- **otf-fonts-layout:** `Span::inserted_controls` says that the bidi control
  characters in a span were put there for CSS `unicode-bidi` or `dir`, and are not
  in the document. Spaces before them at the end of a line are then removed or
  hang (D40).

### Changed
All of these are in **otf-fonts-layout**, and in **otf-fonts**, which
re-exports it. The release that has them must be 0.11.0.

Code still compiles, but may need a change to lay out right:
- **(breaking)** A call can now fail with `Error::TooMuchWork`. If you raise
  `ShapeOptions::max_len` above its default, raise `LayoutOptions::max_work` as
  well. If you must answer sooner than in a few seconds, lower it.
- `InlineBox::start` and `end` are the start and end of the box, in its
  `direction`. Without one they are on the paragraph's sides, as before. If you
  swapped the edges of a box in the other direction yourself, set `direction`
  and stop swapping them.
- `Span::inserted_controls` is new. Set it on the spans of the bidi controls that
  you insert for `unicode-bidi` and `dir`. Without it they keep the spaces before
  them, as before.

The same input can give other lines than in 0.10.0:
- With `Align::Justify`, a line before U+2028, a line tabulation or a form feed
  is aligned to the start. It was justified, though it is a last line (D42).

### Fixed
- **otf-fonts-layout:** the time for a line grew with the square of its inline
  boxes, its spans of different line height or baseline shift, or its boxes over
  spaces, so a page could stop a browser. It now grows with their number. A
  line of 80,000 boxes side by side took over 2 s and takes 0.1 s. Lines are the
  same (D41).
- **otf-fonts-layout:** spaces at the end of a line stayed on it if a bidi
  control came after them, as at the end of `<span dir="ltr">I </span>`, which was
  9.59 wide and not 5.44. They go now if the control is one that the caller
  inserted. After one in the document they stay, as in Chrome (D40).

### Internal
- The lockfiles of `compare/` and `fuzz/` have the current crates. They still
  named 0.9.1.

## [0.10.0] - 2026-12-25

### Added
- **otf-fonts-layout:** `Style::white_space`, `word_break`, `overflow_wrap`
  and `word_spacing` differ by span, as these CSS properties do inside a
  paragraph (CSS Text 3 §3, §5 and §7.1, D40). A span that sets none of the
  first three takes the base style's, then those of `LayoutOptions`. None of
  them keeps spans from shaping together. After a space, the `white-space` of
  the space decides whether a line can wrap; between two other characters,
  that of the nearest element that holds both (§5.1), which
  `InlineBox::white_space` tells. For `word_break` and `overflow_wrap`, which
  CSS leaves open there, the text before decides, as in Chrome.
- **otf-fonts-layout:** `Paragraph` prepares what `layout_spans` takes once
  (bidi levels, break opportunities, shaping), and `Paragraph::line` lays
  out one line at a time from any place in the text, each in its own width
  (`LineOptions`), for text beside floats (D40). A line can be tried in one
  width and again in another. It is broken, reordered, aligned, justified
  and given its boxes, height and, if it is the last there is room for,
  ellipsis as in `layout_spans`; `LineLayout` has it with where the next
  line starts. Its glyphs come from the paragraph's; it is shaped again
  only if it starts or ends where a break changes the shaping. A paragraph
  can be shared across threads.
- **otf-fonts-layout:** `Paragraph::min_content_width` and
  `Paragraph::max_content_width` (CSS min-content and max-content): the
  widest piece that no line break divides, and the widest line between hard
  breaks, with the edges of inline boxes and the indent. As in CSS, breaks
  inside words count in the first with `OverflowWrap::Anywhere`, not with
  `BreakWord`. Where something of negative width or a negative indent
  takes a line back, the first is as far as the text reaches at width 0, and
  the second is no less: both are 50 for objects of 50 and -60 (D40).
- **otf-fonts-layout:** `LayoutOptions::indent` (CSS `text-indent`) puts
  space before the first line of the text.
- **otf-fonts-layout:** `WhiteSpace` says what happens to spaces at the end
  of a line, as CSS `white-space` does (CSS Text 3 §3 and §4.1.3, D40).
  Under `Pre` and `BreakSpaces` they are kept and take up room, in the line
  and in the content widths, and under `BreakSpaces` a line can break after
  each. Under `PreWrap` they hang: where a line wraps they stick out of it,
  without counting in its width, but are in `Line::content` and in the inline
  boxes around them. Before a hard break or the end of the text they take the
  room there is.
  `Normal`, the default, lays out as before.
- **otf-fonts-layout:** an `InlineBox` may have an empty range, for a padded
  `<span></span>`: it takes the room of its edges, and no line breaks between
  it and the text before it (CSS 2.1 §9.4.2, CSS Text 3 §5.1, D40).
  `InlineBox::inside` puts one at the start or the end of another box inside
  that box. After a hard break at the end of the text, and in empty text, an
  empty box with edges has a line of its own.
- **otf-fonts-layout:** `Error::InvalidPosition`, for a line asked for past
  the end of the text or inside a character.
- **otf-fonts-shape:** `ShapedParagraph` shapes a paragraph once and gives
  its lines as `shape_segments` would, shaping again only those cut where
  shaping is not safe to break (D40).
- **otf-fonts:** re-exports `Paragraph`, `LineOptions`, `LineLayout`,
  `OverflowWrap`, `WhiteSpace` and `ShapedParagraph`.
- **otf-fonts-layout:** `LayoutOptions::whole_pixels` rounds each font's
  ascent, descent and line gap to whole pixels, and the space above the text
  down to one, so that lines are as high as in Chrome and their baselines are
  where Chrome has them (D40). It is off by default.
- **otf-fonts-layout, otf-fonts:** `WholePixelMetrics` gives those numbers for
  a font at a size: its ascent, descent and line gap, and the space above and
  below for a `LineHeight` (D40).
- Every fuzz target reports how many inputs reach what it tests, and
  `scripts/fuzz.sh` fails one under 20% or without a report (D40).

### Changed
All of these are in **otf-fonts-layout**, and in **otf-fonts**, which
re-exports it. The release that has them must be 0.10.0.

Breaking, as code that uses them no longer compiles:
- **(breaking)** `LayoutOptions::wrap`, a `bool`, is now `white_space`, a
  `WhiteSpace`. Write `WhiteSpace::Normal` for `true` and `WhiteSpace::NoWrap`
  for `false`. The `no_wrap` method is as it was.
- **(breaking)** `LayoutOptions::overflow_wrap` is an `OverflowWrap` instead
  of a `bool`, with the values of CSS Text 3 (D40). Write `Normal` for
  `false`, and `Anywhere` or `BreakWord` for `true`: both break lines as
  `true` did, and only `Anywhere` makes `min_content_width` smaller. The
  default, `Anywhere`, lays out as before. There is a builder method of the
  same name.
- **(breaking)** `BoxProblem::Empty` is gone. Remove it where you match on it,
  and any code that drops empty boxes: they are laid out now.

Code still compiles, but may need a change to lay out right:
- `InlineBox::white_space` is new. Set it on the box of every element with a
  `white-space` of its own. Spans do not tell which element holds both sides
  of a place between two of them; without it, spans that agree decide there,
  and otherwise the paragraph.
- `InlineBox::inside(index)` is new. An empty box at the start or end of
  another box is outside it unless you call this with that box's index in the
  list. `BoxProblem::NotInside` is the error if it is not at that box.
- `Atom::width` may be negative. Pass an object's width with its margins as it
  is, without a floor of 0. `SpanProblem::InvalidAtom` no longer reports it.
- `Line::content` can start after `Line::range` (see below). Take the text that
  shows from `content`.
- `Style::white_space`, `word_break`, `overflow_wrap` and `word_spacing` are
  new. Until you set them, every span has the paragraph's. A `word_spacing`
  that is not finite is `SpanProblem::InvalidWordSpacing`.

The same input can give other lines than in 0.9.1 (see Fixed for why):
- A right-to-left line that is too wide has a negative `x`.
- A line can hold less text, where it overflowed before.
- `Line::boxes` has pieces of boxes on empty lines and on lines of only
  spaces.
- What follows a word too wide for its line stays with it if a negative margin
  there brings the line back into its width.
- A box that starts with the space a line wraps at, and whose start edge has no
  room there, starts on the next line without that space. The first of the two
  lines ends before the space, and `Line::content` of the second starts after
  it: later than `Line::range`, which it never did before.
- A box that goes on over a hard break has a piece at the break, with its end
  edge if it ends there. That is apart from the text before it where the text
  is in the other direction than the paragraph.
- A no-break space at the end of a line keeps its width, and is in
  `Line::content`.
- A box that starts with the space a line wraps at has its first piece, with
  its start edge, on that line and not on the next. The edge takes room there.
- With an empty box that has edges, a line can come after the end of the text:
  its range is empty, and `LineLayout::next` is one past the text's length.

`layout` and `layout_spans` are now loops over `Paragraph::line`, and give what
they did but for these.

**otf-fonts-woff** uses `otf-compress` 0.4, whose Brotli decoder is its own
code. `brotli-decompressor` and `alloc-no-stdlib` are no longer dependencies.
WOFF and WOFF2 files decode to the same bytes (D24).

### Fixed
- **otf-fonts-layout:** a line whose first word is too wide goes on where a
  negative margin after the word, or an object of negative width, brings it
  back into its width (D40).
- **otf-fonts-layout:** an `Atom` with a negative width, as an object with
  negative margins has, is laid out. It was `SpanProblem::InvalidAtom`, which
  is now only for measures that are not finite.
- **otf-fonts-layout:** the start edge of a box that starts with a space no
  longer overflows the line before if the word there fits without it. The box
  starts on the next line (D38).
- **otf-fonts-layout:** a hard break in a box is at the end of the line in the
  paragraph's direction, so in a right-to-left paragraph a box over
  left-to-right text and the break after it ends at the left (UAX #9 L1, D38).
- **otf-fonts-layout:** a no-break space at the end of a line, or before an
  ellipsis, keeps its width. It was removed like a space (CSS Text 3 §4, D40).
- **otf-fonts-layout:** a box that starts with the space a line wraps at starts
  on that line, as in Chrome (CSS Text 3 §5.1 and §4.1.2, D38).
- **otf-fonts-layout:** a line break is content of the inline box it is in,
  as in browsers. A box that starts with one starts on the line it ends, with
  its start edge there; a box that holds only one has a piece with both
  edges; and an empty line inside a box has a piece of it, with both edges if
  the box is cloned. Those edges take room on their line. A box over only
  spaces that hang at the end of a line is no longer lost (CSS Text 3
  §4.1.3, CSS 2.1 §9.4.2, D40).
- **otf-fonts-layout:** right-to-left text too wide for its line starts at
  the right edge and overflows to the left, with every alignment. It started
  at the left edge. As before, left-to-right text overflows to the right
  (CSS Text 3 §6.1).
- **otf-fonts-layout:** no line is wider than its width when it could have
  been shorter. Lines were fitted by the widths letters have in the whole
  paragraph, but a letter can be wider at the end of a line, without its
  kerning with the next one: `word` at 17 pixels gave `or`, 17.306 wide, on
  a line of 17. The line as it is drawn decides now (CSS Text 3 §5), also
  for the text before an ellipsis and for lines with tabs (D40).

## [0.9.1] - 2026-12-23

### Removed
- **otf-fonts-layout, otf-fonts (breaking):** `change_case` and `Case`,
  added in 0.9.0, and the `icu_casemap` dependency (D39). To change case
  by language, map the text before layout, for example with `icu_casemap`
  itself. A language per span (`Style::language`) stays.

## [0.9.0] - 2026-12-22

### Added
- **otf-fonts-layout:** a language per span (D39): `Style::language`, a
  BCP 47 tag, picks the font's language-specific glyphs and the line
  breaking rules for its text. A span without one takes the base style's,
  and the base style takes `LayoutOptions::shape`'s, so the paragraph's
  language stays the default. Spans in different languages never shape
  together. Where two languages with different rules meet, the
  paragraph's decides the break.
- **otf-fonts-layout:** `change_case(text, range, case, language)` maps
  text to `Case::Upper`, `Lower` or `Title` (CSS `text-transform`) by the
  rules of a language, such as Turkish `i` to `İ`. Call it for each span
  before layout; a word cut into spans maps as one word (D39).
- **otf-fonts-layout:** nested inline boxes (D38, D39). `layout_spans`
  takes a list of `InlineBox`es: margin, border and padding around any
  range of the text, whatever spans and atoms are inside. Boxes nest to
  any depth; two that partly overlap are an error
  (`Error::InvalidBox`, with a `BoxProblem`).
- **otf-fonts-layout:** `InlineBox::decoration_break` (CSS
  `box-decoration-break`, D39): `DecorationBreak::Clone` gives a box both
  its edges on every line that shows some of it, and they take room there.
  `Slice`, the default, has each edge once.
- **otf-fonts-layout:** `Line::boxes` lists a line's `BoxFragment`s, outer
  before inner, each with its edges and its `margin_box()`,
  `border_box()`, `padding_box()` and `content_box()`, to paint
  backgrounds and borders from. A box that bidi reordering pulls apart has
  a fragment for each piece.
- **otf-fonts:** re-exports `Case`, `change_case`, `InlineBox`,
  `BoxFragment`, `BoxProblem` and `DecorationBreak`.

### Changed
- **otf-fonts-layout (breaking):** a paragraph whose language is Japanese
  or Chinese now breaks lines by CSS's `line-break: normal`, so a line may
  start with small kana, `ー`, `〜` or `゠`. The language had no effect on
  line breaking before. Other languages, and text with none, break as they
  did.
- **otf-fonts-layout (breaking):** inline edges moved from spans to boxes.
  `layout_spans` has a new `boxes` argument before `options` (`&[]` for
  none); `Span::start`, `Span::end` and `Span::edges` are now
  `InlineBox`'s; `Line::edges` is replaced by `Line::boxes`;
  `PositionedEdge` has no `span`, as its fragment has the box's `index`;
  and `SpanProblem::InvalidEdge` is `BoxProblem::InvalidEdge`. For the old
  behaviour, give each span with edges a box of the same range.
- **otf-fonts-layout (breaking):** an edge without any width is listed
  too, so that a fragment says where its box ends. A span has a run on
  each side of where a box starts or ends. `Style` has a new `language`
  field.
- **otf-fonts-layout:** depends on `icu_casemap` and `icu_locale_core`
  2.4, on the same ICU4X minor as the rest.

### Fixed
- **otf-fonts-layout:** a start edge before a space that hangs at the end
  of a line is no longer lost: it goes to the next line, with the box's
  first visible character.

## [0.8.0] - 2026-12-16

### Changed

- `otf-fonts-woff` now uses `otf-compress` 0.3 (was 0.2). Only its `deflate`
  and `brotli` features are built, as before; 0.3 makes CRC-32 about 5×
  faster and changes nothing WOFF or WOFF2 decoding relies on.

## [0.7.0] - 2026-12-16

### Added
- **otf-fonts-layout:** baseline shift per text span (CSS
  `vertical-align`, D38): `Style::baseline_shift` takes `BaselineShift`
  `Sub`, `Super` (Chrome's offsets, from the base size), `Middle` or a
  `Length`, and lines grow to fit the shifted text. Each
  `PositionedRun` reports its `baseline`. Spans with different shifts
  shape apart. Atoms take the same shift by the same rules
  (`Atom::baseline_shift`; `Middle` centres the atom on half the base
  font's x-height), with `PositionedAtom::baseline` moved to match.
- **otf-fonts-layout:** inline edges (D38): `Span::start` and `Span::end`
  take an `InlineEdge` of margin, border and padding widths. No line
  break separates an edge from the span's first or last visible
  character; a wrapped span has its start edge on its first line and its
  end edge on its last; edges sit on the paragraph's start and end sides.
  `Line::edges` lists each as a `PositionedEdge`, whose `margin()`,
  `border()` and `padding()` give where each layer sits. Text never
  shapes across an edge.
- **otf-fonts-layout:** `LayoutOptions::word_break` (CSS `word-break`,
  D38): `WordBreak::Normal`, `BreakAll` or `KeepAll`, through ICU4X's
  line segmenter.
- **otf-fonts:** re-exports `BaselineShift`, `InlineEdge`, `EdgeSide`,
  `PositionedEdge` and `WordBreak`.
- **otf-fonts-core:** `Font::fingerprint() -> u64`, a fingerprint of the
  whole font file's bytes for catching mistakes such as fonts in the
  wrong order or the wrong collection (D37); pair it with `Font::index`
  for a face. The algorithm is 64-bit FNV-1a, fixed within a `0.x` minor
  version: a change comes with a minor version bump and an entry here.
  It is not a security or integrity measure. It is computed on first
  call and shared by clones and by the fonts a `Collection` returns, so
  `Font::from_bytes` does no more work than before.

### Changed
- **otf-fonts-layout:** a span's line box now comes from the first font
  of its stack, as CSS takes it from the first available font (D38). With
  a fixed or relative line height, fallback fonts no longer make a line
  taller: Hebrew in a Latin-first stack at `Fixed(24.0)` gives exactly 24
  units a line, where it gave more before. `LineHeight::Normal` still
  counts the fallback fonts in use. This applies to `layout` too.
- **otf-fonts-layout (breaking):** `LayoutOptions::break_words` is
  renamed `overflow_wrap`, after the CSS property it implements, next to
  the new `word_break`. `Line` has a new `edges` field, `PositionedRun` a
  new `baseline`, `Style` a new `baseline_shift`, and `Span` new `start`
  and `end`; `SpanProblem` adds `InvalidBaselineShift` and `InvalidEdge`.
- **otf-fonts-core:** `Collection::add_data` checks every font of a
  collection before adding any, so a damaged collection adds nothing
  where it used to add the faces before the bad one.

## [0.6.0] - 2026-12-15

### Added
- **otf-fonts-layout:** paragraphs with mixed styles and inline objects,
  for rich text that must match browsers (D36). `layout_spans(text,
  base, spans, options)` takes the paragraph's base `Style` and spans
  that tile the text, each a `Style` (font stack, size, letter spacing,
  features, optional line height; weight through the stack's shapers) or
  an `Atom` (an inline object written as U+FFFC, with a width, ascent
  and descent), plus a `tag: u32` the caller uses for colour, decoration
  or links. Bidi and line breaking run over the whole paragraph; spans
  whose styles shape alike are shaped together, so kerning and ligatures
  survive a colour change, and glyphs are split back into one run per
  span. Stacks compare by identity: separately built stacks never join.
  Lines follow CSS's line box: the base style is a strut on every line,
  each span brings its own line height with half-leading, and atoms
  their ascent and descent. The ellipsis is set in the base style, and
  letter spacing turns off optional ligatures as CSS does. Malformed
  spans (empty, overlapping, out of range, leaving gaps, an atom not on
  one U+FFFC, a bad size, spacing or line height) are
  `Error::InvalidSpan` with a `SpanProblem`, and a bad base style is
  `Error::InvalidBase`; never panics. A new `layout_spans` fuzz target
  covers them.
- **otf-fonts-layout:** each `PositionedRun` gives its `span` (`None`
  for the ellipsis) and its font's `underline` and `strikeout` at its
  size; each `Line` gives its
  `atoms` as `PositionedAtom`s (span, `x`, `baseline`, size), in visual
  order.
- **otf-fonts-shape:** `shape_segments` shapes one line whose parts
  (`Segment`) have their own font stack and options, with bidi and
  scripts resolved over the whole line. `shape_line` is its one-segment
  case.
- **otf-fonts:** re-exports the new items (the layout `Style` as
  `SpanStyle`).

### Changed
- **otf-fonts-layout:** `layout` is now `layout_spans` with one span and
  its one style as the base, so there is one implementation. Output is
  unchanged except where a line's text is all in fallback fonts: the
  strut now makes it at least as tall as the stack's first font at the
  line height, as browsers do, so a paragraph's lines keep even spacing,
  and a `Fixed` line height can come out taller than asked (new golden
  `fallback_strut`). Breaking for code that builds `PositionedRun` or
  `Line` values: they have the new fields.

## [0.5.0] - 2026-12-09

### Added
- **otf-fonts-bundled:** 235 symbols beyond Noto Sans, from small subsets
  of Noto Sans Symbols 2, Noto Sans Math and Noto Sans Symbols (60 KB
  together): arrows, math operators, check marks and boxes, shapes,
  numbers in circles, warning and everyday signs, keyboard and media keys.
  `symbols.txt` lists them; `scripts/make-bundled-symbols.py` rebuilds the
  subsets from pinned sources with our own subsetter (D35).
- `tsr harfbuzz` checks Devanagari with the bundled Noto Sans, and mixed
  text with symbols across the four bundled fonts.

### Changed
- **otf-fonts-bundled:** the bundle is Noto Sans (Latin, Greek, Cyrillic
  and Devanagari, which it already had) and the symbol subsets, about
  0.9 MB. Noto Sans Tamil and Noto Sans Arabic are no longer bundled, and
  `FONTS` holds four fonts instead of three. Breaking: load Tamil, Arabic
  or other scripts from system fonts or with `Collection::add_data`
  (D35). `otf-fonts-system` and the `otf-fonts` facade describe the new
  bundle.

## [0.4.0] - 2026-12-09

### Added
- **otf-fonts-core:** colour glyphs as data, for 2D-Engine to paint (D32).
  `Instance::paint_color` walks a glyph's `COLRv1` paint graph, or its
  `COLRv0` layers, into a `ColorPainter`, with the instance's variations
  applied. The callbacks cover transforms, glyph and box clips, layers with
  every composite mode, and solid, linear, radial and sweep `Brush`es.
  `Instance::color_format` says which format a glyph has (v1 wins over v0),
  and `Instance::color_clip_box` gives its `ClipList` box at the location.
  `Font::palette_count` and `Font::palette` give `CPAL` palettes as
  straight-alpha sRGB, with their light and dark background flags.
  `FOREGROUND_COLOR` (0xFFFF) is passed through. A damaged `COLR` or `CPAL`,
  a cyclic paint graph and one too deep are `Error::Malformed`; a glyph
  without colour data is `None`. A walk allocates nothing unless a gradient
  has more than 32 stops.
- **otf-fonts-core:** bitmap glyphs from `sbix` (Apple Color Emoji) and
  `CBDT`/`CBLC` (Noto Color Emoji as Linux distributions and Android ship
  it) (D33). `Font::bitmap(glyph, ppem)` returns the image of the nearest
  strike (PNG, or raw BGRA for some `CBDT` formats), its pixel size and
  strike size, and the rectangle it covers in font units, y up, with each
  table's placement rules resolved. `Font::bitmap_sizes` lists the strikes.
  Damaged tables and images that are not the PNG they claim are
  `Error::Malformed`; a lookup allocates nothing. The `emoji` example
  writes a character's image to a file.
- Platform emoji fonts are checked in CI (D34). `tsr test:system` reads
  the system's own emoji font through core and shaping: Apple Color Emoji
  (`sbix`) on macOS and Segoe UI Emoji (`COLR`) on Windows are required,
  and Noto Color Emoji (`CBDT`) is read where Linux has it. Every emoji
  tested has a placed bitmap or a balanced `COLR` walk. Flags, ZWJ
  families, skin tones and keycaps shape to one cluster that draws: one
  glyph in the bitmap fonts, and overlapped member glyphs for Segoe UI
  Emoji's families.
  `tsr apple-emoji` (`scripts/check-apple-emoji.py`, a macOS CI job) checks
  `Font::bitmap`'s placement against where Core Text draws the same glyphs.
  The `emoji` example now takes a face index and several characters, and
  prints tab-separated results.
- `corpus/fonts/NotoColorEmoji-Subset.ttf` (`CBDT`) and
  `corpus/fonts/NotoSansVF-Sbix.ttf` (`sbix`), made by
  `scripts/make-bitmap-test-fonts.py`.
- `corpus/fonts/NotoSansVF-Colr.ttf`, a valid variable `COLR`/`CPAL` test
  font, and `NotoSansVF-ColrDamaged.ttf`, its twin with a paint cycle and a
  too-deep graph for the error tests (in `otf-fonts-core`'s test fixtures,
  since OTS and HarfBuzz reject its `COLR`). Both are made by
  `scripts/make-colr-test-font.py`.
- `tsr subset` now requires the documented refusals for the colour test
  fonts, where before it would have failed on them: `Error::NoOutlines`
  for a bitmap-only font, and the instancer's refusal of variable `COLR`.
  `tsr fonttools` checks a bitmap-only font's advances and that it has no
  outlines.
- `alloc-check`, an unpublished crate whose tests count heap allocations;
  it checks that colour glyph walks and bitmap lookups allocate nothing
  (D32, D33).
- The README and `otf-fonts-core`'s README describe colour glyph and emoji
  support: which formats are read, where each is found, an example that
  prefers `COLR` and falls back to a bitmap, and what is not read.
- The `load` fuzz target reads palettes, walks colour glyphs and looks up
  bitmap glyphs.

## [0.3.0] - 2026-12-09

### Added
- **otf-fonts-subset:** `Subset::cff` gives the subset's bare CFF, the
  `FontFile3 /CIDFontType0C` program PDF readers agree on; the `subset`
  example writes it with `--cff PATH` (D30).
- **otf-fonts-core:** `Variations::from_coordinates` takes one value per
  axis in the font's `fvar` order, in the font's units. Axes past the last
  value stay at their defaults; too many values are
  `Error::TooManyCoordinates`, and NaN or infinite ones
  `Error::InvalidCoordinate`. The `Variations` docs now state the rule for
  missing axes, out-of-range values and tags the font lacks (D31).
- `tsr pdf-cff` (`scripts/check-pdf-cff.py`) embeds CFF subsets in PDFs
  and checks that poppler and Ghostscript draw the right glyphs (D30).

### Changed
- **otf-fonts-core, otf-fonts-shape:** `Font::instance` and `Shaper::new`
  refuse NaN and infinite variation values with
  `Error::InvalidCoordinate`, even for a tag the font lacks. Before, NaN
  silently gave the axis's minimum and ±infinity its ends (D31).

### Fixed
- **otf-fonts-subset:** the `Subset::data` docs no longer call the whole
  OpenType file ready to embed for CFF outlines: readers disagree on a
  CID-keyed font in `FontFile3 /OpenType` (D30).

## [0.2.0] - 2026-12-08

### Added
- **otf-fonts-subset:** `SubsetOptions::instance` pins a variable font at a
  position on its axes. The subset is a static font drawing that instance,
  with its widths, matching fontTools' instancer. CFF2 becomes CID-keyed CFF
  for PDF embedding. `Error::UnknownAxis` and `Error::Instance` report axes
  the font lacks and fonts that cannot be instanced (D27).
- **otf-fonts-subset:** `Subset::cid` and `Subset::is_cid_keyed` give each
  glyph's CID in a CID-keyed CFF subset, the code a PDF must write for it
  (D26).
- **otf-fonts-core:** `FontInfo::bounds`, `head`'s bounding box (a PDF
  `FontBBox`); **otf-fonts-subset:** `Subset::bounds` (D26).
- **otf-fonts-subset:** the `subset` example takes `--instance wght=700,…`
  and reports `cids` and `bounds`.
- Test fonts `NotoSansJP-Subset.otf` (CID-keyed) and `NotoSansVF-Subset.ttf`
  (variable TrueType), made by `scripts/make-test-fonts.py`. `tsr subset`
  checks instances against fontTools' instancer, and CIDs and bounds (D29).

### Changed
- **otf-fonts-subset:** `SubsetOptions` is no longer `Eq` (it holds a
  `Variations`); it is still `PartialEq`. Breaking.
- Minimum Rust version 1.98.1, the organisation's single toolchain (D28).

## [0.1.0] - 2026-12-02

### Added
- `tsr release:clean`: refuses a dirty working tree before publishing, which
  Cargo cannot check in this SHA-256 repository (D15).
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
- **otf-fonts-shape:** `Shaper` shapes a run with HarfRust at a variation
  location; `shape_text` splits mixed text by bidi level (UAX #9 with ICU
  data), script (UAX #24) and font (first font in the stack covering each
  grapheme cluster) and shapes each run with its neighbours as context.
  `ShapedText::visual_runs` orders runs for display; uncovered text is
  listed in `ShapedText::missing` (D12–D14).
- **otf-fonts-shape:** `BidiParagraphs` (paragraph-wide bidi analysis with
  rule L1 per line) and `shape_line`, which shapes one line of a paragraph;
  `shape_text` is built on them, and `ShapedText::paragraphs` keeps
  `visual_runs` from reordering across paragraphs. `bidi::visual_order`
  (rule L2) is public for layout.
- **otf-fonts-layout:** `layout` breaks paragraphs into lines at UAX #14
  opportunities (ICU4X) to fit a width, shapes and reorders each line for
  display (bidi L1/L2 per line), aligns (start, end, left, right, centre,
  justify), sets line height (normal, relative, fixed, with half-leading),
  hangs trailing spaces, breaks over-long words between grapheme clusters,
  applies tab stops and cuts with an ellipsis (`max_lines`, `no_wrap`).
  Dictionary breaking for Thai, Lao, Khmer and Myanmar behind the default
  `complex-scripts` feature (D16, D17).
- **otf-fonts-layout:** `layout` fuzz target; golden tests for wrapping,
  alignment, justification, RTL and mixed paragraphs, ellipsis, hard breaks,
  line heights and tabs; Unicode 17 `LineBreakTest.txt` runs when fetched
  (D18).
- **otf-fonts:** `layout` and `complex-scripts` features (default on),
  re-exporting `otf-fonts-layout`; `tsr test:features` checks feature
  combinations.
- **otf-fonts:** the facade: `otf-fonts-core` at the top level, shaping behind
  the default `shape` feature.
- **otf-fonts-shape:** `shape_font` and `shape_text` fuzz targets.
- F2 acceptance: `tsr harfbuzz` compares shaping with HarfBuzz; the Unicode
  17 `BidiCharacterTest.txt` runs as a test when fetched (D14).
- External corpus (`corpus/sources.tsv`, `tsr corpus:fetch`) and the F1
  acceptance check against fontTools (`tsr fonttools`, D11).
- **otf-fonts-subset:** `subset` keeps a `GlyphSet` of a font (TrueType,
  OpenType/CFF including CID fonts, CFF2) through Fontations' `skera`, and
  returns the font file, the old → new glyph map, `to_unicode` text and
  advance widths for PDF embedding. Refuses fonts whose `fsType` forbids
  subset embedding (`Error::NotEmbeddable`, overridable with
  `ignore_embedding_permissions`), glyphs outside the font and fonts without
  outlines; a panic inside the subsetter becomes `Error::Subset`. Options:
  hinting, layout tables, retained glyph IDs, desubroutinized CFF (D20).
- **otf-fonts-subset:** `subset` fuzz target, with five skera 0.10 panics
  it found kept as seeds and replayed by a test (D20), and the F4 acceptance check
  `tsr subset`: every subset passes the OpenType Sanitizer, reads in
  fontTools with the same outlines, advances and cmap, and keeps the same
  glyphs with the same IDs as hb-subset (D21).
- `docs/UPSTREAM.md`: bugs found in dependencies (five skera 0.10 panics),
  their reproducers, workarounds and reporting status.
- **otf-fonts-core:** `Collection` and `Query`: CSS Fonts 4 font matching
  (width, style, weight; ranges for variable fonts, returning the
  variations to apply), generic families, `match_char` fallback and `stack`
  for shaping; `add_as` for caller-chosen descriptors; `add_deferred` with
  a `FontSource` for faces loaded on first match; `Collection::font`.
  `FontInfo::family_names` (every family name, every language),
  `Descriptors`, `Error::Unavailable` (D22, D23).
- **otf-fonts-system:** finds installed fonts on Linux, macOS and Windows
  without fontconfig, describing each from a few tables and loading it only
  when matched; generic families per platform; bounded, deterministic and
  never failing (`Report`). `probe` fuzz target; `tsr test:system`, run in
  CI on all three platforms and in an empty container (D22, D23).
- **otf-fonts-bundled:** Noto Sans, Noto Sans Tamil and Noto Sans Arabic
  compiled in, OFL-1.1, added last by `otf-fonts-system`'s default
  `bundled-fallback` feature (Q-02, D22).
- **otf-fonts:** `system` and `bundled-fallback` features (off by default).
- **otf-fonts-layout:** `Layout::glyph_texts` gives each glyph its font and
  the text it stands for (the cluster's text on its first glyph), for a PDF
  `ToUnicode` map or a subset's `GlyphSet`.
- **otf-fonts:** `subset` feature (default on), re-exporting
  `otf-fonts-subset` with its error as `SubsetError`.
- **otf-fonts-woff:** `decode` and `decode_with` turn WOFF and WOFF2 into
  OpenType, byte-identical to fontTools' decompression. They rebuild WOFF2's
  transformed `glyf`, `loca` and `hmtx`. `format` reports the container.
  Limits on size and compression ratio are checked before decompressing,
  and collections are `Unsupported`. zlib and Brotli come from
  `otf-compress` (Q-04, D24).
- **otf-fonts-woff:** `woff` fuzz target, fixtures from
  `scripts/make-woff-fixtures.py`, and the F6 acceptance check
  `scripts/check-woff.py` (`tsr woff`, its own CI job). It compares 183
  WOFF and WOFF2 files with fontTools' output: Adobe's Source Sans 3 and
  Source Serif 4 releases, plus every corpus font encoded with each set of
  transforms (D25).
- **otf-fonts:** `woff` feature (default on), re-exporting `decode_woff`,
  `decode_woff_with`, `web_font_format`, `WoffOptions`, `WebFontFormat` and
  `WoffError`.
- `docs/UPSTREAM.md`: fontTools 4.69 rebuilds a transformed `hmtx` with
  fewer long metrics than `hhea` declares.

### Changed
- `setup-tsr` installs tsr on Windows runners too (`install.ps1`).
- The empty-container CI job installs `curl` (and CA certificates), which
  the tsr installer needs and `rust:slim` lacks.
- README: the crates table drops its Phase column.
- Release setup: `release.toml` and its generated workflow publish the eight
  crates to crates.io with tags `<crate>@<version>` and notes from this
  changelog, as Compress and Pixels do. Each crate ships `LICENSE` and
  `NOTICE`, and leaves out its tests, which need the repository's corpus.
  CI uses `actions/checkout@v7`.
- **otf-fonts-woff:** `otf-compress` 0.2. A compressed stream its decoder
  reports as unsupported is now `Error::Unsupported`, not `Malformed`.
- The external corpus adds Source Sans 3's and Source Serif 4's WOFF and
  WOFF2 releases. `cargo deny` allows BSD-3-Clause for `alloc-no-stdlib`
  only, which comes in under the Brotli decoder.
- ICU4X 2.4 (Unicode 18): `icu_properties ~2.4`, `icu_segmenter =2.4.0`
  with its Unicode 18 line breaker, which matches every line of Unicode's
  `LineBreakTest.txt`; conformance files moved to 18.0.0 (D19).
- **otf-fonts-shape:** CR LF ends one paragraph, not two (UAX #9 alone would
  make an empty paragraph of the LF).
- CI checks out with `actions/checkout@v6`, which supports this repository's
  SHA-256 object format; v4 failed to fetch.
- Root and crate READMEs follow the Pixels layout.
