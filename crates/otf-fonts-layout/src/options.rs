//! Layout options.

use otf_fonts_shape::ShapeOptions;

use crate::work::Work;

/// Horizontal alignment of each line within the layout width.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    /// The start edge of the paragraph's direction: left for left-to-right
    /// paragraphs, right for right-to-left ones.
    #[default]
    Start,
    /// The end edge of the paragraph's direction.
    End,
    /// The left edge, whatever the direction.
    Left,
    /// The right edge, whatever the direction.
    Right,
    /// Centred.
    Center,
    /// Both edges, by widening the spaces between words. The last line of a
    /// paragraph, and one before a hard break, is aligned to the start unless
    /// [`LayoutOptions::align_last`] says otherwise. So is any line without
    /// spaces.
    Justify,
}

/// Where lines may break between letters (CSS `word-break`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum WordBreak {
    /// The customary rules of each script (UAX #14): between words, and
    /// between Chinese and Japanese characters.
    #[default]
    Normal,
    /// Also between any two letters of a word, in any script, except
    /// inside a grapheme cluster (CSS `word-break: break-all`).
    BreakAll,
    /// Never between letters of a word, even in Chinese, Japanese and
    /// Korean, whose text then breaks only at spaces and punctuation (CSS
    /// `word-break: keep-all`).
    KeepAll,
}

/// Whether a word that is wider than the line on its own may break inside
/// (CSS `overflow-wrap`).
///
/// Separate from [`WordBreak`], which says where lines may break whether or
/// not a word fits.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverflowWrap {
    /// No: it overflows the line.
    Normal,
    /// Between any two grapheme clusters. These breaks count in
    /// [`Paragraph::min_content_width`](crate::Paragraph::min_content_width),
    /// so a box sized to its text can be as narrow as one cluster.
    Anywhere,
    /// Lines break as with [`Anywhere`](Self::Anywhere), but the breaks do
    /// not count in
    /// [`Paragraph::min_content_width`](crate::Paragraph::min_content_width),
    /// which is as with [`Normal`](Self::Normal).
    BreakWord,
}

/// Whether lines wrap, and what happens to the spaces at the end of a line
/// (CSS `white-space`).
///
/// The text is laid out as it is given: the caller collapses spaces and turns
/// line feeds into spaces for the values that do so in CSS. A hard break left
/// in the text always ends the line. A no-break space is no space here: it is
/// kept, with its width, whatever the value.
///
/// | Value | Wraps | Spaces at the end of a line |
/// |---|---|---|
/// | [`Normal`](Self::Normal), [`PreLine`](Self::PreLine) | yes | removed |
/// | [`NoWrap`](Self::NoWrap) | no | removed |
/// | [`Pre`](Self::Pre) | no | kept |
/// | [`PreWrap`](Self::PreWrap) | yes | hang |
/// | [`BreakSpaces`](Self::BreakSpaces) | yes | kept, and wrap |
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum WhiteSpace {
    /// Lines wrap, and spaces at their end are removed.
    #[default]
    Normal,
    /// Lines end only at hard breaks. Spaces at their end are removed.
    NoWrap,
    /// Lines end only at hard breaks. Spaces at their end are kept, and take
    /// up room.
    Pre,
    /// Lines wrap, and spaces at their end hang: they stick out of the line,
    /// without counting in its width, but are still in the inline boxes they are
    /// in. Before a hard break and at the end of the text, only those do that
    /// there is no room for. Spaces with the padding or the border of an
    /// inline box after them do not hang, and are kept.
    PreWrap,
    /// As [`PreWrap`](Self::PreWrap), but spaces never hang: they take up room
    /// at the end of a line as well, and a line can break after each of them.
    BreakSpaces,
    /// The same here as [`Normal`](Self::Normal): in CSS, it differs in how the
    /// text is collapsed.
    PreLine,
}

impl WhiteSpace {
    /// Lines break at more than hard breaks.
    pub(crate) fn wraps(self) -> bool {
        !matches!(self, Self::NoWrap | Self::Pre)
    }
}

