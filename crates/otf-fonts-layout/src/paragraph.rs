//! Paragraphs prepared once and laid out one line at a time (D40).

use core::cell::{LazyCell, RefCell};
use core::fmt;
use core::ops::Range;

use icu_segmenter::GraphemeClusterSegmenter;
use otf_fonts_core::GlyphId;
use otf_fonts_shape::{
    BidiParagraphs, Direction, Glyph, GlyphRun, Segment, ShapedParagraph, ShapedPieces, shape_text,
};

use crate::boxes::{Boxes, InlineBox, Ordered};
use crate::breaks::{
    Break, Rules, break_opportunities, breaks_after_spaces, is_hard_break, is_space,
};
use crate::held::Held;
use crate::layout::{
    Fonts, Layout, Line, LineRun, Plan, RunKind, align_line, letter_space, place_line,
    spaced_advances, word_space,
};
use crate::spans::{self, Atom, OBJECT_REPLACEMENT, Prepared, Span, Style};
use crate::trailing::{Inserted, Trailing};
use crate::work::Work;
use crate::wrapping::{Wrapping, Wrappings};
use crate::{Align, Error, LayoutOptions, LineHeight, OverflowWrap, WhiteSpace};

/// Slack when comparing widths, so rounding never pushes a fitting word to
/// the next line.
pub(crate) const EPSILON: f32 = 1e-3;

/// A paragraph (or several, split at hard breaks) prepared to be laid out one
/// line at a time, each in a width of its own: text beside a float, in
/// columns or in a shape.
///
/// [`new`](Self::new) does what does not depend on the width, once: bidi
/// levels, break opportunities, shaping and measuring. [`line`](Self::line)
/// then gives the line that starts at a byte of the text, and where the next
/// one starts. It changes nothing, so a line can be tried in one width and
/// again in another, and lines can be taken in any order and from several
/// threads at once.
///
/// A line costs the same in a paragraph of any length. Its glyphs come from
/// the paragraph's; it is shaped again only if it starts or ends where a
/// break changes how text shapes (joined Arabic, a ligature, kerning).
///
/// It borrows the text and the fonts. To store one, call
/// [`into_owned`](Self::into_owned).
///
/// ```
/// # fn beside_a_float(
/// #     stack: &[otf_fonts_shape::Shaper],
/// #     text: &str,
/// #     room_at: impl Fn(f32, f32) -> (f32, f32),
/// # ) -> Result<(), otf_fonts_layout::Error> {
/// use otf_fonts_layout::{LayoutOptions, LineOptions, Paragraph, Span, Style};
///
/// let base = Style::new(stack, 16.0);
/// let spans = [Span::text(0..text.len(), base)];
/// let paragraph = Paragraph::new(text, &base, &spans, &[], &LayoutOptions::new(16.0))?;
///
/// let (mut at, mut top) = (0, 0.0);
/// // `room_at` gives the left edge and width free of floats from one height
/// // to another.
/// let mut room = room_at(top, top);
/// while let Some(laid) = paragraph.line(at, &LineOptions::new(room.1).at(room.0, top))? {
///     let beside = room_at(top, top + laid.line.height);
///     if beside.1 < room.1 {
///         // Less room over the line's height: try it again.
///         room = beside;
///         continue;
///     }
///     // Draw laid.line.
///     at = laid.next;
///     top += laid.line.height;
///     room = room_at(top, top);
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
pub struct Paragraph<'a> {
    text: Held<'a, str>,
    options: LayoutOptions,
    bidi: BidiParagraphs,
    boxes: Boxes,
    prep: Prepared<'a>,
    fonts: Fonts,
    /// Every paragraph of the text, in order.
    parts: Vec<Part>,
    measure: Measure,
    wrapping: Wrappings,
    trailing: Trailing,
    inserted: Inserted,
    breaks: Vec<Break>,
    graphemes: Vec<usize>,
}

/// One paragraph of the text, up to a hard break.
#[derive(Clone, Debug)]
struct Part {
    range: Range<usize>,
    direction: Direction,
    shaped: ShapedParagraph,
    /// Where its widths start in [`Paragraph::measure`].
    measure: usize,
}

/// Where and how to lay out one line of a [`Paragraph`].
#[derive(Copy, Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct LineOptions {
    /// The width of the line: where it wraps, and what it is aligned and
    /// justified in. `None` wraps only at hard breaks, and aligns nothing.
    pub width: Option<f32>,
    /// Where the width starts: the left edge, from the left edge of the
    /// block the text is in. In left-to-right text, tab stops are counted
    /// from the block's edge.
    pub x: f32,
    /// The top of the line.
    pub top: f32,
    /// This is the last line there is room for: if text follows it, the line
    /// is cut and ends with [`LayoutOptions::ellipsis`], if one is set.
    pub last: bool,
}

impl LineOptions {
    /// A line `width` wide, at the origin.
    pub fn new(width: f32) -> Self {
        Self {
            width: Some(width),
            ..Self::default()
        }
    }

    /// Sets the left edge and the top.
    #[must_use]
    pub fn at(mut self, x: f32, top: f32) -> Self {
        self.x = x;
        self.top = top;
        self
    }

    /// Sets whether this is the last line there is room for.
    #[must_use]
    pub fn last(mut self, last: bool) -> Self {
        self.last = last;
        self
    }

    fn validate(&self) -> Result<(), Error> {
        if let Some(w) = self.width
            && !(w.is_finite() && w >= 0.0)
        {
            return Err(Error::InvalidWidth(w));
        }
        match [self.x, self.top].into_iter().find(|v| !v.is_finite()) {
            Some(v) => Err(Error::InvalidSpacing(v)),
            None => Ok(()),
        }
    }
}

/// A line of a [`Paragraph`], from [`Paragraph::line`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct LineLayout {
    /// The line, placed.
    pub line: Line,
    /// Where the next line starts: the end of the line's
    /// [`range`](Line::range), and of the text after the last line.
    pub next: usize,
    /// Text was cut: it follows the [`last`](LineOptions::last) line, or the
    /// line is too wide without wrapping.
    pub truncated: bool,
    /// Byte ranges of the line's text no font covers; drawn as `.notdef`.
    pub missing: Vec<Range<usize>>,
}

impl fmt::Debug for Paragraph<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Paragraph")
            .field("text", &&*self.text)
            .field("spans", &self.prep.spans)
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}

