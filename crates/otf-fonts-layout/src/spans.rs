//! Spans: the styles and inline objects of a paragraph (D36).

use core::fmt;
use core::ops::Range;
use std::collections::HashMap;
use std::sync::Arc;

use otf_fonts_core::Tag;
use otf_fonts_shape::{Feature, ShapeOptions, Shaper};

use crate::boxes::Boxes;
use crate::breaks::is_chinese_or_japanese;
use crate::held::Held;
use crate::{Error, LayoutOptions, LineHeight, OverflowWrap, WhiteSpace, WordBreak};

/// The object replacement character, which stands for an [`Atom`] in the
/// text.
pub const OBJECT_REPLACEMENT: char = '\u{FFFC}';

/// How text is set: fonts, size, letter and word spacing, features, language,
/// line height and how its lines break.
/// A span's style, or the paragraph's base style (CSS's root inline box).
///
/// Variations such as weight belong to the stack: each [`Shaper`] is a font
/// at one location in its variation space, so a bold span names a stack of
/// shapers built at `wght` 700.
///
/// Consecutive spans whose styles shape alike (same stack, size, letter
/// spacing, features, language and baseline shift; tag, line height, word
/// spacing and how lines break may differ)
/// and that have no edge of an [`InlineBox`](crate::InlineBox) between them
/// are shaped together, so kerning and ligatures cross the boundary between
/// them.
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
    /// regard to case. A tag that is not valid has no effect.
    pub language: Option<&'a str>,
    /// Space added after each word separator (spaces and no-break spaces), in
    /// the units of the layout (CSS `word-spacing`). It does not change how
    /// text shapes. The base style's also counts in the distance between tab
    /// stops.
    pub word_spacing: f32,
    /// Whether lines wrap in the text, and what happens to its spaces at the
    /// end of a line (CSS `white-space`). `None`: a span takes the base
    /// style's; the base style takes [`LayoutOptions::white_space`]. This and
    /// the next two do not keep spans from shaping together.
    ///
    /// After a space, that of the space says whether a line can wrap. Between
    /// two other characters in different spans, it is that of the element
    /// around both, by [`InlineBox::white_space`](crate::InlineBox::white_space)
    /// (CSS Text 3 §5.1). Without a box that says it, spans that agree decide,
    /// and between others, and beside an inline object, the paragraph does.
    pub white_space: Option<WhiteSpace>,
    /// Where lines may break between letters (CSS `word-break`). `None`: a
    /// span takes the base style's; the base style takes
    /// [`LayoutOptions::word_break`]. Between two spans, that of the text
    /// before decides, as in Chrome (CSS leaves it open).
    pub word_break: Option<WordBreak>,
    /// Whether a word that is wider than the line on its own may break inside
    /// (CSS `overflow-wrap`). `None`: a span takes the base style's; the base
    /// style takes [`LayoutOptions::overflow_wrap`]. Between two spans, that
    /// of the text before decides, as in Chrome (CSS leaves it open).
    pub overflow_wrap: Option<OverflowWrap>,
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
            word_spacing: 0.0,
            white_space: None,
            word_break: None,
            overflow_wrap: None,
        }
    }

    /// Sets the language, a BCP 47 tag.
    #[must_use]
    pub fn language(mut self, language: &'a str) -> Self {
        self.language = Some(language);
        self
    }

    /// Sets the word spacing.
    #[must_use]
    pub fn word_spacing(mut self, word_spacing: f32) -> Self {
        self.word_spacing = word_spacing;
        self
    }

    /// Sets whether lines wrap and what happens to spaces at their end.
    #[must_use]
    pub fn white_space(mut self, white_space: WhiteSpace) -> Self {
        self.white_space = Some(white_space);
        self
    }

    /// Sets where lines may break between letters.
    #[must_use]
    pub fn word_break(mut self, word_break: WordBreak) -> Self {
        self.word_break = Some(word_break);
        self
    }

    /// Sets whether a word wider than the line may break inside.
    #[must_use]
    pub fn overflow_wrap(mut self, overflow_wrap: OverflowWrap) -> Self {
        self.overflow_wrap = Some(overflow_wrap);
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
    /// Its width with its margins, which can make it negative: what follows
    /// is then over what comes before.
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
    /// The bidi control characters in this span are not in the document: the
    /// caller put them there for CSS `unicode-bidi` or `dir`. They are U+061C,
    /// U+200E, U+200F, U+202A to U+202E and U+2066 to U+2069.
    ///
    /// Such a control does not keep the spaces before it from the end of a line:
    /// those are removed or hang as if it were not there (CSS Text 4 §4.3.1).
    /// After one that is in the document the spaces stay, as in Chrome. It says
    /// nothing about other characters in the span.
    pub inserted_controls: bool,
}

