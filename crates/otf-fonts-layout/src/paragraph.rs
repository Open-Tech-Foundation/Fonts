//! Paragraphs prepared once and laid out one line at a time (D40).

use core::fmt;
use core::ops::Range;

use icu_segmenter::GraphemeClusterSegmenter;
use otf_fonts_core::GlyphId;
use otf_fonts_shape::{
    BidiParagraphs, Direction, Glyph, GlyphRun, Segment, ShapedParagraph, shape_text,
};

use crate::boxes::{Boxes, InlineBox};
use crate::breaks::{Break, Rules, break_opportunities};
use crate::layout::{
    Fonts, Layout, Line, LineRun, Plan, RunKind, align_line, letter_space, place_line,
};
use crate::spans::{self, Prepared, Span, Style};
use crate::{Align, Error, LayoutOptions, LineHeight, OverflowWrap};

/// Slack when comparing widths, so rounding never pushes a fitting word to
/// the next line.
const EPSILON: f32 = 1e-3;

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
    text: &'a str,
    options: LayoutOptions,
    bidi: BidiParagraphs,
    boxes: Boxes,
    prep: Prepared<'a>,
    fonts: Fonts,
    /// Every paragraph of the text, in order.
    parts: Vec<Part>,
    breaks: Vec<Break>,
    graphemes: Vec<usize>,
}