impl<'a> Paragraph<'a> {
    /// Prepares `text`. The arguments are those of
    /// [`layout_spans`](crate::layout_spans), with the same rules and errors.
    /// The spans and boxes are copied; the text and what the styles refer to
    /// (fonts, features, languages) are borrowed.
    ///
    /// `options.width` and `options.max_lines` are not used by
    /// [`line`](Self::line), which has [`LineOptions`] for both.
    pub fn new(
        text: &'a str,
        base: &Style<'a>,
        spans: &[Span<'a>],
        boxes: &[InlineBox],
        options: &LayoutOptions,
    ) -> Result<Self, Error> {
        Self::prepare(text, base, spans, boxes, options, &options.work())
    }

    pub(crate) fn prepare(
        text: &'a str,
        base: &Style<'a>,
        spans: &[Span<'a>],
        boxes: &[InlineBox],
        options: &LayoutOptions,
        work: &Work,
    ) -> Result<Self, Error> {
        validate(options)?;
        if text.len() > options.shape.max_len {
            return Err(otf_fonts_shape::Error::TooLong {
                len: text.len(),
                max: options.shape.max_len,
            }
            .into());
        }
        work.spend(text.len())?;
        work.spend(spans.len())?;
        work.spend(boxes.len())?;
        spans::validate(text, base, spans)?;
        let wrapping = Wrappings::new(base, spans, options);
        let bidi = BidiParagraphs::new(text, options.shape.direction);
        let inserted = Inserted::new(text, spans);
        let mut boxes = Boxes::new(
            text,
            boxes,
            |pos| wrapping.at(pos).white_space,
            |pos| Direction::from_level(bidi.paragraph_level(pos)),
            &inserted,
        )?;
        let mut prep = Prepared::new(base, spans.to_vec(), &boxes, options);
        let mut shaped = shape_parts(&prep, &boxes, text, &bidi, &wrapping)?;
        if !shaped.joined.is_empty() {
            // A box starts or ends inside a ligature: shape that apart, so
            // that each box holds exactly its own glyphs.
            work.spend(text.len())?;
            boxes.stop_shaping_at(&shaped.joined);
            prep = Prepared::new(base, prep.spans, &boxes, options);
            shaped = shape_parts(&prep, &boxes, text, &bidi, &wrapping)?;
            if !shaped.joined.is_empty() {
                // Shaping apart joined others; no box is shaped across then.
                work.spend(text.len())?;
                let all = boxes.apart.clone();
                boxes.stop_shaping_at(&all);
                prep = Prepared::new(base, prep.spans, &boxes, options);
                shaped = shape_parts(&prep, &boxes, text, &bidi, &wrapping)?;
            }
        }
        let Shaped { parts, measure, .. } = shaped;
        let mut breaks = opportunities(text, &prep, &wrapping);
        // Bidi ends paragraphs at a few control characters that UAX #14 does
        // not break after.
        breaks.extend(parts.iter().map(|part| Break {
            pos: part.range.end,
            mandatory: true,
        }));
        if wrapping
            .all()
            .any(|w| w.white_space == WhiteSpace::BreakSpaces)
        {
            let applies = |pos| wrapping.at(pos).white_space == WhiteSpace::BreakSpaces;
            breaks.extend(breaks_after_spaces(text, applies, &inserted));
        }
        // UAX #14 breaks between a space and a control. If the spaces go on
        // after one that the caller inserted, or the line ends, there is no place
        // to break between.
        breaks.retain(|b| {
            let past = inserted.past(b.pos);
            if b.mandatory || past == b.pos {
                return true;
            }
            let before = b.pos.saturating_sub(1);
            let each = wrapping.at(before).white_space == WhiteSpace::BreakSpaces;
            let spaced = (text.get(..b.pos)).is_some_and(|t| t.ends_with(is_space));
            let goes_on = |c| is_hard_break(c) || (is_space(c) && !each);
            let next = text.get(past..).and_then(|t| t.chars().next());
            !(spaced && next.is_none_or(goes_on))
        });
        breaks.sort_by_key(|b| (b.pos, !b.mandatory));
        breaks.dedup_by_key(|b| b.pos);
        breaks.retain(|b| b.mandatory || wrapping.wraps_at(text, b.pos, &prep, &boxes));
        Ok(Self {
            text: Held::Borrowed(text),
            fonts: Fonts::new(text, &prep, options.tab_size)?,
            options: options.clone(),
            bidi,
            boxes,
            prep,
            parts,
            measure,
            trailing: Trailing::new(text, |pos| wrapping.at(pos).white_space, &inserted),
            inserted,
            wrapping,
            breaks,
            graphemes: GraphemeClusterSegmenter::new().segment_str(text).collect(),
        })
    }

    /// The text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The same paragraph without borrows, to keep: with a copy of the text and
    /// with the fonts, which are shared, not copied.
    ///
    /// A paragraph from [`new`](Self::new) borrows the text and the font stacks,
    /// which is all that a paragraph used at once needs. Call this for one that
    /// is stored, as from one frame to the next in a user interface: a change of
    /// width then costs only the lines. It gives the same lines, and costs
    /// about as much as copying the text and what was given for the spans,
    /// next to nothing beside preparing it.
    ///
    /// ```
    /// use otf_fonts_layout::{Error, LayoutOptions, Paragraph, Span, Style};
    /// use otf_fonts_shape::Shaper;
    ///
    /// struct Label {
    ///     paragraph: Paragraph<'static>,
    /// }
    ///
    /// fn label(text: &str, stack: &[Shaper]) -> Result<Label, Error> {
    ///     let base = Style::new(stack, 16.0);
    ///     let spans = [Span::text(0..text.len(), base)];
    ///     let paragraph = Paragraph::new(text, &base, &spans, &[], &LayoutOptions::new(16.0))?;
    ///     Ok(Label { paragraph: paragraph.into_owned() })
    /// }
    /// ```
    ///
    /// To share one between threads or owners, put it in an [`Arc`]: a clone
    /// copies the glyphs too.
    ///
    /// [`Arc`]: std::sync::Arc
    pub fn into_owned(self) -> Paragraph<'static> {
        Paragraph {
            text: Held::Shared(match self.text {
                Held::Borrowed(text) => text.into(),
                Held::Shared(text) => text,
            }),
            options: self.options,
            bidi: self.bidi,
            boxes: self.boxes,
            prep: self.prep.into_owned(),
            fonts: self.fonts,
            parts: self.parts,
            measure: self.measure,
            wrapping: self.wrapping,
            trailing: self.trailing,
            inserted: self.inserted,
            breaks: self.breaks,
            graphemes: self.graphemes,
        }
    }

    /// Lays out the line that starts at byte `at`: 0, or the
    /// [`next`](LineLayout::next) of the line before. `None` at the end of
    /// the text.
    ///
    /// The line is what [`layout_spans`](crate::layout_spans) gives for it
    /// in that width: broken, reordered, aligned and justified on its own,
    /// as tall as its own content, with the pieces of the inline boxes on
    /// it. [`LayoutOptions::indent`] applies at byte 0. A width too narrow
    /// for the first word breaks it between grapheme clusters, or lets it
    /// overflow, by [`LayoutOptions::overflow_wrap`]; a line always takes
    /// some text.
    ///
    /// Text that is empty or ends in a hard break has one line more if an empty
    /// box with edges comes after it, as a browser gives it. It starts at the
    /// end of the text, and its `next` is one past that, where there is no
    /// line.
    ///
    /// `at` can be any other byte that starts a character, as to go on from
    /// a place kept from another width.
    pub fn line(&self, at: usize, options: &LineOptions) -> Result<Option<LineLayout>, Error> {
        options.validate()?;
        let Some(mut laid) = self.compose(at, options, Purpose::Line, &self.options.work())? else {
            return Ok(None);
        };
        let width = options.width.unwrap_or(laid.line.width + self.indent(at));
        self.align(&mut laid.line, width, options.x);
        Ok(Some(laid))
    }

    /// The smallest width that holds the text (CSS's min-content size): the
    /// width of its widest piece that no line break divides, as set on a line
    /// of its own, with the edges of the inline boxes that are on that line
    /// and, for the first, the indent.
    ///
    /// Where lines may break is as [`LayoutOptions`] says: by `word_break`,
    /// and with [`OverflowWrap::Anywhere`] between any two grapheme clusters,
    /// so that the widest cluster decides. [`OverflowWrap::BreakWord`] does
    /// not count here, as in CSS. This is the furthest the text reaches when
    /// it is laid out at width 0 with no limit on lines, for `BreakWord` with
    /// [`OverflowWrap::Normal`] in its place. That is the width of that block,
    /// but where something of negative width takes a line back: objects of 50
    /// and -60 reach 50. Each object counts on a line of its own. Where
    /// [`white_space`](LayoutOptions::white_space) does not wrap there are
    /// only hard breaks, and it is
    /// [`max_content_width`](Self::max_content_width). Spaces that hang do not
    /// count.
    ///
    /// This measures every piece, so keep the result.
    pub fn min_content_width(&self) -> Result<f32, Error> {
        self.widest_line(Some(0.0), Purpose::MinContent)
    }

    /// The width of the text without wrapping (CSS's max-content size): of
    /// its widest line between hard breaks, with the edges of inline boxes
    /// and, for the first, the indent. It is the width of the block laid out
    /// without a width, with no limit on lines. Spaces at the end of a line
    /// count unless [`white_space`](LayoutOptions::white_space) removes them.
    ///
    /// It is no less than [`min_content_width`](Self::min_content_width), which
    /// is more than the line where something of negative width, or a negative
    /// indent, takes the line back: 50 for an object of 50 and one of -20, as
    /// in Chrome, though their line is 30.
    ///
    /// This measures every line, so keep the result.
    pub fn max_content_width(&self) -> Result<f32, Error> {
        let line = self.widest_line(None, Purpose::MaxContent)?;
        if !self.goes_back() {
            return Ok(line);
        }
        Ok(line.max(self.min_content_width()?))
    }

    /// Whether anything can make a line less wide than a piece of it.
    fn goes_back(&self) -> bool {
        let spaced = |s: &Style<'_>| s.letter_spacing < 0.0 || s.word_spacing < 0.0;
        let of_span = |s: &Span<'_>| match &s.kind {
            crate::SpanKind::Text(style) => spaced(style),
            crate::SpanKind::Atom(atom) => atom.width < 0.0,
        };
        let of_box = |b: &Ordered| b.inline.start.width() < 0.0 || b.inline.end.width() < 0.0;
        self.options.indent < 0.0
            || self.prep.spans.iter().any(of_span)
            || self.boxes.order.iter().any(of_box)
    }

