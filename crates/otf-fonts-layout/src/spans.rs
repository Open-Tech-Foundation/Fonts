//! Spans: the styles and inline objects of a paragraph (D36).

use core::fmt;
use core::ops::Range;

use otf_fonts_core::Tag;
use otf_fonts_shape::{Feature, ShapeOptions, Shaper};

use crate::case::is_chinese_or_japanese;
use crate::{EdgeSide, Error, LayoutOptions, LineHeight};

/// The object replacement character, which stands for an [`Atom`] in the
/// text.
pub const OBJECT_REPLACEMENT: char = '\u{FFFC}';

/// How text is set: fonts, size, letter spacing, features, language and
/// line height.
/// A span's style, or the paragraph's base style (CSS's root inline box).
///
/// Variations such as weight belong to the stack: each [`Shaper`] is a font
/// at one location in its variation space, so a bold span names a stack of
/// shapers built at `wght` 700.
///
/// Consecutive spans whose styles shape alike (same stack, size, letter
/// spacing, features, language and baseline shift; tag and line height may
/// differ)
/// and that have no inline edge between them are shaped together, so
/// kerning and ligatures cross the boundary between them.
///
/// **Stacks compare by identity, never by content.** Two stacks are the
/// same only if they are the same slice (same address and length). Stacks
/// built separately never join, even from the same fonts at the same
/// variations: text in them is shaped apart, and no ligature or kerning
/// crosses between them. Build one stack per distinct style and share it.
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
pub struct Style<'a> {
    /// The fonts, in order of preference, at the style's variations.
    pub stack: &'a [Shaper],
    /// The font size, in the units of the layout.
    pub size: f32,
    /// Space added after each cluster, in the units of the layout. When it
    /// is not zero, the optional ligatures (`liga`, `clig`, `dlig`, `hlig`)
    /// are off unless [`features`](Self::features) sets them (CSS Text 3).
    pub letter_spacing: f32,
    /// Feature settings on top of the shaper's defaults.
    pub features: &'a [Feature],
    /// The line height this style brings to every line it is on (CSS
    /// `line-height` on an inline box), shared evenly above and below its
    /// text. `None`: a span takes the base style's; the base style takes
    /// [`LayoutOptions::line_height`].
    pub line_height: Option<LineHeight>,
    /// How far the text's baseline sits from the line's (CSS
    /// `vertical-align`). Lines grow to fit shifted text. Ignored on the
    /// base style, as CSS ignores it on the root inline box.
    pub baseline_shift: BaselineShift,
    /// The text's language, a BCP 47 tag (`tr`, `sr-Latn`). `None`: a span
    /// takes the base style's, the paragraph's language; the base style
    /// takes the one in [`LayoutOptions::shape`].
    ///
    /// It picks the font's language-specific glyphs, and the line breaking
    /// rules: Chinese and Japanese text may also break before small kana,
    /// `ー`, `〜` and `゠` (CSS `line-break: normal`). Between text under
    /// different rules, the paragraph's language decides. Spans in
    /// different languages never shape together; tags compare without
    /// regard to case. A tag that is not valid has no effect. To change
    /// case by language, see [`change_case`](crate::change_case).
    pub language: Option<&'a str>,
}

/// A text span's or atom's baseline relative to the paragraph's (CSS
/// `vertical-align`). Spans do not nest, so the "parent" CSS measures from
/// is the base style. `Sub` and `Super` use Chrome's offsets, so that
/// layouts match what Chrome renders.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum BaselineShift {
    /// On the line's baseline.
    #[default]
    Baseline,
    /// Lowered by a fifth of the base size, plus one unit (CSS `sub`, as
    /// Chrome draws it).
    Sub,
    /// Raised by a third of the base size, plus one unit (CSS `super`, as
    /// Chrome draws it).
    Super,
    /// The middle of the text's box (its first font's ascent and descent)
    /// on the base style's baseline raised by half its x-height (CSS
    /// `middle`). Half an em of the base size stands in for a missing
    /// x-height.
    Middle,
    /// Raised by this distance, in the units of the layout; negative
    /// lowers (a CSS length).
    Length(f32),
}