/// One paragraph of the text, up to a hard break.
#[derive(Clone, Debug)]
struct Part {
    range: Range<usize>,
    direction: Direction,
    shaped: ShapedParagraph,
    measure: Measure,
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
            .field("text", &self.text)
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
        validate(options)?;
        if text.len() > options.shape.max_len {
            return Err(otf_fonts_shape::Error::TooLong {
                len: text.len(),
                max: options.shape.max_len,
            }
            .into());
        }
        spans::validate(text, base, spans)?;
        let mut boxes = Boxes::new(text, boxes)?;
        let bidi = BidiParagraphs::new(text, options.shape.direction);
        let mut prep = Prepared::new(base, spans.to_vec(), &boxes, options);
        let (mut parts, joined) = shape_parts(&prep, &boxes, text, &bidi)?;
        if !joined.is_empty() {
            // A box starts or ends inside a ligature: shape that apart, so
            // that each box holds exactly its own glyphs.
            boxes.stop_shaping_at(&joined);
            prep = Prepared::new(base, prep.spans, &boxes, options);
            let again;
            (parts, again) = shape_parts(&prep, &boxes, text, &bidi)?;
            if !again.is_empty() {
                // Shaping apart joined others; no box is shaped across then.
                let all = boxes.cuts.clone();
                boxes.stop_shaping_at(&all);
                prep = Prepared::new(base, prep.spans, &boxes, options);
                (parts, _) = shape_parts(&prep, &boxes, text, &bidi)?;
            }
        }
        // Both sets of rules run only if the text needs both.
        let cj_at = |pos| prep.cj_breaks_at(pos);
        let first = prep.groups.first().unwrap_or(&prep.base).cj_breaks;
        let rules = if prep.groups.iter().all(|g| g.cj_breaks == first) {
            Rules::Uniform(first)
        } else {
            Rules::Mixed(&cj_at)
        };
        let breaks = break_opportunities(text, options.word_break, rules);
        Ok(Self {
            text,
            fonts: Fonts::new(&prep, options.tab_size)?,
            options: options.clone(),
            bidi,
            boxes,
            prep,
            parts,
            breaks,
            graphemes: GraphemeClusterSegmenter::new().segment_str(text).collect(),
        })
    }

    /// The text.
    pub fn text(&self) -> &'a str {
        self.text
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
    /// `at` can be any other byte that starts a character, as to go on from
    /// a place kept from another width.
    pub fn line(&self, at: usize, options: &LineOptions) -> Result<Option<LineLayout>, Error> {
        options.validate()?;
        let Some(mut laid) = self.compose(at, options, self.break_words())? else {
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
    /// not count here, as in CSS. This is the width of the block laid out at
    /// width 0 with no limit on lines, for `BreakWord` with
    /// [`OverflowWrap::Normal`] in its place. Without `wrap` there are only
    /// hard breaks, and it is
    /// [`max_content_width`](Self::max_content_width).
    ///
    /// This lays out every piece, so keep the result.
    pub fn min_content_width(&self) -> Result<f32, Error> {
        // The breaks of `BreakWord` do not count (CSS Text 3).
        let break_words = self.options.overflow_wrap == OverflowWrap::Anywhere;
        self.widest_line(self.options.wrap.then_some(0.0), break_words)
    }

    /// The width of the text without wrapping (CSS's max-content size): of
    /// its widest line between hard breaks, with the edges of inline boxes
    /// and, for the first, the indent. It is the width of the block laid out
    /// without a width, with no limit on lines.
    ///
    /// This lays out every line, so keep the result.
    pub fn max_content_width(&self) -> Result<f32, Error> {
        self.widest_line(None, self.break_words())
    }

    /// Whether lines may break inside a word that is wider than them.
    fn break_words(&self) -> bool {
        self.options.overflow_wrap != OverflowWrap::Normal
    }

    /// The width of the block with every line in `width`, as
    /// [`Layout::width`], breaking inside words or not.
    fn widest_line(&self, width: Option<f32>, break_words: bool) -> Result<f32, Error> {
        let options = LineOptions {
            width,
            ..LineOptions::default()
        };
        let (mut at, mut widest) = (0, 0.0f32);
        while let Some(laid) = self.compose(at, &options, break_words)? {
            widest = widest.max(laid.line.width + self.indent(at));
            at = laid.next;
        }
        Ok(widest)
    }

    /// Every line, in the width and the most lines of the options.
    pub(crate) fn layout(&self) -> Result<Layout, Error> {
        let max = self.options.max_lines.unwrap_or(usize::MAX);
        let mut options = LineOptions {
            width: self.options.width,
            ..LineOptions::default()
        };
        let mut out = Layout {
            lines: Vec::new(),
            width: 0.0,
            height: 0.0,
            truncated: max == 0 && !self.text.is_empty(),
            missing: Vec::new(),
        };
        let mut at = 0;
        while out.lines.len() < max {
            options.last = out.lines.len() + 1 == max;
            options.top = out.height;
            let Some(laid) = self.compose(at, &options, self.break_words())? else {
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
        align_line(line, self.options.align, width - indent, left);
    }

    /// The line that starts at `at`, not aligned yet, breaking inside a word
    /// that is wider than it or not.
    fn compose(
        &self,
        at: usize,
        options: &LineOptions,
        break_words: bool,
    ) -> Result<Option<LineLayout>, Error> {
        let text = self.text;
        if !text.is_char_boundary(at) {
            return Err(Error::InvalidPosition(at));
        }
        let part = self.parts.partition_point(|p| p.range.end <= at);
        let Some(part) = self.parts.get(part) else {
            return Ok(None);
        };
        let indent = self.indent(at);
        let room = options.width.map(|w| w - indent);
        let end = self.break_line(part, at, room.filter(|_| self.options.wrap), break_words);
        let mut content_end = visible_end(text, at, end);

        // Cut as the last line, or by the width without wrapping.
        let too_wide =
            |width: f32| part.measure.width(&self.boxes, at, content_end) > width + EPSILON;
        let truncated = (options.last && end < text.len())
            || (!self.options.wrap && room.is_some_and(too_wide));
        let plan = Plan {
            range: at..end,
            direction: part.direction,
            last_in_paragraph: end >= part.range.end,
            cut: truncated,
            room,
            tab_origin: match part.direction {
                Direction::LeftToRight => options.x + indent,
                Direction::RightToLeft => 0.0,
            },
            top: options.top,
        };
        let mut ellipsis = Vec::new();
        if truncated {
            ellipsis = self.ellipsis(part.direction)?;
            if let Some(room) = room.filter(|_| !ellipsis.is_empty()) {
                let mark: f32 = ellipsis.iter().map(LineRun::width).sum();
                content_end = self.fit_before(part, at, content_end, room - mark);
            }
        }
        let has_ellipsis = !ellipsis.is_empty();

        let content = at..content_end;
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
        runs.extend(ellipsis);
        let on_line = self.boxes.on(&content);
        let justify = self.options.align == Align::Justify;
        let mut line = place_line(
            text,
            &plan,
            content,
            runs,
            &self.prep,
            &on_line,
            justify,
            &self.fonts,
        );
        line.ellipsis = has_ellipsis;
        Ok(Some(LineLayout {
            line,
            next: end,
            truncated,
            missing,
        }))
    }

    /// The ellipsis, if there is one, in the base style, as CSS sets it in
    /// the block's.
    fn ellipsis(&self, direction: Direction) -> Result<Vec<LineRun>, Error> {
        let Some(mark) = self.options.ellipsis.as_deref().filter(|m| !m.is_empty()) else {
            return Ok(Vec::new());
        };
        let base = &self.prep.base;
        let shaped = shape_text(
            base.style.stack,
            mark,
            &base.shape.clone().direction(direction),
        )?;
        let run = |r: GlyphRun| {
            let mut glyphs = r.glyphs;
            letter_space(&mut glyphs, base.style.letter_spacing);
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

    /// Where the line that starts at `start` ends: at the last break
    /// opportunity that fits in `max`, else inside the word if `break_words`.
    fn break_line(&self, part: &Part, start: usize, max: Option<f32>, break_words: bool) -> usize {
        let text = self.text;
        let fits = |end: usize| {
            max.is_none_or(|m| {
                let end = visible_end(text, start, end);
                part.measure.width(&self.boxes, start, end) <= m + EPSILON
            })
        };
        let first = self.breaks.partition_point(|b| b.pos <= start);
        let candidates = self.breaks.get(first..).unwrap_or_default();
        let mut fit: Option<usize> = None;
        for b in candidates.iter().take_while(|b| b.pos <= part.range.end) {
            if fits(b.pos) {
                if b.mandatory || b.pos >= part.range.end {
                    return b.pos;
                }
                fit = Some(b.pos);
                continue;
            }
            if let Some(fit) = fit {
                return fit;
            }
            if !break_words {
                return b.pos;
            }
            // A word too wide on its own: break it between grapheme
            // clusters, keeping at least one per line.
            let lo = self.graphemes.partition_point(|&g| g <= start);
            let hi = self.graphemes.partition_point(|&g| g < b.pos);
            let inside = self.graphemes.get(lo..hi).unwrap_or_default();
            let cut = inside
                .iter()
                .copied()
                .take_while(|&g| fits(g))
                .last()
                .or(inside.first().copied());
            return match cut {
                // With only spaces left before the break, they hang on this
                // line rather than make a line of their own.
                Some(g) if visible_end(text, g, b.pos) != g => g,
                _ => b.pos,
            };
        }
        part.range.end
    }

    /// The latest grapheme boundary at or before `end` where the visible
    /// text from `start` is at most `available` wide, for cutting before an
    /// ellipsis. The result has trailing spaces trimmed.
    fn fit_before(&self, part: &Part, start: usize, end: usize, available: f32) -> usize {
        let lo = self.graphemes.partition_point(|&g| g <= start);
        let hi = self.graphemes.partition_point(|&g| g <= end);
        self.graphemes
            .get(lo..hi)
            .unwrap_or_default()
            .iter()
            .rev()
            .map(|&g| visible_end(self.text, start, g))
            .find(|&g| part.measure.width(&self.boxes, start, g) <= available + EPSILON)
            .unwrap_or(start)
    }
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
            Segment::new(r, g.style.stack, &g.shape)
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
        split_run(prep, boxes, id, run, &mut out);
    }

    // Atoms, at the level bidi gives their place in the line.
    let first_span = prep.span_at(range.start);
    let atoms: Vec<(usize, &Span<'_>)> = prep
        .spans
        .iter()
        .enumerate()
        .skip(first_span)
        .take_while(|(_, s)| s.range.start < range.end)
        .filter(|(_, s)| s.range.start >= range.start && s.as_atom().is_some())
        .collect();
    if !atoms.is_empty() {
        let levels = bidi.line_levels(text, range.clone());
        for (index, span) in atoms {
            let Some(atom) = span.as_atom() else {
                continue;
            };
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

/// Splits a shaped run of `group` at the ends of spans and boxes, by each
/// glyph's cluster, in text order; applies the group's letter spacing.
fn split_run(prep: &Prepared<'_>, boxes: &Boxes, id: usize, run: GlyphRun, out: &mut Vec<LineRun>) {
    let Some(group) = prep.groups.get(id) else {
        return;
    };
    let spacing = group.style.letter_spacing;
    let make = |range: Range<usize>, mut glyphs: Vec<Glyph>| {
        letter_space(&mut glyphs, spacing);
        LineRun {
            kind: RunKind::Text,
            span: Some(prep.span_at(range.start)),
            group: id,
            font: run.font,
            level: run.level,
            range,
            glyphs,
        }
    };
    let cuts = boxes.cuts_in(&run.range);
    let one_span = prep.span_at(run.range.start) == prep.span_at(run.range.end.saturating_sub(1));
    if one_span && cuts.is_empty() {
        out.push(make(run.range.clone(), run.glyphs));
        return;
    }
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

/// Advance widths of a paragraph shaped as one line, summed by cluster, so
/// the width of any range is a subtraction.
#[derive(Clone, Debug)]
struct Measure {
    start: usize,
    /// `prefix[i]`: advances of glyphs whose cluster is before byte
    /// `start + i`.
    prefix: Vec<f32>,
}

impl Measure {
    /// Adds to `joined` the places where a box starts or ends inside a
    /// cluster that shapes across it.
    fn new(
        prep: &Prepared<'_>,
        boxes: &Boxes,
        text: &str,
        para: Range<usize>,
        bidi: &BidiParagraphs,
        shaped: &ShapedParagraph,
        joined: &mut Vec<usize>,
    ) -> Self {
        let mut by_byte = vec![0.0f32; para.len() + 1];
        let shaped = shaped.shaped().runs.clone();
        let runs = styled_runs(prep, boxes, text, para.clone(), bidi, shaped);
        let cuts = boxes.cuts_in(&para);
        if !cuts.is_empty() {
            let mut clusters: Vec<usize> = runs
                .iter()
                .flat_map(|r| &r.glyphs)
                .map(|g| g.cluster as usize)
                .collect();
            clusters.sort_unstable();
            joined.extend(
                cuts.iter()
                    .filter(|&&c| !boxes.is_unshaped(c) && clusters.binary_search(&c).is_err()),
            );
        }
        for glyph in runs.iter().flat_map(|r| &r.glyphs) {
            let i = (glyph.cluster as usize).saturating_sub(para.start);
            if let Some(slot) = by_byte.get_mut(i) {
                *slot += glyph.x_advance;
            }
        }
        // Edges placed once count with the character they stay with.
        let from = boxes.sliced.partition_point(|s| s.0 < para.start);
        for &(at, width) in boxes.sliced.get(from..).unwrap_or_default() {
            if at >= para.end {
                break;
            }
            if let Some(slot) = by_byte.get_mut(at - para.start) {
                *slot += width;
            }
        }
        let mut prefix = Vec::with_capacity(by_byte.len() + 1);
        let mut sum = 0.0;
        prefix.push(0.0);
        for w in by_byte {
            sum += w;
            prefix.push(sum);
        }
        Self {
            start: para.start,
            prefix,
        }
    }

    /// The width of a line of the text from byte `a` to byte `b`, with the
    /// edges on it. Those that repeat on every line are not in `prefix`.
    fn width(&self, boxes: &Boxes, a: usize, b: usize) -> f32 {
        let at = |i: usize| {
            self.prefix
                .get(i.saturating_sub(self.start))
                .copied()
                .unwrap_or(0.0)
        };
        at(b) - at(a) + boxes.cloned_width(a, b)
    }
}

/// Shapes and measures every paragraph, and lists the places where a box
/// starts or ends inside a cluster of glyphs that text shapes across.
fn shape_parts(
    prep: &Prepared<'_>,
    boxes: &Boxes,
    text: &str,
    bidi: &BidiParagraphs,
) -> Result<(Vec<Part>, Vec<usize>), Error> {
    let mut joined = Vec::new();
    let mut parts = Vec::new();
    for (range, direction) in bidi.paragraphs() {
        let shaped = ShapedParagraph::new(text, range.clone(), bidi, &segments(prep, &range))?;
        let measure = Measure::new(prep, boxes, text, range.clone(), bidi, &shaped, &mut joined);
        parts.push(Part {
            range,
            direction,
            shaped,
            measure,
        });
    }
    Ok((parts, joined))
}

/// Where `text[start..end]` ends without trailing whitespace and breaks.
fn visible_end(text: &str, start: usize, end: usize) -> usize {
    text.get(start..end).map_or(start, |s| {
        start + s.trim_end_matches(char::is_whitespace).len()
    })
}