    /// Whether a word too wide for its line can break before the character at
    /// `pos`, the start of a grapheme cluster.
    fn breaks_word_at(&self, pos: usize, purpose: Purpose) -> bool {
        let allows = |w: OverflowWrap| match w {
            OverflowWrap::Normal => false,
            OverflowWrap::Anywhere => true,
            // Its breaks do not count in the smallest width (CSS Text 3 §5.5).
            OverflowWrap::BreakWord => purpose != Purpose::MinContent,
        };
        // Clusters have no break inside, so any byte before is in the text
        // before.
        allows(self.wrapping.at(pos - 1).overflow_wrap)
            && (self.wrapping).wraps_at(&self.text, pos, &self.prep, &self.boxes)
    }

    /// The width of the block with every line in `width`, as
    /// [`Layout::width`], or how far it reaches for the smallest width.
    fn widest_line(&self, width: Option<f32>, purpose: Purpose) -> Result<f32, Error> {
        let options = LineOptions {
            width,
            ..LineOptions::default()
        };
        let work = &self.options.work();
        let pieces = &RefCell::new(ShapedPieces::new());
        let (mut at, mut widest) = (0, 0.0f32);
        while let Some(laid) = self.line_size(at, &options, purpose, pieces, work)? {
            widest = widest.max(laid.width + self.indent(at));
            if purpose == Purpose::MinContent
                && let Some(first) = self.first_piece(at, laid.next, &options, pieces, work)?
            {
                widest = widest.max(first + self.indent(at));
            }
            at = laid.next;
        }
        Ok(widest)
    }