/// The space at one inline edge of a span (CSS's margin, border and
/// padding on an inline box), from the outside in. The edge on the span's
/// start sits before its first character, the one on its end after its
/// last, and no line break separates them. [`DecorationBreak`] says what
/// happens where the span wraps.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct InlineEdge {
    /// The margin: outside the border, may be negative.
    pub margin: f32,
    /// The border width.
    pub border: f32,
    /// The padding: inside the border.
    pub padding: f32,
}

/// What a span's inline edges do where it wraps onto several lines (CSS
/// `box-decoration-break`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DecorationBreak {
    /// The span is one box cut into pieces: its start edge is on its first
    /// line only, and its end edge on its last.
    #[default]
    Slice,
    /// Each line's piece is a box of its own: both edges are on every line
    /// that shows some of the span, and take room there.
    Clone,
}

impl InlineEdge {
    /// An edge with these widths.
    pub fn new(margin: f32, border: f32, padding: f32) -> Self {
        Self {
            margin,
            border,
            padding,
        }
    }

    /// The space the edge takes on the line: margin, border and padding.
    pub fn width(&self) -> f32 {
        self.margin + self.border + self.padding
    }

    /// No margin, border or padding.
    pub fn is_empty(&self) -> bool {
        self.margin == 0.0 && self.border == 0.0 && self.padding == 0.0
    }
}

impl<'a> Style<'a> {
    /// `stack` at `size`, with no letter spacing, default features and the
    /// inherited line height and language.
    pub fn new(stack: &'a [Shaper], size: f32) -> Self {
        Self {
            stack,
            size,
            letter_spacing: 0.0,
            features: &[],
            line_height: None,
            baseline_shift: BaselineShift::Baseline,
            language: None,
        }
    }

    /// Sets the language, a BCP 47 tag.
    #[must_use]
    pub fn language(mut self, language: &'a str) -> Self {
        self.language = Some(language);
        self
    }

    /// Sets the baseline shift.
    #[must_use]
    pub fn baseline_shift(mut self, shift: BaselineShift) -> Self {
        self.baseline_shift = shift;
        self
    }

    /// Sets the line height.
    #[must_use]
    pub fn line_height(mut self, line_height: LineHeight) -> Self {
        self.line_height = Some(line_height);
        self
    }

    /// Sets the letter spacing.
    #[must_use]
    pub fn letter_spacing(mut self, letter_spacing: f32) -> Self {
        self.letter_spacing = letter_spacing;
        self
    }

    /// Sets the feature settings.
    #[must_use]
    pub fn features(mut self, features: &'a [Feature]) -> Self {
        self.features = features;
        self
    }

    /// The two styles shape the same: same fonts (the same slice), size,
    /// spacing, features and baseline shift (a glyph cannot sit at two
    /// heights, so no ligature joins shifted and unshifted text). Line
    /// height does not affect shaping. Languages are compared once
    /// inherited, by [`Prepared::new`].
    pub(crate) fn shapes_like(&self, other: &Style<'_>) -> bool {
        self.stack.as_ptr() == other.stack.as_ptr()
            && self.stack.len() == other.stack.len()
            && self.size.to_bits() == other.size.to_bits()
            && self.letter_spacing.to_bits() == other.letter_spacing.to_bits()
            && self.features == other.features
            && self.baseline_shift == other.baseline_shift
    }
}

/// An inline object (an image, an inline block), written as U+FFFC in the
/// text. It is never shaped; it breaks like one unbreakable character, and
/// sits with its baseline on the line's, moved by its
/// [`baseline_shift`](Self::baseline_shift).
#[derive(Copy, Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Atom {
    /// Its width.
    pub width: f32,
    /// Its height above the baseline.
    pub ascent: f32,
    /// Its depth below the baseline, as a positive distance.
    pub descent: f32,
    /// How far its baseline sits from the line's (CSS `vertical-align`),
    /// by the same rules as text: `Sub` and `Super` from the base size,
    /// `Middle` centring its box on half the base font's x-height. Lines
    /// grow to fit it.
    pub baseline_shift: BaselineShift,
}