impl<'a> Span<'a> {
    /// Text in `range` set in `style`, with tag 0.
    pub fn text(range: Range<usize>, style: Style<'a>) -> Self {
        Self {
            range,
            tag: 0,
            kind: SpanKind::Text(style),
            inserted_controls: false,
        }
    }

    /// The object `atom` at `range`, which must hold one U+FFFC, with tag 0.
    pub fn atom(range: Range<usize>, atom: Atom) -> Self {
        Self {
            range,
            tag: 0,
            kind: SpanKind::Atom(atom),
            inserted_controls: false,
        }
    }

    /// Sets the tag.
    #[must_use]
    pub fn tag(mut self, tag: u32) -> Self {
        self.tag = tag;
        self
    }

    /// Sets whether the bidi controls in the span are the caller's own
    /// ([`inserted_controls`](Self::inserted_controls)).
    #[must_use]
    pub fn inserted_controls(mut self, inserted: bool) -> Self {
        self.inserted_controls = inserted;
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

impl Style<'_> {
    /// The style without its fonts, features and language.
    fn without_borrows(self) -> Style<'static> {
        Style {
            stack: &[],
            features: &[],
            language: None,
            size: self.size,
            letter_spacing: self.letter_spacing,
            line_height: self.line_height,
            baseline_shift: self.baseline_shift,
            word_spacing: self.word_spacing,
            white_space: self.white_space,
            word_break: self.word_break,
            overflow_wrap: self.overflow_wrap,
        }
    }
}

impl Span<'_> {
    /// The span with its style as [`Style::without_borrows`] gives it.
    fn without_borrows(self) -> Span<'static> {
        Span {
            range: self.range,
            tag: self.tag,
            kind: match self.kind {
                SpanKind::Text(style) => SpanKind::Text(style.without_borrows()),
                SpanKind::Atom(atom) => SpanKind::Atom(atom),
            },
            inserted_controls: self.inserted_controls,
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
    /// The word spacing is not finite.
    InvalidWordSpacing(f32),
    /// An atom's width, ascent or descent is not finite.
    InvalidAtom,
    /// The line height is negative, NaN or infinite.
    InvalidLineHeight(f32),
    /// A baseline shift length is not finite.
    InvalidBaselineShift(f32),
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
            Self::InvalidWordSpacing(v) => write!(f, "invalid word spacing {v}"),
            Self::InvalidAtom => f.write_str("atom measure not finite"),
            Self::InvalidLineHeight(v) => write!(f, "invalid line height {v}"),
            Self::InvalidBaselineShift(v) => write!(f, "invalid baseline shift {v}"),
        }
    }
}

/// Text that shapes together: consecutive spans, or parts of them between
/// inline edges, whose styles differ at most in tag and line height.
#[derive(Clone, Debug)]
pub(crate) struct Group<'a> {
    pub style: Style<'a>,
    /// The fonts of the style. Its own field is not for use, as
    /// [`Prepared::into_owned`] leaves it empty.
    pub stack: Held<'a, [Shaper]>,
    /// Shaping options from the style and the layout options.
    /// Groups close by with the same share them.
    pub shape: Arc<ShapeOptions>,
    /// The byte range of the text.
    pub range: Range<usize>,
    /// Its language breaks lines by the Chinese and Japanese rules.
    pub cj_breaks: bool,
}

/// Validated spans with their shaping groups, and the base style.
#[derive(Clone, Debug)]
pub(crate) struct Prepared<'a> {
    pub spans: Vec<Span<'a>>,
    pub groups: Vec<Group<'a>>,
    /// The first group of each span; `None` for atoms.
    pub span_group: Vec<Option<usize>>,
    /// The base style, as a group of no spans. Its id is `groups.len()`.
    pub base: Group<'a>,
    /// The base style's line height, which spans without one take.
    pub line_height: LineHeight,
    /// As [`LayoutOptions::whole_pixels`].
    pub whole_pixels: bool,
}

/// How many groups back something that groups share is looked for: enough for
/// text that goes back and forth between a few styles.
pub(crate) const NEAR: usize = 4;