    /// The size of the line [`compose`](Self::compose) gives, which is much
    /// cheaper to know than the line.
    fn line_size<'p>(
        &'p self,
        at: usize,
        options: &LineOptions,
        purpose: Purpose,
        pieces: &RefCell<ShapedPieces<'p>>,
        work: &Work,
    ) -> Result<Option<Size>, Error> {
        if at >= self.text.len() {
            let laid = self.compose(at, options, purpose, work)?;
            return Ok(laid.map(|laid| Size {
                natural: laid.line.width,
                width: laid.line.width,
                next: laid.next,
            }));
        }
        let part = self.parts.partition_point(|p| p.range.end <= at);
        let Some(part) = self.parts.get(part) else {
            return Ok(None);
        };
        let size = |end| self.size(part, at..end, self.shown(at, end), options, pieces, work);
        self.fill(part, at, options, purpose, work, size).map(Some)
    }

    /// The width of the line `at..end` up to its first place to break, if it
    /// goes on after that. At width 0 it does so only where it gets no wider, so
    /// this is as far as it reaches.
    fn first_piece<'p>(
        &'p self,
        at: usize,
        end: usize,
        options: &LineOptions,
        pieces: &RefCell<ShapedPieces<'p>>,
        work: &Work,
    ) -> Result<Option<f32>, Error> {
        let start = self.content_start(at);
        let first = self.breaks.partition_point(|b| b.pos <= start);
        let first = self.breaks.get(first).map(|b| b.pos).filter(|&p| p < end);
        let part = self.parts.partition_point(|p| p.range.end <= at);
        let (Some(first), Some(part)) = (first, self.parts.get(part)) else {
            return Ok(None);
        };
        let shown = self.shown(at, first);
        let size = self.size(part, at..first, shown, options, pieces, work)?;
        Ok(Some(size.width))
    }

    /// Whether an object is right before or after `pos`, but for spaces.
    fn by_object(&self, pos: usize) -> bool {
        let after = self.text.get(pos..).unwrap_or_default();
        let before = self.text.get(..self.trailing.trimmed_end(pos));
        after.starts_with(OBJECT_REPLACEMENT)
            || before.is_some_and(|t| t.ends_with(OBJECT_REPLACEMENT))
    }

    /// Every line, in the width and the most lines of the options.
    pub(crate) fn layout(&self, work: &Work) -> Result<Layout, Error> {
        let max = self.options.max_lines.unwrap_or(usize::MAX);
        let mut options = LineOptions {
            width: self.options.width,
            ..LineOptions::default()
        };
        let mut out = Layout {
            lines: Vec::new(),
            width: 0.0,
            height: 0.0,
            truncated: max == 0 && self.goes_on(0),
            missing: Vec::new(),
        };
        let mut at = 0;
        while out.lines.len() < max {
            options.last = out.lines.len() + 1 == max;
            options.top = out.height;
            let Some(laid) = self.compose(at, &options, Purpose::Line, work)? else {
                break;
            };
            out.width = out.width.max(laid.line.width + self.indent(at));
            out.height += laid.line.height;
            out.truncated |= laid.truncated;
            out.missing.extend(laid.missing);
            out.lines.push(laid.line);
            at = laid.next;
        }
        // Alignment needs the block width when there is no fixed width.
        let width = options.width.unwrap_or(out.width);
        for line in &mut out.lines {
            self.align(line, width, 0.0);
        }
        Ok(out)
    }

    /// The indent of the line that starts at `at`.
    fn indent(&self, at: usize) -> f32 {
        if at == 0 { self.options.indent } else { 0.0 }
    }

    /// Aligns a line in `width`, less its indent, from `x`.
    fn align(&self, line: &mut Line, width: f32, x: f32) {
        let indent = self.indent(line.range.start);
        let left = match line.direction {
            Direction::LeftToRight => x + indent,
            Direction::RightToLeft => x,
        };
        let align = self.align_of(line.range.end);
        align_line(line, align, width - indent, left);
    }

    /// The alignment of a line that ends at `end`: the last line and one before a
    /// hard break have their own (CSS Text 3 §6.3).
    fn align_of(&self, end: usize) -> Align {
        let last = self.ends_lines(end);
        match (self.options.align_last, self.options.align) {
            (Some(align), _) if last => align,
            (None, Align::Justify) if last => Align::Start,
            (_, align) => align,
        }
    }

    /// The text ends at `end`, or there is a hard break before it.
    fn ends_lines(&self, end: usize) -> bool {
        let before = self.text.get(..end).unwrap_or_default();
        end >= self.text.len()
            || before.ends_with(is_hard_break)
            // Bidi ends paragraphs at some more characters.
            || self.parts.binary_search_by_key(&end, |p| p.range.end).is_ok()
    }

    /// The line that starts at `at`, not aligned yet. One that is only to size
    /// the block is never cut.
    fn compose(
        &self,
        at: usize,
        options: &LineOptions,
        purpose: Purpose,
        work: &Work,
    ) -> Result<Option<LineLayout>, Error> {
        let text = &*self.text;
        // A line after the text has only empty boxes. The next is past it.
        if self.boxes.line_after_text && at >= text.len() {
            return match at - text.len() {
                0 => Ok(Some(self.set_after_text(options, work)?)),
                1 => Ok(None),
                _ => Err(Error::InvalidPosition(at)),
            };
        }
        if !text.is_char_boundary(at) {
            return Err(Error::InvalidPosition(at));
        }
        let part = self.parts.partition_point(|p| p.range.end <= at);
        let Some(part) = self.parts.get(part) else {
            return Ok(None);
        };
        let set = |end: usize| {
            let cut = options.last && self.goes_on(end);
            let shown = self.shown(at, end);
            self.set(part, at..end, shown, Vec::new(), cut, options, work)
        };
        let mut set = self.fill(part, at, options, purpose, work, set)?;
        let room = self.room(at, options);
        // Cut as the last line, or by the width without wrapping.
        let end = set.laid.next;
        if (options.last && self.goes_on(end))
            || (purpose == Purpose::Line
                && !self.wrapping.paragraph.white_space.wraps()
                && room.is_some_and(|room| !set.fits(room)))
        {
            set = self.cut(part, at, end, options, work)?;
        }
        Ok(Some(set.laid))
    }

    /// There are lines after one that ends at `end`.
    fn goes_on(&self, end: usize) -> bool {
        end < self.text.len() || self.boxes.line_after_text
    }

    /// The width there is for the text of the line that starts at `at`.
    fn room(&self, at: usize, options: &LineOptions) -> Option<f32> {
        options.width.map(|w| w - self.indent(at))
    }

    /// The line from `at` with as much text as there is room for: up to the
    /// last break opportunity that fits, else a part of the first word if it
    /// may break, else that word, with what follows if that brings the line back
    /// into its width.
    ///
    /// The widths of the text in the whole paragraph say what may fit. A line
    /// can be wider than that, where cutting the text undoes its kerning or
    /// changes its shapes, so the line as it is drawn decides. `set` gives that,
    /// or its size, for where it ends.
    fn fill<T: Fitted>(
        &self,
        part: &Part,
        at: usize,
        options: &LineOptions,
        purpose: Purpose,
        work: &Work,
        set: impl Fn(usize) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let max = self.room(at, options);
        let start = self.content_start(at);
        // The width of the line up to `end`.
        let measure = |end: usize| self.measure(part, &(at..end), start..self.shown(at, end).fixed);
        let may_fit = |end: usize| max.is_none_or(|max| measure(end) <= max + EPSILON);

        let first_place = self.breaks.partition_point(|b| b.pos <= start);
        let places = self.breaks.get(first_place..).unwrap_or_default();
        let mut count = 0;
        for b in places {
            if !may_fit(b.pos) {
                break;
            }
            count += 1;
            if b.mandatory || (purpose == Purpose::MinContent && self.by_object(b.pos)) {
                break;
            }
        }
        work.spend(count)?;
        let places = places.get(..count.max(1)).unwrap_or_default();
        let word = places.first().map_or(part.range.end, |b| b.pos);
        let Some(max) = max else {
            return set(places.last().map_or(part.range.end, |b| b.pos));
        };
        // Between grapheme clusters, for a word too wide on its own.
        let first_inside = LazyCell::new(|| self.graphemes.partition_point(|&g| g <= start));
        let inside = || {
            let first = *first_inside;
            let inside = self.graphemes.get(first..).unwrap_or_default().iter();
            inside
                .copied()
                .take_while(|&g| g < word)
                .filter(|&g| self.breaks_word_at(g, purpose))
        };
        let before_box = self.before_box(at, word);
        // What makes the line narrower after a word that is too wide, as
        // negative margins do, can bring it back.
        let brought_back = || -> Result<Option<T>, Error> {
            if purpose == Purpose::MinContent && self.by_object(word) {
                return Ok(None);
            }
            let places = self.breaks.get(first_place..).unwrap_or_default();
            let width = |b: &Break| measure(b.pos);
            let narrower = places
                .windows(2)
                .take_while(|two| match two {
                    [a, b] => !a.mandatory && !may_fit(a.pos) && width(b) < width(a),
                    _ => false,
                })
                .count();
            work.spend(narrower)?;
            let rest = places.get(narrower..).unwrap_or_default();
            if narrower == 0 || rest.first().is_none_or(|b| !may_fit(b.pos)) {
                return Ok(None);
            }
            let mut ended = false;
            let fitting = rest
                .iter()
                .take_while(|b| {
                    let fits = !ended && may_fit(b.pos);
                    ended |= b.mandatory;
                    fits
                })
                .count();
            longest(
                rest.get(..fitting).unwrap_or_default(),
                |b| b.pos,
                max,
                &set,
            )
        };
        let others = count > 1 || before_box.is_some();
        let Some(first) = inside().next().or(others.then_some(word)) else {
            return brought_back()?.map_or_else(|| set(word), Ok);
        };
        let pieces = places.get(..count).unwrap_or_default();
        if let Some(line) = longest(pieces, |b| b.pos, max, &set)? {
            return Ok(line);
        }
        // Without the start edge of a box at the space after the word.
        if let Some(end) = before_box {
            let line = set(end)?;
            if line.fits(max) {
                return Ok(line);
            }
        }
        if first == word {
            return brought_back()?.map_or_else(|| set(word), Ok);
        }
        // Keep at least one cluster per line.
        let pieces: Vec<usize> = inside().take_while(|&g| may_fit(g)).collect();
        work.spend(pieces.len())?;
        let line = longest(&pieces, |&g| g, max, &set)?;
        let cut = match &line {
            Some(line) => line.next(),
            // A blank line, too narrow for the edges on it, takes all of the
            // spaces there.
            None if first < word && self.shown(at, first).fixed == at => {
                let blank = |&g: &usize| self.shown(at, g).fixed == at;
                inside().take_while(blank).last().unwrap_or(first)
            }
            None => first,
        };
        // With only spaces left before the break, they hang on this line
        // rather than make a line of their own.
        if self.shown(cut, word).fixed == cut {
            return set(word);
        }
        line.map_or_else(|| set(cut), Ok)
    }

    /// Where the text shown on the line that starts at `at` starts. That is
    /// after the spaces there if the line before ended before them, for a box
    /// that starts with them and whose edge had no room.
    fn content_start(&self, at: usize) -> usize {
        let rest = self.text.get(at..).unwrap_or_default();
        if !rest.starts_with(is_space) {
            return at;
        }
        self.starts_after_spaces(at, self.after_spaces(at))
    }

    /// The first character from `at` on that is not a space that a line
    /// removes, and where it is.
    fn after_spaces(&self, at: usize) -> Option<(usize, char)> {
        let removed = |i: usize| {
            use WhiteSpace::{Normal, PreLine};
            matches!(self.wrapping.at(i).white_space, Normal | PreLine)
        };
        let rest = self.text.get(at..)?.char_indices();
        let mut rest = rest.map(|(i, c)| (at + i, c));
        rest.find(|&(i, c)| {
            // Controls that the caller inserted are as if not there.
            let control = self.inserted.past(i) > i;
            !control && !(is_space(c) && removed(i))
        })
    }

    /// [`content_start`](Self::content_start) where `goes_on` is what
    /// [`after_spaces`](Self::after_spaces) gives.
    fn starts_after_spaces(&self, at: usize, goes_on: Option<(usize, char)>) -> usize {
        let before = self.text.get(..at).unwrap_or_default();
        if before.is_empty() || before.ends_with(is_hard_break) {
            return at;
        }
        match goes_on {
            Some((i, c)) if i > at && !is_hard_break(c) && self.boxes.edge_before(at, i) => i,
            _ => at,
        }
    }

    /// Where a line from `at` can end before the spaces that end the word up to
    /// `word`: at a box that starts there with an edge.
    fn before_box(&self, at: usize, word: usize) -> Option<usize> {
        let spaces = self.shown(at, word).fixed.max(at + 1)..word;
        // Where the text goes on after the spaces is the same for all before it.
        let mut goes_on = (0, None);
        self.boxes.starts_in(spaces).find(|&p| {
            if goes_on.0 <= p {
                let next = self.after_spaces(p);
                goes_on = (next.map_or(usize::MAX, |n| n.0), next);
            }
            self.starts_after_spaces(p, goes_on.1) > p
        })
    }

    /// What a line over `at..end` shows of the spaces and the break at its end
    /// (CSS Text 3 §4.1.3).
    fn shown(&self, at: usize, end: usize) -> Shown {
        let text = self.text.get(at..end).unwrap_or_default();
        let mut fixed = self.trailing.start(&self.text, end).max(at);
        let mut hangs_to = self.trailing.last_hanging(fixed..end);
        if hangs_to.is_some() {
            // With padding after them, spaces are kept.
            let solid = self.boxes.last_solid(end);
            let kept = solid.and_then(|p| self.trailing.last_hanging(fixed..p));
            fixed = kept.unwrap_or(fixed);
            hangs_to = hangs_to.filter(|&h| h > fixed);
        }
        // The end of the text is a forced break.
        let forced = end == self.text.len() || text.ends_with(is_hard_break);
        Shown {
            fixed,
            end: hangs_to.unwrap_or(fixed),
            wraps: !forced,
        }
    }

    /// The width of a line over `line` that shows the text `shown`, by the
    /// widths of the text in the whole paragraph.
    fn measure(&self, part: &Part, line: &Range<usize>, shown: Range<usize>) -> f32 {
        let edges = self.boxes.width_on(line);
        (self
            .measure
            .width(part, shown.start..shown.end.max(shown.start))
            + edges) as f32
    }

    /// The line `at..end` cut before its end, with the ellipsis.
    fn cut(
        &self,
        part: &Part,
        at: usize,
        end: usize,
        options: &LineOptions,
        work: &Work,
    ) -> Result<Set, Error> {
        let ellipsis = self.ellipsis(part.direction)?;
        let all = self.shown(at, end);
        let Some(room) = self.room(at, options).filter(|_| !ellipsis.is_empty()) else {
            return self.set(part, at..end, all, ellipsis, true, options, work);
        };
        let all = all.fixed;
        let set = |end_of_text: usize| {
            let (ellipsis, shown) = (ellipsis.clone(), Shown::to(end_of_text));
            self.set(part, at..end, shown, ellipsis, true, options, work)
        };
        let mark: f32 = ellipsis.iter().map(LineRun::width).sum();
        // The latest grapheme boundary the ellipsis fits after, without the
        // spaces before it.
        let start = self.content_start(at);
        let lo = self.graphemes.partition_point(|&g| g <= start);
        let hi = self.graphemes.partition_point(|&g| g <= all);
        let inside = self.graphemes.get(lo..hi).unwrap_or_default();
        work.spend(inside.len())?;
        let content_end = |g: &usize| self.trailing.visible_end(*g).max(at);
        let count = inside
            .iter()
            .rposition(|g| {
                let end = content_end(g);
                self.measure(part, &(at..end), start..end) <= room - mark + EPSILON
            })
            .map_or(0, |i| i + 1);
        let pieces = inside.get(..count).unwrap_or_default();
        longest(pieces, content_end, room, set)?.map_or_else(|| set(at), Ok)
    }

    /// The line over `range`, showing its text up to where `shown` says and
    /// then `ellipsis`; not aligned yet.
    #[allow(clippy::too_many_arguments)]
    fn set(
        &self,
        part: &Part,
        range: Range<usize>,
        shown: Shown,
        ellipsis: Vec<LineRun>,
        truncated: bool,
        options: &LineOptions,
        work: &Work,
    ) -> Result<Set, Error> {
        work.spend(range.len().max(1))?;
        self.set_counted(part, range, shown, ellipsis, truncated, options, work)
    }

    /// The size of the line [`set`](Self::set) gives for a range that is not
    /// cut, for as much work.
    fn size<'p>(
        &'p self,
        part: &Part,
        range: Range<usize>,
        shown: Shown,
        options: &LineOptions,
        pieces: &RefCell<ShapedPieces<'p>>,
        work: &Work,
    ) -> Result<Size, Error> {
        work.spend(range.len().max(1))?;
        let pieces = &mut pieces.borrow_mut();
        if let Some((size, boxes)) = self.size_in_place(part, &range, shown, options, pieces)? {
            work.spend(boxes)?;
            return Ok(size);
        }
        let set = self.set_counted(part, range, shown, Vec::new(), false, options, work)?;
        Ok(Size {
            natural: set.natural,
            width: set.laid.line.width,
            next: set.laid.next,
        })
    }

    /// [`size`](Self::size) from the glyphs of the paragraph, with how many boxes
    /// are on the line, if it has just one run of text in one style. This adds the same numbers in the same order as
    /// [`place_line`], as another order could round to another width.
    fn size_in_place<'p>(
        &'p self,
        part: &Part,
        range: &Range<usize>,
        shown: Shown,
        options: &LineOptions,
        pieces: &mut ShapedPieces<'p>,
    ) -> Result<Option<(Size, usize)>, Error> {
        let &Range { start: at, end } = range;
        let start = self.content_start(at);
        let content = start..shown.end.max(start);
        let on_line = self.boxes.on(range);
        let (level, glyphs) = match content.is_empty() {
            true if on_line.is_empty() => (0, [].as_slice()),
            true => return Ok(None),
            false => {
                let group = self.prep.group_index_at(content.start);
                let Some(group) = group.and_then(|i| self.prep.groups.get(i)) else {
                    return Ok(None);
                };
                let segment = Segment::new(group.range.clone(), &group.stack, &group.shape);
                let piece =
                    (part.shaped).piece(&self.text, &content, &self.bidi, &segment, pieces)?;
                let Some(piece) = piece else {
                    return Ok(None);
                };
                piece
            }
        };
        let text = self.text.get(content.clone()).unwrap_or_default();
        // How wide a tab is hangs on where it is.
        if text.contains('\t') || !self.boxes.cuts_in(&content).is_empty() {
            return Ok(None);
        }
        // A box without text on the line has a place of its own, and so does a
        // hard break in a box, if it is at another level than the text.
        let has_text =
            |b: &&Ordered| !b.inline.range.is_empty() && b.inline.range.start < content.end;
        let one_level = Direction::from_level(level) == part.direction && level < 2;
        if !on_line.iter().all(has_text) || !(on_line.is_empty() || one_level) {
            return Ok(None);
        }
        let span = self.prep.span_at(content.start);
        if !content.is_empty() && self.prep.span_at(content.end - 1) != span {
            return Ok(None);
        }
        let style = self.prep.spans.get(span).and_then(Span::style);
        let spacing = style.map_or((0.0, 0.0), |s| (s.letter_spacing, s.word_spacing));
        let advances = || spaced_advances(&self.text, glyphs, spacing);
        let widths = |b: &&Ordered| b.edge_widths_on(range, part.direction);
        // The end of the line from its start, as `place_line` walks along it.
        let walk = |from: f32| {
            let opened = on_line.iter().fold(from, |pen, b| pen + widths(b).0);
            let written = advances().fold(opened, |pen, (_, a)| pen + a);
            on_line
                .iter()
                .rev()
                .fold(written, |pen, b| pen + widths(b).1)
        };
        let room = self.room(at, options);
        let pen = walk(0.0);
        let hung = match room {
            Some(room) if shown.fixed < shown.end && (shown.wraps || pen > room) => {
                let hangs = |&(at, _): &(usize, f32)| at >= shown.fixed;
                let spaces: f32 = advances().filter(hangs).map(|(_, a)| a).sum();
                match shown.wraps {
                    true => spaces,
                    false => spaces.min(pen - room).max(0.0),
                }
            }
            _ => 0.0,
        };
        let natural = pen - hung;
        if self.align_of(end) == Align::Justify && room.is_some_and(|room| room > natural) {
            return Ok(None);
        }
        let left = match part.direction {
            Direction::LeftToRight => 0.0,
            Direction::RightToLeft => -hung,
        };
        let size = Size {
            natural,
            width: walk(left) - left - hung,
            next: end,
        };
        Ok(Some((size, on_line.len())))
    }

    /// [`set`](Self::set) with its text counted.
    #[allow(clippy::too_many_arguments)]
    fn set_counted(
        &self,
        part: &Part,
        range: Range<usize>,
        shown: Shown,
        ellipsis: Vec<LineRun>,
        truncated: bool,
        options: &LineOptions,
        work: &Work,
    ) -> Result<Set, Error> {
        let text = &*self.text;
        let Range { start: at, end } = range;
        let content_end = shown.end;
        let plan = Plan {
            range,
            direction: part.direction,
            justify: !truncated && self.align_of(end) == Align::Justify,
            hang_from: (shown.fixed < shown.end && ellipsis.is_empty()).then_some(shown.fixed),
            hang_all: shown.wraps,
            room: self.room(at, options),
            tab_origin: match part.direction {
                Direction::LeftToRight => options.x + self.indent(at),
                Direction::RightToLeft => 0.0,
            },
            top: options.top,
        };
        let start = self.content_start(at);
        let content = start..content_end.max(start);
        let mut runs = Vec::new();
        let mut missing = Vec::new();
        if !content.is_empty() {
            let shaped = part.shaped.line(
                text,
                content.clone(),
                &self.bidi,
                &segments(&self.prep, &content),
            )?;
            missing = shaped.missing;
            runs = styled_runs(
                &self.prep,
                &self.boxes,
                text,
                content.clone(),
                &self.bidi,
                shaped.runs,
            );
        }
        // An ellipsis stands for the spaces and the break after the text.
        let has_ellipsis = !ellipsis.is_empty();
        let shown = at..if has_ellipsis { content_end } else { end };
        let on_line = self.boxes.on(&shown);
        work.spend(on_line.len())?;
        let mut runs = self.with_boxes(runs, &on_line, &content, &shown, part.direction);
        runs.extend(ellipsis);
        let (mut line, natural) = self.place(&plan, content, &shown, runs, &on_line);
        line.ellipsis = has_ellipsis;
        Ok(Set {
            laid: LineLayout {
                line,
                next: end,
                truncated,
                missing,
            },
            natural,
        })
    }

    /// The line after the text, which has only empty boxes.
    fn set_after_text(&self, options: &LineOptions, work: &Work) -> Result<LineLayout, Error> {
        let end = self.text.len();
        let direction = self.options.shape.direction;
        let direction = direction.unwrap_or(Direction::LeftToRight);
        let plan = Plan {
            range: end..end,
            direction,
            justify: false,
            hang_from: None,
            hang_all: false,
            room: self.room(end, options),
            tab_origin: 0.0,
            top: options.top,
        };
        let shown = end..end + 1;
        let on_line = self.boxes.on(&shown);
        work.spend(on_line.len())?;
        let runs = self.with_boxes(Vec::new(), &on_line, &(end..end), &shown, direction);
        let (line, _) = self.place(&plan, end..end, &shown, runs, &on_line);
        Ok(LineLayout {
            line,
            next: end + 1,
            truncated: false,
            missing: Vec::new(),
        })
    }

    /// `runs`, the text of a line over `shown` that shows `content`, with a
    /// place among them for each box on the line that has no text there, and
    /// for the hard break at its end if a box holds that.
    fn with_boxes(
        &self,
        runs: Vec<LineRun>,
        on_line: &[&Ordered],
        content: &Range<usize>,
        shown: &Range<usize>,
        direction: Direction,
    ) -> Vec<LineRun> {
        let base = u8::from(direction == Direction::RightToLeft);
        let mut levels = None;
        let mut places = Vec::new();
        // A hard break is at the paragraph's level (UAX #9, L1): after the
        // text in the paragraph's direction, which may be apart from the text
        // before it. The boxes around the innermost that holds it have the
        // place of that.
        let broken = runs.last().is_some_and(|r| r.level != base)
            && (self.text.get(content.end..shown.end)).is_some_and(|t| t.ends_with(is_hard_break));
        let holds_break = |b: &&Ordered| b.inline.range.end >= shown.end;
        let with_break = (on_line.iter()).rposition(holds_break).filter(|_| broken);
        for (i, b) in on_line.iter().enumerate() {
            let range = &b.inline.range;
            let at = range.start.max(content.start);
            if at >= content.end || with_break == Some(i) {
                // After the text, in the paragraph's direction.
                places.push(LineRun::of_box(i, content.end, base));
            } else if range.is_empty() {
                // With the text that follows, as in Chrome.
                let levels = levels
                    .get_or_insert_with(|| self.bidi.line_levels(&self.text, content.clone()));
                let level = levels.get(at - content.start).copied().unwrap_or(base);
                places.push(LineRun::of_box(i, at, level));
            }
        }
        if places.is_empty() {
            return runs;
        }
        places.sort_by_key(|p| p.range.start);
        // Both are in text order. A box comes before the text it is at.
        let mut out = Vec::with_capacity(runs.len() + places.len());
        let mut places = places.into_iter().peekable();
        for run in runs {
            while let Some(place) = places.next_if(|p| p.range.start <= run.range.start) {
                out.push(place);
            }
            out.push(run);
        }
        out.extend(places);
        out
    }

    /// Places a line's runs and boxes. See [`place_line`].
    fn place(
        &self,
        plan: &Plan,
        content: Range<usize>,
        shown: &Range<usize>,
        runs: Vec<LineRun>,
        on_line: &[&Ordered],
    ) -> (Line, f32) {
        place_line(
            &self.text,
            plan,
            content,
            shown,
            runs,
            &self.prep,
            on_line,
            &self.fonts,
        )
    }

    /// The ellipsis, if there is one, in the base style, as CSS sets it in
    /// the block's.
    fn ellipsis(&self, direction: Direction) -> Result<Vec<LineRun>, Error> {
        let Some(mark) = self.options.ellipsis.as_deref().filter(|m| !m.is_empty()) else {
            return Ok(Vec::new());
        };
        let base = &self.prep.base;
        let shaped = shape_text(
            &base.stack,
            mark,
            &base.shape.as_ref().clone().direction(direction),
        )?;
        let run = |r: GlyphRun| {
            let mut glyphs = r.glyphs;
            letter_space(&mut glyphs, base.style.letter_spacing);
            word_space(mark, &mut glyphs, base.style.word_spacing);
            LineRun {
                kind: RunKind::Ellipsis,
                span: None,
                group: self.prep.base_id(),
                font: r.font,
                level: r.level,
                range: r.range,
                glyphs,
            }
        };
        Ok(shaped.runs.into_iter().map(run).collect())
    }
}