impl Atom {
    /// An object `width` wide, `ascent` above the baseline and `descent`
    /// below it.
    pub fn new(width: f32, ascent: f32, descent: f32) -> Self {
        Self {
            width,
            ascent,
            descent,
            baseline_shift: BaselineShift::Baseline,
        }
    }

    /// Sets the baseline shift.
    #[must_use]
    pub fn baseline_shift(mut self, shift: BaselineShift) -> Self {
        self.baseline_shift = shift;
        self
    }
}

/// What a span holds.
#[derive(Copy, Clone, Debug)]
pub enum SpanKind<'a> {
    /// Text in a style.
    Text(Style<'a>),
    /// An inline object; the span's text is one U+FFFC.
    Atom(Atom),
}

/// A byte range of a paragraph with its style or inline object, and a tag
/// for the caller.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Span<'a> {
    /// The byte range of the text.
    pub range: Range<usize>,
    /// The caller's value (a colour, a decoration, a link), copied to the
    /// output as the span's index and never read by layout.
    pub tag: u32,
    /// The style, or the object.
    pub kind: SpanKind<'a>,
    /// Margin, border and padding before the span's first character, on
    /// the side of the paragraph's start (left in left-to-right text).
    pub start: InlineEdge,
    /// Margin, border and padding after the span's last character.
    pub end: InlineEdge,
    /// Whether every line the span wraps onto repeats both edges.
    pub decoration_break: DecorationBreak,
}

impl<'a> Span<'a> {
    /// Text in `range` set in `style`, with tag 0.
    pub fn text(range: Range<usize>, style: Style<'a>) -> Self {
        Self {
            range,
            tag: 0,
            kind: SpanKind::Text(style),
            start: InlineEdge::default(),
            end: InlineEdge::default(),
            decoration_break: DecorationBreak::Slice,
        }
    }

    /// The object `atom` at `range`, which must hold one U+FFFC, with tag 0.
    pub fn atom(range: Range<usize>, atom: Atom) -> Self {
        Self {
            range,
            tag: 0,
            kind: SpanKind::Atom(atom),
            start: InlineEdge::default(),
            end: InlineEdge::default(),
            decoration_break: DecorationBreak::Slice,
        }
    }

    /// Sets the tag.
    #[must_use]
    pub fn tag(mut self, tag: u32) -> Self {
        self.tag = tag;
        self
    }

    /// Sets the margin, border and padding at the span's start and end.
    #[must_use]
    pub fn edges(mut self, start: InlineEdge, end: InlineEdge) -> Self {
        self.start = start;
        self.end = end;
        self
    }

    /// Sets what the edges do where the span wraps.
    #[must_use]
    pub fn decoration_break(mut self, decoration_break: DecorationBreak) -> Self {
        self.decoration_break = decoration_break;
        self
    }

    /// The style, for a text span.
    pub fn style(&self) -> Option<&Style<'a>> {
        match &self.kind {
            SpanKind::Text(style) => Some(style),
            SpanKind::Atom(_) => None,
        }
    }

    /// The object, for an atom.
    pub fn as_atom(&self) -> Option<&Atom> {
        match &self.kind {
            SpanKind::Atom(atom) => Some(atom),
            SpanKind::Text(_) => None,
        }
    }
}