/// The ligatures CSS turns off when letter spacing is not zero.
const OPTIONAL_LIGATURES: [Tag; 4] = [
    Tag::new(b"liga"),
    Tag::new(b"clig"),
    Tag::new(b"dlig"),
    Tag::new(b"hlig"),
];

impl<'a> Prepared<'a> {
    /// Groups `spans`, which with `base` must be valid ([`validate`]).
    pub fn new(
        base: &Style<'a>,
        spans: Vec<Span<'a>>,
        boxes: &Boxes,
        options: &LayoutOptions,
    ) -> Self {
        let paragraph = base.language.or(options.shape.language.as_deref());
        let mut groups: Vec<Group<'a>> = Vec::new();
        let mut span_group = Vec::with_capacity(spans.len());
        let mut joinable = false;
        for span in &spans {
            let Some(style) = span.style() else {
                span_group.push(None);
                joinable = false;
                continue;
            };
            let language = style.language.or(paragraph);
            // An inline edge sits between glyphs, so nothing shapes across
            // it, inside a span or between two.
            let stops = boxes.unshaped_in(&span.range);
            let first = span.range.start;
            let starts = core::iter::once(first).chain(stops.iter().copied());
            let ends = stops.iter().copied().chain([span.range.end]);
            let mut span_first = None;
            for (start, end) in starts.zip(ends) {
                if joinable
                    && !boxes.is_unshaped(start)
                    && let Some(last) = groups.last_mut()
                    && last.style.shapes_like(style)
                    && same_language(last.shape.language.as_deref(), language)
                {
                    last.range.end = end;
                } else {
                    let near = groups.iter().rev().take(NEAR);
                    let alike = near.map(|g| (&g.style, &g.shape)).find(|(s, shape)| {
                        s.size == style.size
                            && s.features == style.features
                            && (s.letter_spacing == 0.0) == (style.letter_spacing == 0.0)
                            && shape.language.as_deref() == language
                    });
                    let shape = match alike {
                        Some((_, shape)) => shape.clone(),
                        None => Arc::new(shape_options(style, language, options)),
                    };
                    groups.push(Group {
                        style: *style,
                        stack: Held::Borrowed(style.stack),
                        shape,
                        range: start..end,
                        cj_breaks: is_chinese_or_japanese(language),
                    });
                }
                joinable = true;
                span_first.get_or_insert(groups.len() - 1);
            }
            span_group.push(span_first);
        }
        Self {
            spans,
            groups,
            span_group,
            base: Group {
                style: *base,
                stack: Held::Borrowed(base.stack),
                shape: Arc::new(shape_options(base, paragraph, options)),
                range: 0..0,
                cj_breaks: is_chinese_or_japanese(paragraph),
            },
            line_height: base.line_height.unwrap_or(options.line_height),
            whole_pixels: options.whole_pixels,
        }
    }

    /// The same with its own share of the fonts. Styles leave out what has gone
    /// into the groups: the fonts, the features and the language.
    pub fn into_owned(self) -> Prepared<'static> {
        // Each stack is copied once, so those that were the same still are.
        let mut stacks: HashMap<(usize, usize), Arc<[Shaper]>> = HashMap::new();
        let mut owned = |group: Group<'a>| {
            let stack = match &group.stack {
                Held::Shared(stack) => stack.clone(),
                Held::Borrowed(stack) => stacks
                    .entry((stack.as_ptr().addr(), stack.len()))
                    .or_insert_with(|| Arc::from(*stack))
                    .clone(),
            };
            Group {
                style: group.style.without_borrows(),
                stack: Held::Shared(stack),
                shape: group.shape,
                range: group.range,
                cj_breaks: group.cj_breaks,
            }
        };
        Prepared {
            groups: self.groups.into_iter().map(&mut owned).collect(),
            base: owned(self.base),
            spans: self.spans.into_iter().map(Span::without_borrows).collect(),
            span_group: self.span_group,
            line_height: self.line_height,
            whole_pixels: self.whole_pixels,
        }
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

/// The base style is usable and the spans tile the text.
pub(crate) fn validate(text: &str, base: &Style<'_>, spans: &[Span<'_>]) -> Result<(), Error> {
    validate_style(base).map_err(Error::InvalidBase)?;
    validate_spans(text, spans)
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
                if !finite {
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

/// A usable style: fonts, a finite positive size, finite spacing, and a finite non-negative line height if it has one.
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
    if !style.word_spacing.is_finite() {
        return Err(SpanProblem::InvalidWordSpacing(style.word_spacing));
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