/// The height of each line.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum LineHeight {
    /// The fonts' own line spacing: the largest ascent, descent and line gap
    /// among the fonts on the line (CSS `line-height: normal`).
    Normal,
    /// A multiple of the font size (CSS `line-height: 1.5`).
    Relative(f32),
    /// A fixed height, in the units of the size (CSS `line-height: 18px`).
    Fixed(f32),
}

/// How to lay out a paragraph.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct LayoutOptions {
    /// Size, features and base direction for shaping, and the paragraph's
    /// language, which picks language-specific glyphs and line breaks (see
    /// [`Style::language`](crate::Style::language)).
    pub shape: ShapeOptions,
    /// The width to wrap at, in the units of the size. `None` never wraps:
    /// each paragraph is one line.
    pub width: Option<f32>,
    /// Horizontal alignment.
    pub align: Align,
    /// Alignment of the last line and of each line before a hard break (CSS
    /// `text-align-last`). `None` is CSS's `auto`: as [`align`](Self::align),
    /// but [`Align::Start`] for [`Align::Justify`]. The line
    /// that [`max_lines`](Self::max_lines) keeps last is one of them only if the
    /// text or a hard break ends there.
    pub align_last: Option<Align>,
    /// Line height; for [`layout_spans`](crate::layout_spans), the base
    /// style's when it sets none.
    pub line_height: LineHeight,
    /// The most lines to keep; text after them is cut, and the last kept
    /// line ends with [`ellipsis`](Self::ellipsis) if one is set.
    pub max_lines: Option<usize>,
    /// Text that marks a cut: shown at the end of the last line kept when
    /// [`max_lines`](Self::max_lines) cuts text, or when a line is wider than
    /// [`width`](Self::width) and [`white_space`](Self::white_space) does not
    /// wrap.
    pub ellipsis: Option<String>,
    /// Whether lines wrap at `width`, and what happens to the spaces at their
    /// end (CSS `white-space`). Without wrapping, each paragraph is one line,
    /// cut with the ellipsis if it is too wide (`text-overflow: ellipsis`).
    /// This and the next two are for all of the text whose
    /// [`Style`](crate::Style) does not set its own.
    pub white_space: WhiteSpace,
    /// Where lines may break between letters (CSS `word-break`).
    pub word_break: WordBreak,
    /// Whether a word that is wider than the line on its own may break
    /// inside (CSS `overflow-wrap`). [`new`](Self::new) sets
    /// [`OverflowWrap::Anywhere`]; CSS starts from `normal`.
    pub overflow_wrap: OverflowWrap,
    /// Distance between tab stops, in spaces of the first font.
    pub tab_size: f32,
    /// Space before the first line of the text, on the side of its
    /// paragraph's start (CSS `text-indent`). The line has that much less
    /// room; negative lets it start outside. Lines after a hard break are
    /// not indented.
    pub indent: f32,
    /// Whether the vertical metrics of the fonts are whole units of the size,
    /// so whole pixels for a size in pixels, as in Chrome. CSS neither asks
    /// for that nor forbids it. If so, each font's ascent, descent and line
    /// gap is rounded on its own, and the space that the line height leaves
    /// above the text is rounded down; the rest of it is below. The height of
    /// a line is not rounded where [`line_height`](Self::line_height) sets it.
    /// [`WholePixelMetrics`](crate::WholePixelMetrics) gives the same numbers.
    pub whole_pixels: bool,
    /// The most steps one call may take, so that no input can keep a caller
    /// waiting: a call that needs more is
    /// [`Error::TooMuchWork`](crate::Error::TooMuchWork). It is for each call of
    /// [`layout`](crate::layout), [`layout_spans`](crate::layout_spans),
    /// [`Paragraph::new`](crate::Paragraph::new),
    /// [`Paragraph::line`](crate::Paragraph::line) and the content widths, on
    /// its own.
    ///
    /// A step is about one byte of text, or one piece of an inline box on a
    /// line, each time it is looked at. Ordinary text takes two to four steps a
    /// byte. The same input always takes the same steps, on any machine, but
    /// another version may count them differently. What can need far more is
    /// many boxes inside each other around many lines, as each line has a
    /// piece of every box.
    ///
    /// The default, [`DEFAULT_MAX_WORK`](Self::DEFAULT_MAX_WORK), is at most a
    /// few seconds of work, and over three times what the longest text that
    /// [`ShapeOptions::max_len`] allows by default needs. Raise it together
    /// with that. A caller that must answer sooner sets it lower.
    pub max_work: u64,
}