/// What a line shows of its text: up to byte `end`, of which the spaces from
/// `fixed` on hang: all of them where the line `wraps`, and those there is no
/// room for before a forced break.
#[derive(Copy, Clone, Debug)]
struct Shown {
    fixed: usize,
    end: usize,
    wraps: bool,
}

impl Shown {
    fn to(end: usize) -> Self {
        Self {
            fixed: end,
            end,
            wraps: false,
        }
    }
}

/// Every break opportunity of `text`, by the rules of the text around it.
fn opportunities(text: &str, prep: &Prepared<'_>, wrapping: &Wrappings) -> Vec<Break> {
    // All the sets run only if the text needs them.
    let first = prep.groups.first().unwrap_or(&prep.base).cj_breaks;
    let one = prep.groups.iter().all(|g| g.cj_breaks == first);
    let mut sets: Vec<Rules> = Vec::new();
    for Wrapping { word_break, .. } in wrapping.all() {
        for cj in [first, !first].into_iter().take(if one { 1 } else { 2 }) {
            let rules = Rules { cj, word_break };
            if !sets.contains(&rules) {
                sets.push(rules);
            }
        }
    }
    break_opportunities(text, &sets, |pos| Rules {
        cj: if one { first } else { prep.cj_breaks_at(pos) },
        word_break: wrapping.at(pos.saturating_sub(1)).word_break,
    })
}