/// What is wrong with a span.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SpanProblem {
    /// The range is empty.
    Empty,
    /// The range ends past the text, or before it starts.
    OutOfRange,
    /// The range splits a character.
    NotCharBoundary,
    /// The span starts before the previous one ends.
    Overlap,
    /// Text before the span (or, for index `spans.len()`, at the end of the
    /// text) is in no span.
    Gap,
    /// An atom's text is not exactly one U+FFFC.
    NotObjectReplacement,
    /// The style has no fonts.
    NoFonts,
    /// The size is not finite and positive.
    InvalidSize(f32),
    /// The letter spacing is not finite.
    InvalidLetterSpacing(f32),
    /// An atom's width is negative, or a measure is not finite.
    InvalidAtom,
    /// The line height is negative, NaN or infinite.
    InvalidLineHeight(f32),
    /// A baseline shift length is not finite.
    InvalidBaselineShift(f32),
    /// An inline edge's margin is not finite, or its border or padding is
    /// negative or not finite.
    InvalidEdge,
}

impl fmt::Display for SpanProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("empty range"),
            Self::OutOfRange => f.write_str("range outside the text"),
            Self::NotCharBoundary => f.write_str("range splits a character"),
            Self::Overlap => f.write_str("overlaps the span before it"),
            Self::Gap => f.write_str("text before it is in no span"),
            Self::NotObjectReplacement => f.write_str("an atom's text must be one U+FFFC"),
            Self::NoFonts => f.write_str("style has no fonts"),
            Self::InvalidSize(v) => write!(f, "invalid size {v}"),
            Self::InvalidLetterSpacing(v) => write!(f, "invalid letter spacing {v}"),
            Self::InvalidAtom => f.write_str("atom width negative or a measure not finite"),
            Self::InvalidLineHeight(v) => write!(f, "invalid line height {v}"),
            Self::InvalidBaselineShift(v) => write!(f, "invalid baseline shift {v}"),
            Self::InvalidEdge => {
                f.write_str("edge margin not finite, or border or padding negative")
            }
        }
    }
}

/// Consecutive text spans that shape together: their styles differ at most
/// in tag.
#[derive(Clone, Debug)]
pub(crate) struct Group<'a> {
    pub style: Style<'a>,
    /// Shaping options from the style and the layout options.
    pub shape: ShapeOptions,
    /// The byte range of the text.
    pub range: Range<usize>,
    /// The index of the first span in the group.
    pub first_span: usize,
    /// The number of spans in the group.
    pub span_count: usize,
    /// Its language breaks lines by the Chinese and Japanese rules.
    pub cj_breaks: bool,
}

/// Validated spans with their shaping groups, and the base style.
pub(crate) struct Prepared<'s, 'a> {
    pub spans: &'s [Span<'a>],
    pub groups: Vec<Group<'a>>,
    /// The group of each span; `None` for atoms.
    pub span_group: Vec<Option<usize>>,
    /// The base style, as a group of no spans. Its id is `groups.len()`.
    pub base: Group<'a>,
    /// The base style's line height, which spans without one take.
    pub line_height: LineHeight,
}

/// The ligatures CSS turns off when letter spacing is not zero.
const OPTIONAL_LIGATURES: [Tag; 4] = [
    Tag::new(b"liga"),
    Tag::new(b"clig"),
    Tag::new(b"dlig"),
    Tag::new(b"hlig"),
];