impl LayoutOptions {
    /// The default of [`max_work`](Self::max_work).
    pub const DEFAULT_MAX_WORK: u64 = 1 << 24;

    pub(crate) fn work(&self) -> Work {
        Work::new(self.max_work)
    }

    /// Layout at `size` with no width limit, start alignment and normal line
    /// height.
    pub fn new(size: f32) -> Self {
        Self {
            shape: ShapeOptions::new(size),
            width: None,
            align: Align::Start,
            align_last: None,
            line_height: LineHeight::Normal,
            max_lines: None,
            ellipsis: None,
            white_space: WhiteSpace::Normal,
            word_break: WordBreak::Normal,
            overflow_wrap: OverflowWrap::Anywhere,
            tab_size: 8.0,
            indent: 0.0,
            whole_pixels: false,
            max_work: Self::DEFAULT_MAX_WORK,
        }
    }

    /// Wraps at `width`.
    #[must_use]
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Sets the alignment.
    #[must_use]
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// Sets the alignment of the last line and of lines before a hard break.
    #[must_use]
    pub fn align_last(mut self, align: Align) -> Self {
        self.align_last = Some(align);
        self
    }

    /// Sets the line height.
    #[must_use]
    pub fn line_height(mut self, line_height: LineHeight) -> Self {
        self.line_height = line_height;
        self
    }

    /// Keeps at most `lines` lines, ending the last with `ellipsis` when
    /// text is cut.
    #[must_use]
    pub fn max_lines(mut self, lines: usize, ellipsis: impl Into<String>) -> Self {
        self.max_lines = Some(lines);
        self.ellipsis = Some(ellipsis.into());
        self
    }

    /// Turns wrapping off ([`WhiteSpace::NoWrap`]): one line per paragraph,
    /// cut with `ellipsis` if wider than the width.
    #[must_use]
    pub fn no_wrap(mut self, ellipsis: impl Into<String>) -> Self {
        self.white_space = WhiteSpace::NoWrap;
        self.ellipsis = Some(ellipsis.into());
        self
    }

    /// Sets whether lines wrap and what happens to the spaces at their end.
    #[must_use]
    pub fn white_space(mut self, white_space: WhiteSpace) -> Self {
        self.white_space = white_space;
        self
    }

    /// Sets the first line's indent.
    #[must_use]
    pub fn indent(mut self, indent: f32) -> Self {
        self.indent = indent;
        self
    }

    /// Sets whether the fonts' vertical metrics are whole pixels.
    #[must_use]
    pub fn whole_pixels(mut self, whole_pixels: bool) -> Self {
        self.whole_pixels = whole_pixels;
        self
    }

    /// Sets the most steps one call may take.
    #[must_use]
    pub fn max_work(mut self, steps: u64) -> Self {
        self.max_work = steps;
        self
    }

    /// Sets where lines may break between letters.
    #[must_use]
    pub fn word_break(mut self, word_break: WordBreak) -> Self {
        self.word_break = word_break;
        self
    }

    /// Sets whether a word wider than the line may break inside.
    #[must_use]
    pub fn overflow_wrap(mut self, overflow_wrap: OverflowWrap) -> Self {
        self.overflow_wrap = overflow_wrap;
        self
    }

    /// Sets the shaping options (size, features, direction, language).
    #[must_use]
    pub fn shape(mut self, shape: ShapeOptions) -> Self {
        self.shape = shape;
        self
    }
}