/// What a line is for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Purpose {
    /// To be shown.
    Line,
    /// Only for its width, in [`Paragraph::min_content_width`].
    MinContent,
    /// Only for its width, in [`Paragraph::max_content_width`].
    MaxContent,
}

/// A line that is set, and may turn out too wide.
struct Set {
    laid: LineLayout,
    /// Its width before justification.
    natural: f32,
}

/// What is known of a line without placing it.
#[derive(Copy, Clone, Debug)]
struct Size {
    /// Its width before justification.
    natural: f32,
    width: f32,
    next: usize,
}

/// A line, or what is known of it, to find one that fits.
trait Fitted {
    /// Its width before justification.
    fn natural(&self) -> f32;

    /// Where the next line starts.
    fn next(&self) -> usize;

    fn fits(&self, room: f32) -> bool {
        self.natural() <= room + EPSILON
    }
}

impl Fitted for Set {
    fn natural(&self) -> f32 {
        self.natural
    }

    fn next(&self) -> usize {
        self.laid.next
    }
}

impl Fitted for Size {
    fn natural(&self) -> f32 {
        self.natural
    }

    fn next(&self) -> usize {
        self.next
    }
}

/// The longest line that fits in `room`, of those that end at `places`, in
/// order. All are expected to, so the last is tried first, then others in
/// steps that double, as a wider line can only lose text.
fn longest<T, S: Fitted>(
    places: &[T],
    end: impl Fn(&T) -> usize,
    room: f32,
    set: impl Fn(usize) -> Result<S, Error>,
) -> Result<Option<S>, Error> {
    // The places before `fitting` fit; those from `wide` on do not.
    let (mut fitting, mut wide) = (0, places.len());
    let mut best = None;
    let mut step = 1;
    while fitting < wide {
        let i = match best {
            None => wide.saturating_sub(step),
            Some(_) => fitting.midpoint(wide),
        };
        let Some(place) = places.get(i) else { break };
        let line = set(end(place))?;
        if line.fits(room) {
            best = Some(line);
            fitting = i + 1;
        } else {
            wide = i;
            step *= 2;
        }
    }
    Ok(best)
}