impl<'s, 'a> Prepared<'s, 'a> {
    pub fn new(
        text: &str,
        base: &Style<'a>,
        spans: &'s [Span<'a>],
        options: &LayoutOptions,
    ) -> Result<Self, Error> {
        validate_style(base).map_err(Error::InvalidBase)?;
        validate_spans(text, spans)?;
        let paragraph = base.language.or(options.shape.language.as_deref());
        let mut groups: Vec<Group<'a>> = Vec::new();
        let mut span_group = Vec::with_capacity(spans.len());
        let mut joinable = false;
        for (i, span) in spans.iter().enumerate() {
            let Some(style) = span.style() else {
                span_group.push(None);
                joinable = false;
                continue;
            };
            let language = style.language.or(paragraph);
            // An edge between spans sits between their glyphs, so nothing
            // shapes across it.
            if joinable
                && span.start.is_empty()
                && let Some(last) = groups.last_mut()
                && last.style.shapes_like(style)
                && same_language(last.shape.language.as_deref(), language)
            {
                last.range.end = span.range.end;
                last.span_count += 1;
            } else {
                groups.push(Group {
                    style: *style,
                    shape: shape_options(style, language, options),
                    range: span.range.clone(),
                    first_span: i,
                    span_count: 1,
                    cj_breaks: is_chinese_or_japanese(language),
                });
            }
            span_group.push(Some(groups.len() - 1));
            joinable = span.end.is_empty();
        }
        Ok(Self {
            spans,
            groups,
            span_group,
            base: Group {
                style: *base,
                shape: shape_options(base, paragraph, options),
                range: 0..0,
                first_span: 0,
                span_count: 0,
                cj_breaks: is_chinese_or_japanese(paragraph),
            },
            line_height: base.line_height.unwrap_or(options.line_height),
        })
    }

    /// The id of the base style's group.
    pub fn base_id(&self) -> usize {
        self.groups.len()
    }

    /// A group by id: a span group, or the base style's.
    pub fn group(&self, id: usize) -> Option<&Group<'a>> {
        if id == self.base_id() {
            Some(&self.base)
        } else {
            self.groups.get(id)
        }
    }

    /// The line height of a style: its own, else the base style's.
    pub fn line_height_of(&self, style: &Style<'_>) -> LineHeight {
        style.line_height.unwrap_or(self.line_height)
    }

    /// The index of the span holding byte `pos` (the last span for the end
    /// of the text).
    pub fn span_at(&self, pos: usize) -> usize {
        self.spans
            .partition_point(|s| s.range.end <= pos)
            .min(self.spans.len().saturating_sub(1))
    }

    /// The Chinese and Japanese rules decide a line break at `pos`: the
    /// text on both sides is under them, or the sides differ and the
    /// paragraph's language is. Inline objects have the paragraph's.
    pub fn cj_breaks_at(&self, pos: usize) -> bool {
        let of = |pos| {
            self.group_index_at(pos)
                .and_then(|i| self.groups.get(i))
                .map_or(self.base.cj_breaks, |g| g.cj_breaks)
        };
        let (before, after) = (of(pos.saturating_sub(1)), of(pos));
        if before == after {
            before
        } else {
            self.base.cj_breaks
        }
    }

    /// The index of the group holding byte `pos`, if text there is in one.
    pub fn group_index_at(&self, pos: usize) -> Option<usize> {
        let i = self.groups.partition_point(|g| g.range.end <= pos);
        self.groups
            .get(i)
            .filter(|g| g.range.start <= pos)
            .map(|_| i)
    }
}

/// The edges of `span` on a line whose visible text is `content`, each
/// with the byte of the character it stays with. An edge that is empty
/// is left out.
pub(crate) fn edges_on(
    text: &str,
    span: &Span<'_>,
    content: &Range<usize>,
) -> impl Iterator<Item = (EdgeSide, InlineEdge, usize)> {
    // The piece of the span whose ends have the edges: all of it, or
    // with `Clone` what is on the line.
    let piece = match span.decoration_break {
        DecorationBreak::Slice => span.range.clone(),
        DecorationBreak::Clone => {
            span.range.start.max(content.start)..span.range.end.min(content.end)
        }
    };
    let content = content.clone();
    [
        (EdgeSide::Start, span.start, piece.start),
        (EdgeSide::End, span.end, end_anchor(text, &piece)),
    ]
    .into_iter()
    .filter(move |(_, edge, at)| !piece.is_empty() && !edge.is_empty() && content.contains(at))
}

/// The byte an end edge stays with in `piece` of a span: the start of its
/// last character that is not white space (white space at the end of a line
/// hangs, and the edge stays with the visible text), or of its first
/// character if all are.
pub(crate) fn end_anchor(text: &str, piece: &Range<usize>) -> usize {
    text.get(piece.clone())
        .and_then(|s| s.char_indices().rev().find(|(_, c)| !c.is_whitespace()))
        .map_or(piece.start, |(i, _)| piece.start + i)
}