/// The options are usable.
pub(crate) fn validate(options: &LayoutOptions) -> Result<(), Error> {
    if let Some(w) = options.width
        && !(w.is_finite() && w >= 0.0)
    {
        return Err(Error::InvalidWidth(w));
    }
    let spacing = match options.line_height {
        LineHeight::Normal => None,
        LineHeight::Relative(v) | LineHeight::Fixed(v) => Some(v),
    };
    for v in spacing.into_iter().chain([options.tab_size]) {
        if !(v.is_finite() && v >= 0.0) {
            return Err(Error::InvalidSpacing(v));
        }
    }
    if !options.indent.is_finite() {
        return Err(Error::InvalidSpacing(options.indent));
    }
    Ok(())
}

/// The groups on `range`, a line or a whole paragraph, to shape.
fn segments<'p>(prep: &'p Prepared<'_>, range: &Range<usize>) -> Vec<Segment<'p>> {
    let first = prep.groups.partition_point(|g| g.range.end <= range.start);
    prep.groups
        .get(first..)
        .unwrap_or_default()
        .iter()
        .take_while(|g| g.range.start < range.end)
        .map(|g| {
            let r = g.range.start.max(range.start)..g.range.end.min(range.end);
            Segment::new(r, &g.stack, &g.shape)
        })
        .collect()
}

/// The runs of `range`, a line or a whole paragraph shaped as `shaped`:
/// glyphs split by span and box, with their group's letter spacing, and atoms
/// as runs of their own. They come out in text order.
fn styled_runs(
    prep: &Prepared<'_>,
    boxes: &Boxes,
    text: &str,
    range: Range<usize>,
    bidi: &BidiParagraphs,
    shaped: Vec<GlyphRun>,
) -> Vec<LineRun> {
    let mut out = Vec::with_capacity(shaped.len());
    for run in shaped {
        let Some(id) = prep.group_index_at(run.range.start) else {
            continue;
        };
        split_run(prep, boxes, text, id, run, &mut out);
    }

    // Atoms, at the level bidi gives their place in the line.
    let mut atoms = atoms_in(prep, &range).peekable();
    if atoms.peek().is_some() {
        let levels = bidi.line_levels(text, range.clone());
        for (index, span, atom) in atoms {
            out.push(LineRun {
                kind: RunKind::Atom,
                span: Some(index),
                group: usize::MAX,
                font: 0,
                level: levels
                    .get(span.range.start - range.start)
                    .copied()
                    .unwrap_or(0),
                range: span.range.clone(),
                glyphs: vec![Glyph {
                    id: GlyphId::NOTDEF,
                    cluster: span.range.start as u32,
                    x_advance: atom.width,
                    y_advance: 0.0,
                    x_offset: 0.0,
                    y_offset: 0.0,
                    unsafe_to_break: false,
                }],
            });
        }
        out.sort_by_key(|r| r.range.start);
    }
    out
}

/// The objects in `range`, each with its span and the index of that.
fn atoms_in<'p>(
    prep: &'p Prepared<'_>,
    range: &Range<usize>,
) -> impl Iterator<Item = (usize, &'p Span<'p>, &'p Atom)> {
    let Range { start, end } = *range;
    let spans = prep.spans.iter().enumerate().skip(prep.span_at(start));
    spans
        .take_while(move |(_, s)| s.range.start < end)
        .filter(move |(_, s)| s.range.start >= start)
        .filter_map(|(i, s)| Some((i, s, s.as_atom()?)))
}

/// The span that all of `run` is in, if no box starts or ends inside it either.
fn whole_in(prep: &Prepared<'_>, boxes: &Boxes, run: &Range<usize>) -> Option<usize> {
    let span = prep.span_at(run.start);
    let one_span = span == prep.span_at(run.end.saturating_sub(1));
    (one_span && boxes.cuts_in(run).is_empty()).then_some(span)
}

/// Splits a shaped run of `group` at the ends of spans and boxes, by each
/// glyph's cluster, in text order; applies letter and word spacing.
fn split_run(
    prep: &Prepared<'_>,
    boxes: &Boxes,
    text: &str,
    id: usize,
    run: GlyphRun,
    out: &mut Vec<LineRun>,
) {
    let Some(group) = prep.groups.get(id) else {
        return;
    };
    let spacing = group.style.letter_spacing;
    let make = |range: Range<usize>, mut glyphs: Vec<Glyph>| {
        letter_space(&mut glyphs, spacing);
        let span = prep.span_at(range.start);
        let style = prep.spans.get(span).and_then(Span::style);
        word_space(text, &mut glyphs, style.map_or(0.0, |s| s.word_spacing));
        LineRun {
            kind: RunKind::Text,
            span: Some(span),
            group: id,
            font: run.font,
            level: run.level,
            range,
            glyphs,
        }
    };
    if whole_in(prep, boxes, &run.range).is_some() {
        out.push(make(run.range.clone(), run.glyphs));
        return;
    }
    let cuts = boxes.cuts_in(&run.range);
    // Consecutive glyphs of one span and box (clusters are monotonic in a
    // run), each with its smallest cluster.
    let mut pieces: Vec<((usize, usize), u32, Vec<Glyph>)> = Vec::new();
    for g in &run.glyphs {
        let at = g.cluster as usize;
        let place = (prep.span_at(at), cuts.partition_point(|&c| c <= at));
        match pieces.last_mut() {
            Some((p, min, glyphs)) if *p == place => {
                *min = (*min).min(g.cluster);
                glyphs.push(*g);
            }
            _ => pieces.push((place, g.cluster, vec![*g])),
        }
    }
    pieces.sort_by_key(|p| p.1);
    let starts: Vec<usize> = pieces.iter().map(|p| p.1 as usize).collect();
    for (i, (_, _, glyphs)) in pieces.into_iter().enumerate() {
        let start = if i == 0 {
            run.range.start
        } else {
            starts.get(i).copied().unwrap_or(run.range.start)
        };
        let end = starts.get(i + 1).copied().unwrap_or(run.range.end);
        out.push(make(start..end.max(start), glyphs));
    }
}

/// Advance widths of paragraphs each shaped as one line, summed by cluster, so
/// the width of any range is a subtraction.
#[derive(Clone, Debug, Default)]
struct Measure {
    /// For each paragraph, from its [`Part::measure`] on: the advances of
    /// glyphs whose cluster is before its first byte, its second, and so on to
    /// past its end. The sums are `f64` so that those far into a long text keep
    /// their precision.
    prefix: Vec<f64>,
}

impl Measure {
    /// Adds the paragraph `para`, shaped as `shaped`, and gives where it is.
    ///
    /// A tab is as wide as where it is on its line makes it. Where tabs take up
    /// room at the end of a line they have no width here, so that the line as
    /// it is set decides what fits.
    ///
    /// Adds to `joined` the places where a box starts or ends inside a
    /// cluster that shapes across it.
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        prep: &Prepared<'_>,
        boxes: &Boxes,
        text: &str,
        para: &Range<usize>,
        shaped: &ShapedParagraph,
        wrapping: &Wrappings,
        joined: &mut Vec<usize>,
    ) -> usize {
        let keeps_tab = |at: usize| {
            use WhiteSpace::{BreakSpaces, Pre, PreWrap};
            text.as_bytes().get(at) == Some(&b'\t')
                && matches!(wrapping.at(at).white_space, Pre | PreWrap | BreakSpaces)
        };
        let first = self.prefix.len();
        self.prefix.resize(first + para.len() + 2, 0.0);
        // The sum up to a byte is without its own cluster.
        let sums = self.prefix.get_mut(first + 1..).unwrap_or_default();
        let mut add = |at: usize, advance: f32| {
            if keeps_tab(at) {
                return;
            }
            if let Some(slot) = sums.get_mut(at.saturating_sub(para.start)) {
                *slot += f64::from(advance);
            }
        };
        let runs = &shaped.shaped().runs;
        for run in runs {
            let Some(id) = prep.group_index_at(run.range.start) else {
                continue;
            };
            if let Some(span) = whole_in(prep, boxes, &run.range) {
                let style = prep.spans.get(span).and_then(Span::style);
                let spacing = style.map_or((0.0, 0.0), |s| (s.letter_spacing, s.word_spacing));
                spaced_advances(text, &run.glyphs, spacing).for_each(|(at, a)| add(at, a));
                continue;
            }
            let mut pieces = Vec::new();
            split_run(prep, boxes, text, id, run.clone(), &mut pieces);
            for g in pieces.iter().flat_map(|r| &r.glyphs) {
                add(g.cluster as usize, g.x_advance);
            }
        }
        for (_, span, atom) in atoms_in(prep, para) {
            add(span.range.start, atom.width);
        }

        let mut crossed = boxes.apart_in(para).iter().copied();
        let mut crossed = crossed
            .by_ref()
            .filter(|&c| !boxes.is_unshaped(c))
            .peekable();
        if crossed.peek().is_some() {
            let glyphs = runs.iter().flat_map(|r| &r.glyphs);
            let mut clusters: Vec<usize> = glyphs
                .map(|g| g.cluster as usize)
                .chain(atoms_in(prep, para).map(|(_, span, _)| span.range.start))
                .collect();
            clusters.sort_unstable();
            joined.extend(crossed.filter(|c| clusters.binary_search(c).is_err()));
        }

        let mut sum = 0.0;
        for slot in sums {
            sum += *slot;
            *slot = sum;
        }
        first
    }

    /// The width of the glyphs of `range`, in `part`.
    fn width(&self, part: &Part, range: Range<usize>) -> f64 {
        let sums = self.prefix.get(part.measure..).unwrap_or_default();
        let sums = sums.get(..part.range.len() + 2).unwrap_or_default();
        let at = |i: usize| {
            sums.get(i.saturating_sub(part.range.start))
                .copied()
                .unwrap_or(0.0)
        };
        at(range.end) - at(range.start)
    }
}

/// Paragraphs shaped and measured.
struct Shaped {
    parts: Vec<Part>,
    measure: Measure,
    /// The places where a box starts or ends inside a cluster of glyphs that
    /// text shapes across.
    joined: Vec<usize>,
}

/// Shapes and measures every paragraph.
fn shape_parts(
    prep: &Prepared<'_>,
    boxes: &Boxes,
    text: &str,
    bidi: &BidiParagraphs,
    wrapping: &Wrappings,
) -> Result<Shaped, Error> {
    let mut joined = Vec::new();
    let mut measure = Measure::default();
    let all = ShapedParagraph::all(text, bidi, &segments(prep, &(0..text.len())))?;
    let parts = bidi
        .paragraphs()
        .zip(all)
        .map(|((range, direction), shaped)| Part {
            measure: measure.add(prep, boxes, text, &range, &shaped, wrapping, &mut joined),
            range,
            direction,
            shaped,
        });
    Ok(Shaped {
        parts: parts.collect(),
        measure,
        joined,
    })
}

#[cfg(test)]
mod tests;