/// Two language tags are the same; BCP 47 ignores case.
fn same_language(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (None, None) => true,
        _ => false,
    }
}

/// The shaping options for a style in `language`: the layout's direction
/// and script, the style's size and features, with the optional ligatures
/// off under letter spacing.
fn shape_options(
    style: &Style<'_>,
    language: Option<&str>,
    options: &LayoutOptions,
) -> ShapeOptions {
    let mut shape = options.shape.clone();
    shape.language = language.map(str::to_owned);
    shape.size = style.size;
    shape.features.clear();
    if style.letter_spacing != 0.0 {
        shape.features.extend(
            OPTIONAL_LIGATURES
                .iter()
                .filter(|tag| !style.features.iter().any(|f| f.tag == **tag))
                .map(|&tag| Feature::new(tag, 0)),
        );
    }
    shape.features.extend_from_slice(style.features);
    shape
}

fn validate_spans(text: &str, spans: &[Span<'_>]) -> Result<(), Error> {
    let fail = |index, problem| Err(Error::InvalidSpan { index, problem });
    let mut at = 0;
    for (index, span) in spans.iter().enumerate() {
        let range = &span.range;
        if range.start >= range.end {
            return fail(index, SpanProblem::Empty);
        }
        if range.end > text.len() {
            return fail(index, SpanProblem::OutOfRange);
        }
        if !(text.is_char_boundary(range.start) && text.is_char_boundary(range.end)) {
            return fail(index, SpanProblem::NotCharBoundary);
        }
        if range.start < at {
            return fail(index, SpanProblem::Overlap);
        }
        if range.start > at {
            return fail(index, SpanProblem::Gap);
        }
        at = range.end;
        let edge_ok = |e: &InlineEdge| {
            e.margin.is_finite()
                && [e.border, e.padding]
                    .iter()
                    .all(|v| v.is_finite() && *v >= 0.0)
        };
        if !(edge_ok(&span.start) && edge_ok(&span.end)) {
            return fail(index, SpanProblem::InvalidEdge);
        }
        match &span.kind {
            SpanKind::Text(style) => {
                if let Err(problem) = validate_style(style) {
                    return fail(index, problem);
                }
            }
            SpanKind::Atom(atom) => {
                let mut chars = text.get(range.clone()).unwrap_or_default().chars();
                if chars.next() != Some(OBJECT_REPLACEMENT) || chars.next().is_some() {
                    return fail(index, SpanProblem::NotObjectReplacement);
                }
                let finite = [atom.width, atom.ascent, atom.descent]
                    .iter()
                    .all(|v| v.is_finite());
                if !finite || atom.width < 0.0 {
                    return fail(index, SpanProblem::InvalidAtom);
                }
                if let BaselineShift::Length(v) = atom.baseline_shift
                    && !v.is_finite()
                {
                    return fail(index, SpanProblem::InvalidBaselineShift(v));
                }
            }
        }
    }
    if at < text.len() {
        return fail(spans.len(), SpanProblem::Gap);
    }
    Ok(())
}

/// A usable style: fonts, a finite positive size, finite letter spacing, and
/// a finite non-negative line height if it has one.
fn validate_style(style: &Style<'_>) -> Result<(), SpanProblem> {
    if style.stack.is_empty() {
        return Err(SpanProblem::NoFonts);
    }
    if !(style.size.is_finite() && style.size > 0.0) {
        return Err(SpanProblem::InvalidSize(style.size));
    }
    if !style.letter_spacing.is_finite() {
        return Err(SpanProblem::InvalidLetterSpacing(style.letter_spacing));
    }
    if let Some(LineHeight::Relative(v) | LineHeight::Fixed(v)) = style.line_height
        && !(v.is_finite() && v >= 0.0)
    {
        return Err(SpanProblem::InvalidLineHeight(v));
    }
    if let BaselineShift::Length(v) = style.baseline_shift
        && !v.is_finite()
    {
        return Err(SpanProblem::InvalidBaselineShift(v));
    }
    Ok(())
}
