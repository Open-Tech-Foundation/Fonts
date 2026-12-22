//! Breaking paragraphs into lines and placing their glyphs.

use core::ops::Range;

use icu_segmenter::GraphemeClusterSegmenter;
use otf_fonts_core::{Decoration, GlyphId, Metrics};
use otf_fonts_shape::bidi::visual_order;
use otf_fonts_shape::{
    BidiParagraphs, Direction, Glyph, Segment, Shaper, shape_segments, shape_text,
};

use crate::boxes::{Boxes, InlineBox, InlineEdge, Ordered, Sweep};
use crate::breaks::{Break, Rules, break_opportunities};
use crate::spans::{self, Atom, BaselineShift, Group, Prepared, Span, Style};
use crate::{Align, Error, LayoutOptions, LineHeight};

/// Slack when comparing widths, so rounding never pushes a fitting word to
/// the next line.
const EPSILON: f32 = 1e-3;

/// A laid-out block of text: lines from top to bottom.
///
/// Coordinates are in the units of the font size, with the origin at the
/// top left of the block and y growing downwards, as in a canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// The lines, top to bottom.
    pub lines: Vec<Line>,
    /// The widest line's width (content and any ellipsis, without hanging
    /// spaces).
    pub width: f32,
    /// The total height of the lines.
    pub height: f32,
    /// Text was cut, by `max_lines` or by a line too wide without wrapping.
    pub truncated: bool,
    /// Byte ranges of text no font covers; drawn as `.notdef`.
    pub missing: Vec<Range<usize>>,
}

/// One line of a [`Layout`].
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// The text the line covers, including trailing spaces and the line or
    /// paragraph break that ends it.
    pub range: Range<usize>,
    /// The part of [`range`](Self::range) that is drawn: without trailing
    /// spaces and breaks, and without any text an ellipsis replaced.
    pub content: Range<usize>,
    /// The runs, in visual order (left to right on the line).
    pub runs: Vec<PositionedRun>,
    /// The inline objects on the line, in visual order.
    pub atoms: Vec<PositionedAtom>,
    /// The pieces of the inline boxes on the line, outer boxes before the
    /// ones inside them: painting backgrounds and borders in this order puts
    /// each box over the one around it.
    pub boxes: Vec<BoxFragment>,
    /// The paragraph's direction.
    pub direction: Direction,
    /// Left edge of the line's content.
    pub x: f32,
    /// Width of the content (and ellipsis).
    pub width: f32,
    /// Top of the line box.
    pub top: f32,
    /// The baseline glyphs and atoms sit on.
    pub baseline: f32,
    /// Height of the line box: from the top of its tallest content to the
    /// bottom of its deepest, each style with its own line height.
    pub height: f32,
    /// The largest ascent among the line's fonts and atoms.
    pub ascent: f32,
    /// The largest descent among the line's fonts and atoms, as a positive
    /// distance below the baseline.
    pub descent: f32,
    /// The line ends with an ellipsis.
    pub ellipsis: bool,
}

/// A run of glyphs from one font and one span, placed on its line. A span
/// also has a run on each side of where an [`InlineBox`] starts or ends.
#[derive(Clone, Debug, PartialEq)]
pub struct PositionedRun {
    /// Index of the font in the stack of the run's style: its span's, or
    /// for the ellipsis the base style's.
    pub font: usize,
    /// Index of the run's span; `None` for the ellipsis, which is set in
    /// the base style.
    pub span: Option<usize>,
    /// The bidi level: odd runs are right to left.
    pub level: u8,
    /// The baseline the run's text sits on: its line's, moved by its span's
    /// [`BaselineShift`](crate::BaselineShift). Decorations are measured
    /// from it.
    pub baseline: f32,
    /// The text the run covers; empty for the ellipsis. A ligature across a
    /// boundary between spans that differ only in tag belongs to the span
    /// of its first character, so the range can reach into the next span.
    pub range: Range<usize>,
    /// This run is the ellipsis, not text from the paragraph.
    pub ellipsis: bool,
    /// The font's underline at the run's size, as the font gives it: y up,
    /// `offset` from the baseline to the top of the line (negative is
    /// below). `None` if the font does not say.
    pub underline: Option<Decoration>,
    /// The font's strikeout, like [`underline`](Self::underline).
    pub strikeout: Option<Decoration>,
    /// The glyphs, left to right.
    pub glyphs: Vec<PositionedGlyph>,
}

/// A glyph at its place in the layout. Draw glyph `id` of the run's font
/// with its origin at (`x`, `y`): `y` is on the baseline, already adjusted
/// by any vertical offset from shaping (marks above or below).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PositionedGlyph {
    /// The glyph.
    pub id: GlyphId,
    /// Byte offset of the text the glyph came from (for the ellipsis, the
    /// end of the line's content).
    pub cluster: u32,
    /// Horizontal position of the glyph origin.
    pub x: f32,
    /// Vertical position of the glyph origin (y grows downwards).
    pub y: f32,
    /// The space the glyph takes on the line, after letter spacing, tabs and
    /// justification.
    pub advance: f32,
}

/// An inline object placed on its line. Its box runs from `x` to
/// `x + width`, and from `baseline - ascent` to `baseline + descent`.
#[derive(Clone, Debug, PartialEq)]
pub struct PositionedAtom {
    /// Index of the atom's span.
    pub span: usize,
    /// The U+FFFC the atom stands for.
    pub range: Range<usize>,
    /// The bidi level of its place in the text.
    pub level: u8,
    /// Left edge.
    pub x: f32,
    /// The baseline it sits on: its line's, moved by its
    /// [`BaselineShift`](crate::BaselineShift).
    pub baseline: f32,
    /// Its width.
    pub width: f32,
    /// Its height above the baseline.
    pub ascent: f32,
    /// Its depth below the baseline.
    pub descent: f32,
}

/// Which end of its box an inline edge is.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EdgeSide {
    /// Before the box's text: [`InlineBox::start`].
    Start,
    /// After the box's text: [`InlineBox::end`].
    End,
}

/// An edge (margin, border and padding) of an [`InlineBox`], placed on its
/// line, on one side of a [`BoxFragment`].
///
/// The edge runs from `x` to `x + edge.width()`. Its margin is on the
/// outside, away from the box's text: [`margin`](Self::margin),
/// [`border`](Self::border) and [`padding`](Self::padding) give where
/// each sits.
#[derive(Clone, Debug, PartialEq)]
pub struct PositionedEdge {
    /// Which of the box's edges this is.
    pub side: EdgeSide,
    /// Left edge.
    pub x: f32,
    /// The widths, as the box gave them.
    pub edge: InlineEdge,
    /// The edge is on the left of the fragment, so it runs margin, border,
    /// padding from left to right; otherwise padding, border, margin.
    pub left: bool,
}

/// A piece of an [`InlineBox`] on a line, to paint its background and
/// borders on.
///
/// Boxes do not set their own direction: in a left-to-right paragraph the
/// start edge sits left of the box's leftmost piece on the line and the end
/// edge right of its rightmost (CSS 2.1 §9.10's rule for a box in the
/// paragraph's direction); a right-to-left paragraph mirrors this. A box
/// whose text bidi reordering pulls apart has a fragment for each piece.
///
/// The fragment gives horizontal positions. Its height is the caller's: a
/// box has no font of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxFragment {
    /// Index of the box in the list given to [`layout_spans`].
    pub index: usize,
    /// Left end, with any edge there.
    pub x: f32,
    /// Width, with the edges on it.
    pub width: f32,
    /// The edge on the left, or `None` where the box goes on (on another
    /// line, or in another piece) and no border is drawn. An edge without
    /// any width is still listed, as the box ends there.
    pub left: Option<PositionedEdge>,
    /// The edge on the right, like [`left`](Self::left).
    pub right: Option<PositionedEdge>,
}

impl BoxFragment {
    /// The edges on the fragment, left to right.
    pub fn edges(&self) -> impl Iterator<Item = &PositionedEdge> {
        self.left.iter().chain(&self.right)
    }

    /// The horizontal extent of the whole fragment, with its margins.
    pub fn margin_box(&self) -> Range<f32> {
        self.x..self.x + self.width
    }

    /// The extent inside the margins, where the background is painted: to
    /// the outside of the borders.
    pub fn border_box(&self) -> Range<f32> {
        self.within(|e| e.border())
    }

    /// The extent inside the borders.
    pub fn padding_box(&self) -> Range<f32> {
        self.within(|e| e.padding())
    }

    /// The extent of the box's text, objects and inner boxes.
    pub fn content_box(&self) -> Range<f32> {
        let all = self.margin_box();
        let left = self.left.as_ref().map_or(all.start, |e| e.extent().end);
        left..self.right.as_ref().map_or(all.end, |e| e.x)
    }

    /// From the outside of a layer on the left to its outside on the right.
    fn within(&self, layer: impl Fn(&PositionedEdge) -> Range<f32>) -> Range<f32> {
        let all = self.margin_box();
        let left = self.left.as_ref().map_or(all.start, |e| layer(e).start);
        left..self.right.as_ref().map_or(all.end, |e| layer(e).end)
    }

    fn shift(&mut self, dx: f32) {
        self.x += dx;
        for edge in self.left.iter_mut().chain(&mut self.right) {
            edge.x += dx;
        }
    }
}

impl PositionedEdge {
    /// The horizontal extent of the whole edge.
    pub fn extent(&self) -> Range<f32> {
        self.x..self.x + self.edge.width()
    }

    /// Where the margin sits.
    pub fn margin(&self) -> Range<f32> {
        self.layer(0)
    }

    /// Where the border sits.
    pub fn border(&self) -> Range<f32> {
        self.layer(1)
    }

    /// Where the padding sits.
    pub fn padding(&self) -> Range<f32> {
        self.layer(2)
    }

    /// Layer `i` from the outside in (margin, border, padding).
    fn layer(&self, i: usize) -> Range<f32> {
        let e = &self.edge;
        let widths = [e.margin, e.border, e.padding];
        let outside: f32 = widths.iter().take(i).sum();
        let own = widths.get(i).copied().unwrap_or(0.0);
        if self.left {
            let a = self.x + outside;
            a..a + own
        } else {
            let b = self.x + e.width() - outside;
            b - own..b
        }
    }
}

impl Layout {
    /// Every glyph with the index of its font in its span's stack, in
    /// drawing order.
    pub fn glyphs(&self) -> impl Iterator<Item = (usize, &PositionedGlyph)> + '_ {
        self.lines
            .iter()
            .flat_map(|line| &line.runs)
            .flat_map(|run| run.glyphs.iter().map(move |g| (run.font, g)))
    }

    /// Every glyph with the index of its font and the text it stands for, in
    /// drawing order: what a PDF `ToUnicode` map, or the glyph set of a font
    /// subset, needs. `text` is the text that was laid out. With several
    /// styles, the font index is into the stack of the run's span.
    ///
    /// The first glyph of each cluster carries the cluster's text (a `ﬁ`
    /// ligature carries `"fi"`); the cluster's other glyphs carry
    /// `Some("")`, so the text is not repeated. The ellipsis and tabs (drawn
    /// with the space glyph) carry `None`: their text is the glyph's own
    /// character.
    pub fn glyph_texts<'a>(
        &'a self,
        text: &'a str,
    ) -> impl Iterator<Item = (usize, GlyphId, Option<&'a str>)> + 'a {
        self.lines
            .iter()
            .flat_map(|line| &line.runs)
            .flat_map(move |run| run_texts(run, text))
    }
}

/// [`Layout::glyph_texts`] for one run.
fn run_texts<'a>(run: &PositionedRun, text: &'a str) -> Vec<(usize, GlyphId, Option<&'a str>)> {
    let mut starts: Vec<usize> = run.glyphs.iter().map(|g| g.cluster as usize).collect();
    starts.sort_unstable();
    starts.dedup();
    let mut seen = vec![false; starts.len()];
    run.glyphs
        .iter()
        .map(|g| {
            let cluster = g.cluster as usize;
            let found = if run.ellipsis {
                None
            } else {
                starts.binary_search(&cluster).ok()
            };
            let slice = found.and_then(|i| {
                let end = starts.get(i + 1).copied().unwrap_or(run.range.end);
                let slice = text.get(cluster..end).filter(|s| !s.starts_with('\t'))?;
                let first = seen.get_mut(i).map(|s| !std::mem::replace(s, true));
                Some(if first == Some(true) { slice } else { "" })
            });
            (run.font, g.id, slice)
        })
        .collect()
}

/// Lays out `text` with fallback across `stack`, in order of preference,
/// in one style: the size and features of `options.shape`.
///
/// The text is split into paragraphs at hard breaks, each paragraph into
/// lines at UAX #14 break opportunities so that each line fits
/// `options.width`, and each line is shaped and reordered for display on its
/// own (bidi rules L1 and L2 per line). Spaces at the end of a line hang
/// outside the width. A word wider than the line on its own breaks between
/// grapheme clusters if `options.overflow_wrap` is set. `options.word_break`
/// adds or removes break opportunities between letters.
///
/// This is [`layout_spans`] with one span over the whole text, in the same
/// style as the base.
pub fn layout(stack: &[Shaper], text: &str, options: &LayoutOptions) -> Result<Layout, Error> {
    validate(options)?;
    if stack.is_empty() {
        return Err(otf_fonts_shape::Error::NoFonts.into());
    }
    let size = options.shape.size;
    if !(size.is_finite() && size > 0.0) {
        return Err(otf_fonts_shape::Error::Font(otf_fonts_core::Error::InvalidSize(size)).into());
    }
    let style = Style::new(stack, size).features(&options.shape.features);
    let spans: Vec<Span<'_>> = if text.is_empty() {
        Vec::new()
    } else {
        vec![Span::text(0..text.len(), style)]
    };
    layout_spans(text, &style, &spans, &[], options)
}

/// Lays out a paragraph (or several, split at hard breaks) whose text is in
/// several styles and holds inline objects, as [`layout`] does for one
/// style.
///
/// `base` is the paragraph's own style (CSS's root inline box). Every line
/// is at least as tall as its first font at its size and line height (the
/// strut), the ellipsis is set in it, and spans without a line height take
/// its. Its own line height, if unset, is `options.line_height`. An
/// unusable base is [`Error::InvalidBase`].
///
/// `spans` must tile `text`: in order, non-empty, on character boundaries,
/// without gaps or overlaps; an atom's span is one U+FFFC. Anything else is
/// [`Error::InvalidSpan`]. Empty text takes no spans.
///
/// Bidi and line breaking run over the whole text. Consecutive spans whose
/// styles shape alike are shaped together, so kerning and ligatures survive
/// a colour change, and their glyphs are split back into one run per span.
/// Stacks compare by identity: stacks built separately never join, even
/// from the same fonts (see [`Style`]); nothing shapes across a baseline
/// shift or the edge of a box. A line is as tall as its tallest content: the
/// strut, each span's text with its own line height shared above and below
/// its first font's ascent and descent (CSS half-leading; fallback fonts
/// count only under [`LineHeight::Normal`]), moved by its
/// [`BaselineShift`], and each atom's ascent and descent.
///
/// `boxes` are the paragraph's [`InlineBox`]es: margin, border and padding
/// around ranges of the text, whatever spans are inside. They may nest but
/// not partly overlap; a malformed or overlapping box is
/// [`Error::InvalidBox`]. A box's start edge sits before its text and its
/// end edge after it, on the paragraph's start and end sides, and no line
/// break separates an edge from the box's first or last visible character.
/// A box that wraps has its edges once, or with
/// [`DecorationBreak::Clone`](crate::DecorationBreak::Clone) on every line
/// that shows some of it, a line cut by the ellipsis included. A line where
/// only the box's trailing spaces or its line break fall shows none of it.
/// [`Line::boxes`] gives every box on each line, ready to paint.
///
/// `options.shape` gives the base direction, the paragraph's language
/// (unless `base` sets it; a span's [`Style::language`] replaces it for its
/// text) and the length limit; its size and features are not used.
pub fn layout_spans(
    text: &str,
    base: &Style<'_>,
    spans: &[Span<'_>],
    boxes: &[InlineBox],
    options: &LayoutOptions,
) -> Result<Layout, Error> {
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
    let mut prep = Prepared::new(base, spans, &boxes, options);
    let (mut measures, joined) = measure_all(&prep, &boxes, text, &bidi)?;
    if !joined.is_empty() {
        // A box starts or ends inside a ligature: shape that apart, so that
        // each box holds exactly its own glyphs.
        boxes.stop_shaping_at(&joined);
        prep = Prepared::new(base, spans, &boxes, options);
        let again;
        (measures, again) = measure_all(&prep, &boxes, text, &bidi)?;
        if !again.is_empty() {
            // Shaping apart joined others; no box is shaped across then.
            let all = boxes.cuts.clone();
            boxes.stop_shaping_at(&all);
            prep = Prepared::new(base, spans, &boxes, options);
            (measures, _) = measure_all(&prep, &boxes, text, &bidi)?;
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
    let graphemes: Vec<usize> = GraphemeClusterSegmenter::new().segment_str(text).collect();

    // Plan the lines of every paragraph.
    let mut plans: Vec<Plan> = Vec::new();
    for (index, ((para, direction), measure)) in bidi.paragraphs().zip(&measures).enumerate() {
        let max = if options.wrap { options.width } else { None };
        plan_paragraph(
            text,
            &para,
            direction,
            &breaks,
            &graphemes,
            measure,
            &boxes,
            index,
            max,
            options.overflow_wrap,
            &mut plans,
        );
    }

    // Cut by max_lines, or by width without wrapping.
    let mut truncated = false;
    if let Some(max) = options.max_lines
        && plans.len() > max
    {
        plans.truncate(max);
        if let Some(last) = plans.last_mut() {
            last.ellipsis = true;
        }
        truncated = true;
    }
    if !options.wrap
        && let Some(width) = options.width
    {
        for plan in &mut plans {
            let measure = measures.get(plan.measure);
            if measure.is_some_and(|m| {
                m.width(&boxes, plan.range.start, plan.content_end) > width + EPSILON
            }) {
                plan.ellipsis = true;
                truncated = true;
            }
        }
    }

    let mut fonts = FontCache::new(&prep, options.tab_size)?;
    let mut lines = Vec::with_capacity(plans.len());
    let mut missing = Vec::new();
    let mut top = 0.0;
    let mut sweep = Sweep::new(&boxes);
    for plan in &plans {
        let mut content_end = plan.content_end;
        let mut ellipsis_runs = Vec::new();
        if plan.ellipsis
            && let Some(mark) = options.ellipsis.as_deref().filter(|m| !m.is_empty())
        {
            // The ellipsis is set in the base style, as CSS sets it in the
            // block's.
            let base = &prep.base;
            let mark_options = base.shape.clone().direction(plan.direction);
            let shaped = shape_text(base.style.stack, mark, &mark_options)?;
            ellipsis_runs = shaped
                .runs
                .into_iter()
                .map(|r| {
                    let mut glyphs = r.glyphs;
                    letter_space(&mut glyphs, base.style.letter_spacing);
                    LineRun {
                        kind: RunKind::Ellipsis,
                        span: None,
                        group: prep.base_id(),
                        font: r.font,
                        level: r.level,
                        range: r.range,
                        glyphs,
                    }
                })
                .collect();
            if let (Some(width), Some(measure)) = (options.width, measures.get(plan.measure)) {
                let mark_width: f32 = ellipsis_runs.iter().map(LineRun::width).sum();
                content_end = fit_before(
                    text,
                    &graphemes,
                    measure,
                    &boxes,
                    plan.range.start,
                    content_end,
                    width - mark_width,
                );
            }
        }
        let content = plan.range.start..content_end;
        let mut runs = if content.is_empty() {
            Vec::new()
        } else {
            shape_styled(
                &prep,
                &boxes,
                text,
                content.clone(),
                &bidi,
                Some(&mut missing),
            )?
        };
        let has_ellipsis = !ellipsis_runs.is_empty();
        runs.extend(ellipsis_runs);

        let on_line = sweep.on(&content);
        let mut line = place_line(
            text, plan, content, runs, &prep, on_line, options, &mut fonts, top,
        );
        line.ellipsis = has_ellipsis;
        top += line.height;
        lines.push(line);
    }

    // Alignment needs the block width when there is no fixed width.
    let block_width = lines.iter().map(|l| l.width).fold(0.0, f32::max);
    let container = options.width.unwrap_or(block_width);
    for line in &mut lines {
        let free = (container - line.width).max(0.0);
        let x = match (options.align, line.direction) {
            (Align::Left, _)
            | (Align::Start | Align::Justify, Direction::LeftToRight)
            | (Align::End, Direction::RightToLeft) => 0.0,
            (Align::Right, _)
            | (Align::End, Direction::LeftToRight)
            | (Align::Start | Align::Justify, Direction::RightToLeft) => free,
            (Align::Center, _) => free / 2.0,
        };
        line.x = x;
        for glyph in line.runs.iter_mut().flat_map(|r| r.glyphs.iter_mut()) {
            glyph.x += x;
        }
        for atom in &mut line.atoms {
            atom.x += x;
        }
        for fragment in &mut line.boxes {
            fragment.shift(x);
        }
    }

    Ok(Layout {
        width: block_width,
        height: top,
        lines,
        truncated,
        missing,
    })
}

fn validate(options: &LayoutOptions) -> Result<(), Error> {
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
    Ok(())
}

/// What a run on a line is.
#[derive(Copy, Clone, Debug, PartialEq)]
enum RunKind {
    Text,
    Atom,
    Ellipsis,
}

/// A run of one span (or the ellipsis) before placement: glyphs in visual
/// order, or an atom as one glyph as wide as it.
#[derive(Clone, Debug)]
struct LineRun {
    kind: RunKind,
    /// The span; `None` for the ellipsis.
    span: Option<usize>,
    /// The id of the style's group ([`Prepared::group`]); unused for atoms.
    group: usize,
    font: usize,
    level: u8,
    range: Range<usize>,
    glyphs: Vec<Glyph>,
}

impl LineRun {
    fn width(&self) -> f32 {
        self.glyphs.iter().map(|g| g.x_advance).sum()
    }
}

/// Adds `spacing` after each cluster of `glyphs`, a run in visual order.
fn letter_space(glyphs: &mut [Glyph], spacing: f32) {
    if spacing == 0.0 {
        return;
    }
    let mut i = 0;
    while let Some(cluster) = glyphs.get(i).map(|g| g.cluster) {
        let mut last = i;
        while glyphs.get(last + 1).is_some_and(|g| g.cluster == cluster) {
            last += 1;
        }
        if let Some(g) = glyphs.get_mut(last) {
            g.x_advance += spacing;
        }
        i = last + 1;
    }
}

/// Shapes `range` (inside one paragraph) as one line: each group with its
/// own style, glyphs split back by span and box, letter spacing applied, and atoms
/// as runs of their own. Runs come out in text order.
fn shape_styled(
    prep: &Prepared<'_, '_>,
    boxes: &Boxes<'_>,
    text: &str,
    range: Range<usize>,
    bidi: &BidiParagraphs,
    missing: Option<&mut Vec<Range<usize>>>,
) -> Result<Vec<LineRun>, Error> {
    let first = prep.groups.partition_point(|g| g.range.end <= range.start);
    let segments: Vec<Segment<'_>> = prep
        .groups
        .get(first..)
        .unwrap_or_default()
        .iter()
        .take_while(|g| g.range.start < range.end)
        .map(|g| {
            let r = g.range.start.max(range.start)..g.range.end.min(range.end);
            Segment::new(r, g.style.stack, &g.shape)
        })
        .collect();
    let shaped = shape_segments(text, range.clone(), bidi, &segments)?;
    if let Some(missing) = missing {
        missing.extend(shaped.missing);
    }

    let mut out = Vec::with_capacity(shaped.runs.len());
    for run in shaped.runs {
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
    Ok(out)
}

/// Splits a shaped run of `group` at the ends of spans and boxes, by each
/// glyph's cluster, in text order; applies the group's letter spacing.
fn split_run(
    prep: &Prepared<'_, '_>,
    boxes: &Boxes<'_>,
    id: usize,
    run: otf_fonts_shape::GlyphRun,
    out: &mut Vec<LineRun>,
) {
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

/// A line before shaping.
#[derive(Clone, Debug)]
struct Plan {
    range: Range<usize>,
    /// Where the drawn content ends: before trailing spaces and breaks.
    content_end: usize,
    direction: Direction,
    /// The last line of its paragraph (not justified).
    last_in_paragraph: bool,
    ellipsis: bool,
    /// Index of the paragraph's [`Measure`].
    measure: usize,
}

/// Advance widths of a paragraph shaped as one line, summed by cluster, so
/// the width of any range is a subtraction.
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
        prep: &Prepared<'_, '_>,
        boxes: &Boxes<'_>,
        text: &str,
        para: Range<usize>,
        bidi: &BidiParagraphs,
        joined: &mut Vec<usize>,
    ) -> Result<Self, Error> {
        let mut by_byte = vec![0.0f32; para.len() + 1];
        let runs = shape_styled(prep, boxes, text, para.clone(), bidi, None)?;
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
        Ok(Self {
            start: para.start,
            prefix,
        })
    }

    /// The width of a line of the text from byte `a` to byte `b`, with the
    /// edges on it. Those that repeat on every line are not in `prefix`.
    fn width(&self, boxes: &Boxes<'_>, a: usize, b: usize) -> f32 {
        let at = |i: usize| {
            self.prefix
                .get(i.saturating_sub(self.start))
                .copied()
                .unwrap_or(0.0)
        };
        at(b) - at(a) + boxes.cloned_width(a, b)
    }
}

/// Measures every paragraph, and lists the places where a box starts or ends
/// inside a cluster of glyphs that text shapes across.
fn measure_all(
    prep: &Prepared<'_, '_>,
    boxes: &Boxes<'_>,
    text: &str,
    bidi: &BidiParagraphs,
) -> Result<(Vec<Measure>, Vec<usize>), Error> {
    let mut joined = Vec::new();
    let measures = bidi
        .paragraphs()
        .map(|(para, _)| Measure::new(prep, boxes, text, para, bidi, &mut joined))
        .collect::<Result<_, _>>()?;
    Ok((measures, joined))
}

/// Where `text[start..end]` ends without trailing whitespace and breaks.
fn visible_end(text: &str, start: usize, end: usize) -> usize {
    text.get(start..end).map_or(start, |s| {
        start + s.trim_end_matches(char::is_whitespace).len()
    })
}

#[allow(clippy::too_many_arguments)]
fn plan_paragraph(
    text: &str,
    para: &Range<usize>,
    direction: Direction,
    breaks: &[Break],
    graphemes: &[usize],
    measure: &Measure,
    boxes: &Boxes<'_>,
    measure_index: usize,
    max: Option<f32>,
    overflow_wrap: bool,
    plans: &mut Vec<Plan>,
) {
    let push = |plans: &mut Vec<Plan>, start: usize, end: usize| {
        plans.push(Plan {
            range: start..end,
            content_end: visible_end(text, start, end),
            direction,
            last_in_paragraph: end >= para.end,
            ellipsis: false,
            measure: measure_index,
        });
    };
    let first = breaks.partition_point(|b| b.pos <= para.start);
    let last = breaks.partition_point(|b| b.pos <= para.end);
    let candidates = breaks.get(first..last).unwrap_or_default();
    let fits = |start: usize, end: usize| {
        max.is_none_or(|m| {
            measure.width(boxes, start, visible_end(text, start, end)) <= m + EPSILON
        })
    };

    let mut start = para.start;
    let mut fit: Option<usize> = None;
    let mut i = 0;
    while let Some(b) = candidates.get(i) {
        if b.pos <= start {
            i += 1;
        } else if fits(start, b.pos) {
            if b.mandatory || b.pos >= para.end {
                push(plans, start, b.pos);
                start = b.pos;
                fit = None;
            } else {
                fit = Some(b.pos);
            }
            i += 1;
        } else if let Some(f) = fit.take() {
            // End the line at the last break that fitted, then try this
            // break again from there.
            push(plans, start, f);
            start = f;
        } else if overflow_wrap {
            // A word too wide on its own: break it between grapheme
            // clusters, keeping at least one per line.
            let lo = graphemes.partition_point(|&g| g <= start);
            let hi = graphemes.partition_point(|&g| g < b.pos);
            let inside = graphemes.get(lo..hi).unwrap_or_default();
            let cut = inside
                .iter()
                .copied()
                .take_while(|&g| fits(start, g))
                .last()
                .or(inside.first().copied());
            match cut {
                // Only spaces left before the break: they hang on this line
                // rather than make a line of their own.
                Some(g) if visible_end(text, g, b.pos) == g => {
                    push(plans, start, b.pos);
                    start = b.pos;
                    i += 1;
                }
                Some(g) => {
                    push(plans, start, g);
                    start = g;
                }
                None => {
                    push(plans, start, b.pos);
                    start = b.pos;
                    i += 1;
                }
            }
        } else {
            push(plans, start, b.pos);
            start = b.pos;
            i += 1;
        }
    }
    if start < para.end {
        push(plans, start, para.end);
    }
}

/// The latest grapheme boundary at or before `end` where the visible text
/// from `start` is at most `available` wide, for cutting before an
/// ellipsis. The result has trailing spaces trimmed.
fn fit_before(
    text: &str,
    graphemes: &[usize],
    measure: &Measure,
    boxes: &Boxes<'_>,
    start: usize,
    end: usize,
    available: f32,
) -> usize {
    let lo = graphemes.partition_point(|&g| g <= start);
    let hi = graphemes.partition_point(|&g| g <= end);
    graphemes
        .get(lo..hi)
        .unwrap_or_default()
        .iter()
        .rev()
        .map(|&g| visible_end(text, start, g))
        .find(|&g| measure.width(boxes, start, g) <= available + EPSILON)
        .unwrap_or(start)
}

/// What each group needs for placing: font metrics at its size (read once
/// per font), its tab width and its fonts' space glyphs.
struct FontCache<'p, 's, 'a> {
    prep: &'p Prepared<'s, 'a>,
    /// Per group id (the base style last), per font of its stack.
    metrics: Vec<Vec<Option<Option<Metrics>>>>,
    tab_widths: Vec<f32>,
}

impl<'p, 's, 'a> FontCache<'p, 's, 'a> {
    fn new(prep: &'p Prepared<'s, 'a>, tab_size: f32) -> Result<Self, Error> {
        let all = || prep.groups.iter().chain([&prep.base]);
        let mut tab_widths = Vec::with_capacity(prep.groups.len() + 1);
        for group in all() {
            tab_widths.push(tab_width(group, tab_size)?);
        }
        Ok(Self {
            prep,
            metrics: all().map(|g| vec![None; g.style.stack.len()]).collect(),
            tab_widths,
        })
    }

    fn metrics(&mut self, group: usize, font: usize) -> Option<Metrics> {
        if let Some(Some(m)) = self.metrics.get(group).and_then(|g| g.get(font)) {
            return *m;
        }
        let g = self.prep.group(group)?;
        let m = g
            .style
            .stack
            .get(font)
            .and_then(|s| s.font().metrics(g.style.size).ok());
        if let Some(slot) = self.metrics.get_mut(group).and_then(|g| g.get_mut(font)) {
            *slot = Some(m);
        }
        m
    }

    /// (ascent, descent as a positive distance, line gap) of a font of a
    /// group. A font without usable metrics counts as 0.8 em up and 0.2 em
    /// down.
    fn vertical(&mut self, group: usize, font: usize) -> (f32, f32, f32) {
        let size = self.prep.group(group).map_or(0.0, |g| g.style.size);
        self.metrics(group, font)
            .map_or((0.8 * size, 0.2 * size, 0.0), |m| {
                (m.ascent, -m.descent, m.line_gap)
            })
    }

    fn space_glyph(&self, group: usize, font: usize) -> Option<GlyphId> {
        self.prep
            .group(group)?
            .style
            .stack
            .get(font)?
            .font()
            .glyph_id(' ')
    }
}

/// The distance between tab stops: `tab_size` spaces of the group's first
/// font.
fn tab_width(group: &Group<'_>, tab_size: f32) -> Result<f32, Error> {
    let Some(first) = group.style.stack.first() else {
        return Ok(0.0);
    };
    let space: f32 = first
        .shape(" ", &group.shape)?
        .iter()
        .map(|g| g.x_advance)
        .sum();
    let space = if space > 0.0 {
        space
    } else {
        group.style.size / 4.0
    };
    Ok(space * tab_size)
}

/// Word separators that justification widens (CSS Text 3, §7.1).
fn is_word_separator(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '\u{00A0}' | '\u{1361}' | '\u{10100}' | '\u{10101}' | '\u{1039F}' | '\u{1091F}'
    )
}

/// The vertical extent of one piece of a line around the baseline.
#[derive(Copy, Clone, Debug)]
struct LineBox {
    above: f32,
    below: f32,
}

/// One style's text on a line, with one line height and baseline shift:
/// the box CSS gives an inline box. Its ascent and descent are its first
/// font's (CSS's first available font); with `line-height: normal`, also
/// every fallback font its text uses, as browsers do.
struct TextBox {
    group: usize,
    line_height: LineHeight,
    shift: BaselineShift,
    ascent: f32,
    descent: f32,
    gap: f32,
    /// How far its baseline sits above the line's.
    raise: f32,
}

/// A line's vertical layout from [`line_boxes`].
struct LineMetrics {
    /// The line box around the baseline.
    line: LineBox,
    /// The largest ascent and descent of the line's fonts (shifted) and
    /// atoms.
    ascent: f32,
    descent: f32,
    /// For each run (text or atom), how far its baseline sits above the
    /// line's.
    raises: Vec<f32>,
}

/// The line's height and baseline offset from its boxes, and its largest
/// ascent and descent. The boxes are the strut (the base style's first
/// font), each style's text with its own line height and baseline shift,
/// and each atom; an empty line adds the style of the span it starts in.
fn line_boxes(
    runs: &[LineRun],
    empty_span: usize,
    prep: &Prepared<'_, '_>,
    fonts: &mut FontCache<'_, '_, '_>,
) -> LineMetrics {
    let mut texts: Vec<TextBox> = Vec::new();
    // Each atom with its run's index.
    let mut atoms: Vec<(usize, Atom)> = Vec::new();
    // The fonts each box's text uses, for the line's ascent and descent.
    let mut used: Vec<(usize, usize, usize)> = Vec::new();
    // The text box of each run, if it has one.
    let mut run_box: Vec<Option<usize>> = Vec::with_capacity(runs.len());
    let mut add = |texts: &mut Vec<TextBox>,
                   used: &mut Vec<(usize, usize, usize)>,
                   group: usize,
                   line_height: LineHeight,
                   shift: BaselineShift,
                   font: usize| {
        let index = match texts
            .iter()
            .position(|t| t.group == group && t.line_height == line_height && t.shift == shift)
        {
            Some(i) => i,
            None => {
                // The first available font sets the box.
                let (a, d, gap) = fonts.vertical(group, 0);
                texts.push(TextBox {
                    group,
                    line_height,
                    shift,
                    ascent: a,
                    descent: d,
                    gap,
                    raise: 0.0,
                });
                used.push((texts.len() - 1, group, 0));
                texts.len() - 1
            }
        };
        if font != 0 && !used.contains(&(index, group, font)) {
            used.push((index, group, font));
            if line_height == LineHeight::Normal
                && let Some(t) = texts.get_mut(index)
            {
                let (a, d, gap) = fonts.vertical(group, font);
                t.ascent = t.ascent.max(a);
                t.descent = t.descent.max(d);
                t.gap = t.gap.max(gap);
            }
        }
        index
    };
    let span_style = |span: Option<usize>| {
        let style = span.and_then(|i| prep.spans.get(i)).and_then(Span::style);
        (
            style.map_or(prep.line_height, |s| prep.line_height_of(s)),
            style.map_or(BaselineShift::Baseline, |s| s.baseline_shift),
        )
    };
    // The strut: every line is at least as tall as the base style.
    add(
        &mut texts,
        &mut used,
        prep.base_id(),
        prep.line_height,
        BaselineShift::Baseline,
        0,
    );
    for (ri, run) in runs.iter().enumerate() {
        match run.kind {
            RunKind::Atom => {
                if let Some(atom) = run
                    .span
                    .and_then(|i| prep.spans.get(i))
                    .and_then(Span::as_atom)
                {
                    atoms.push((ri, *atom));
                }
                run_box.push(None);
            }
            RunKind::Text | RunKind::Ellipsis => {
                let (line_height, shift) = span_style(run.span);
                let i = add(
                    &mut texts,
                    &mut used,
                    run.group,
                    line_height,
                    shift,
                    run.font,
                );
                run_box.push(Some(i));
            }
        }
    }
    if runs.is_empty()
        && let Some(group) = prep.span_group.get(empty_span).copied().flatten()
    {
        let (line_height, shift) = span_style(Some(empty_span));
        add(&mut texts, &mut used, group, line_height, shift, 0);
    }

    // Baseline shifts, measured from the base style (CSS's parent box).
    let base_size = prep.base.style.size;
    let x_height = fonts
        .metrics(prep.base_id(), 0)
        .and_then(|m| m.x_height)
        .unwrap_or(base_size / 2.0);
    // How far a box `ascent` up and `descent` down rises: the same rules
    // for text and atoms.
    let raise_of = |shift: BaselineShift, ascent: f32, descent: f32| match shift {
        BaselineShift::Baseline => 0.0,
        BaselineShift::Sub => -(base_size / 5.0 + 1.0),
        BaselineShift::Super => base_size / 3.0 + 1.0,
        BaselineShift::Middle => x_height / 2.0 - (ascent - descent) / 2.0,
        BaselineShift::Length(v) => v,
    };
    for t in &mut texts {
        t.raise = raise_of(t.shift, t.ascent, t.descent);
    }

    let (mut ascent, mut descent) = (0.0f32, 0.0f32);
    let mut line: Option<LineBox> = None;
    let mut include = |b: LineBox| {
        line = Some(line.map_or(b, |l| LineBox {
            above: l.above.max(b.above),
            below: l.below.max(b.below),
        }));
    };
    for t in &texts {
        let size = prep.group(t.group).map_or(0.0, |g| g.style.size);
        let (a, d) = (t.ascent, t.descent);
        let height = match t.line_height {
            LineHeight::Normal => a + d + t.gap,
            LineHeight::Relative(f) => f * size,
            LineHeight::Fixed(h) => h,
        };
        // CSS half-leading: the difference shared above and below.
        let half = (height - (a + d)) / 2.0;
        include(LineBox {
            above: half + a + t.raise,
            below: height - (half + a) - t.raise,
        });
    }
    for &(i, group, font) in &used {
        let raise = texts.get(i).map_or(0.0, |t| t.raise);
        let (a, d, _) = fonts.vertical(group, font);
        ascent = ascent.max(a + raise);
        descent = descent.max(d - raise);
    }
    let mut atom_raises = Vec::with_capacity(atoms.len());
    for (ri, atom) in &atoms {
        let raise = raise_of(atom.baseline_shift, atom.ascent, atom.descent);
        let b = LineBox {
            above: atom.ascent + raise,
            below: atom.descent - raise,
        };
        include(b);
        ascent = ascent.max(b.above);
        descent = descent.max(b.below);
        atom_raises.push((*ri, raise));
    }
    let line = line.unwrap_or(LineBox {
        above: 0.0,
        below: 0.0,
    });
    let mut raises: Vec<f32> = run_box
        .iter()
        .map(|i| i.and_then(|i| texts.get(i)).map_or(0.0, |t| t.raise))
        .collect();
    for (ri, raise) in atom_raises {
        if let Some(slot) = raises.get_mut(ri) {
            *slot = raise;
        }
    }
    LineMetrics {
        line,
        ascent,
        descent,
        raises,
    }
}

/// An item of a line in visual order: a run, or the left or right end of a
/// box fragment, by its index.
#[derive(Copy, Clone, Debug)]
enum Item {
    Run(usize),
    Open(usize),
    Close(usize),
}

/// The line's runs and the ends of its boxes, left to right, and the
/// fragments of `boxes` (those on the line, outer before inner), not placed
/// yet. Each edge goes on the box's outermost piece on the side of the
/// paragraph's start or end.
fn visual_items(
    runs: &[LineRun],
    order: &[usize],
    content: &Range<usize>,
    boxes: &[&Ordered<'_>],
    rtl: bool,
) -> (Vec<Item>, Vec<BoxFragment>) {
    if boxes.is_empty() {
        return (order.iter().map(|&ri| Item::Run(ri)).collect(), Vec::new());
    }
    let mut fragments = Vec::new();
    let mut before: Vec<Vec<usize>> = vec![Vec::new(); order.len()];
    let mut after: Vec<Vec<usize>> = vec![Vec::new(); order.len()];
    // The runs in the paragraph's text come first and in text order, so a
    // box's are together.
    let text_runs = runs
        .iter()
        .take_while(|r| r.kind != RunKind::Ellipsis)
        .count();
    let text_runs = runs.get(..text_runs).unwrap_or_default();
    let mut visual = vec![0; runs.len()];
    for (v, &ri) in order.iter().enumerate() {
        if let Some(slot) = visual.get_mut(ri) {
            *slot = v;
        }
    }
    for b in boxes {
        let range = &b.inline.range;
        let first = text_runs.partition_point(|r| r.range.start < range.start.max(content.start));
        let last = text_runs.partition_point(|r| r.range.start < range.end);
        // Should its text have joined a cluster that starts before it, the
        // run holding that stands for the box.
        let places = if first < last {
            first..last
        } else {
            first.saturating_sub(1)..first.max(1)
        };
        let mut places = visual.get(places).unwrap_or_default().to_vec();
        places.sort_unstable();
        let mut pieces: Vec<(usize, usize)> = Vec::new();
        for v in places {
            match pieces.last_mut() {
                Some((_, end)) if *end + 1 == v => *end = v,
                _ => pieces.push((v, v)),
            }
        }
        let (start, end) = b.edges_on(content);
        let start = start.then_some((EdgeSide::Start, b.inline.start));
        let end = end.then_some((EdgeSide::End, b.inline.end));
        let (on_left, on_right) = if rtl { (end, start) } else { (start, end) };
        let edge = |on: Option<(EdgeSide, InlineEdge)>, left| {
            on.map(|(side, edge)| PositionedEdge {
                side,
                x: 0.0,
                edge,
                left,
            })
        };
        let count = pieces.len();
        for (i, (from, to)) in pieces.into_iter().enumerate() {
            let id = fragments.len();
            fragments.push(BoxFragment {
                index: b.index,
                x: 0.0,
                width: 0.0,
                left: edge(on_left.filter(|_| i == 0), true),
                right: edge(on_right.filter(|_| i + 1 == count), false),
            });
            if let (Some(b), Some(a)) = (before.get_mut(from), after.get_mut(to)) {
                b.push(id);
                a.push(id);
            }
        }
    }
    let mut items = Vec::with_capacity(order.len() + 2 * fragments.len());
    for ((&ri, opens), closes) in order.iter().zip(before).zip(after) {
        // Outer boxes open first and close last.
        items.extend(opens.into_iter().map(Item::Open));
        items.push(Item::Run(ri));
        items.extend(closes.into_iter().rev().map(Item::Close));
    }
    (items, fragments)
}

fn edge_width(edge: Option<&PositionedEdge>) -> f32 {
    edge.map_or(0.0, |e| e.edge.width())
}

/// Places one line's runs and boxes at the left edge; alignment shifts it later.
#[allow(clippy::too_many_arguments)]
fn place_line(
    text: &str,
    plan: &Plan,
    content: Range<usize>,
    runs: Vec<LineRun>,
    prep: &Prepared<'_, '_>,
    boxes: &[&Ordered<'_>],
    options: &LayoutOptions,
    fonts: &mut FontCache<'_, '_, '_>,
    top: f32,
) -> Line {
    let char_at = |cluster: u32| {
        text.get(cluster as usize..)
            .and_then(|s| s.chars().next())
            .unwrap_or('\0')
    };

    // Vertical metrics: an empty line takes the style of the span it
    // starts in.
    let empty_span = prep.span_at(plan.range.start);
    let metrics = line_boxes(&runs, empty_span, prep, fonts);
    let height = metrics.line.above + metrics.line.below;
    let baseline = top + metrics.line.above;

    // Runs and boxes in visual order; advances, with tab stops applied.
    let levels: Vec<u8> = runs.iter().map(|r| r.level).collect();
    let order = visual_order(&levels);
    let rtl = plan.direction == Direction::RightToLeft;
    let (items, mut fragments) = visual_items(&runs, &order, &content, boxes, rtl);
    let mut advances: Vec<Vec<f32>> = runs
        .iter()
        .map(|r| r.glyphs.iter().map(|g| g.x_advance).collect())
        .collect();
    let mut pen = 0.0f32;
    for item in &items {
        let ri = match *item {
            Item::Run(ri) => ri,
            Item::Open(id) => {
                pen += edge_width(fragments.get(id).and_then(|f| f.left.as_ref()));
                continue;
            }
            Item::Close(id) => {
                pen += edge_width(fragments.get(id).and_then(|f| f.right.as_ref()));
                continue;
            }
        };
        let (Some(run), Some(adv)) = (runs.get(ri), advances.get_mut(ri)) else {
            continue;
        };
        let tab = fonts.tab_widths.get(run.group).copied().unwrap_or(0.0);
        for (g, a) in run.glyphs.iter().zip(adv.iter_mut()) {
            if run.kind == RunKind::Text && tab > 0.0 && char_at(g.cluster) == '\t' {
                *a = tab - pen.rem_euclid(tab);
            }
            pen += *a;
        }
    }
    let natural = pen;

    // Justification: widen word separators on all but a paragraph's last
    // line, never on a line with an ellipsis.
    let mut extra = 0.0;
    if options.align == Align::Justify
        && let Some(width) = options.width
        && !plan.last_in_paragraph
        && !plan.ellipsis
        && width > natural
    {
        let spaces = runs
            .iter()
            .filter(|r| r.kind == RunKind::Text)
            .flat_map(|r| &r.glyphs)
            .filter(|g| is_word_separator(char_at(g.cluster)))
            .count();
        if spaces > 0 {
            extra = (width - natural) / spaces as f32;
        }
    }

    let mut out = Vec::with_capacity(runs.len());
    let mut atoms = Vec::new();
    let mut pen = 0.0f32;
    for item in items {
        let ri = match item {
            Item::Run(ri) => ri,
            Item::Open(id) => {
                if let Some(f) = fragments.get_mut(id) {
                    f.x = pen;
                    if let Some(e) = &mut f.left {
                        e.x = pen;
                    }
                    pen += edge_width(f.left.as_ref());
                }
                continue;
            }
            Item::Close(id) => {
                if let Some(f) = fragments.get_mut(id) {
                    if let Some(e) = &mut f.right {
                        e.x = pen;
                    }
                    pen += edge_width(f.right.as_ref());
                    f.width = pen - f.x;
                }
                continue;
            }
        };
        let (Some(run), Some(adv)) = (runs.get(ri), advances.get(ri)) else {
            continue;
        };
        if run.kind == RunKind::Atom {
            if let Some((span, atom)) = run
                .span
                .and_then(|i| Some((i, prep.spans.get(i)?.as_atom()?)))
            {
                atoms.push(PositionedAtom {
                    span,
                    range: run.range.clone(),
                    level: run.level,
                    x: pen,
                    baseline: baseline - metrics.raises.get(ri).copied().unwrap_or(0.0),
                    width: atom.width,
                    ascent: atom.ascent,
                    descent: atom.descent,
                });
            }
            pen += adv.iter().sum::<f32>();
            continue;
        }
        let is_ellipsis = run.kind == RunKind::Ellipsis;
        let run_baseline = baseline - metrics.raises.get(ri).copied().unwrap_or(0.0);
        let space = fonts.space_glyph(run.group, run.font);
        let font_metrics = fonts.metrics(run.group, run.font);
        let mut glyphs = Vec::with_capacity(run.glyphs.len());
        for (g, &a) in run.glyphs.iter().zip(adv) {
            let a = if !is_ellipsis && extra > 0.0 && is_word_separator(char_at(g.cluster)) {
                a + extra
            } else {
                a
            };
            // Shapers give a tab `.notdef`, as HarfBuzz does; it is drawn
            // as the font's space glyph instead, so it never shows as a box.
            let id = if !is_ellipsis && char_at(g.cluster) == '\t' {
                space.unwrap_or(g.id)
            } else {
                g.id
            };
            glyphs.push(PositionedGlyph {
                id,
                cluster: if is_ellipsis {
                    content.end as u32
                } else {
                    g.cluster
                },
                x: pen + g.x_offset,
                y: run_baseline - g.y_offset,
                advance: a,
            });
            pen += a;
        }
        out.push(PositionedRun {
            font: run.font,
            span: run.span,
            level: run.level,
            baseline: run_baseline,
            range: if is_ellipsis {
                content.end..content.end
            } else {
                run.range.clone()
            },
            ellipsis: is_ellipsis,
            underline: font_metrics.and_then(|m| m.underline),
            strikeout: font_metrics.and_then(|m| m.strikeout),
            glyphs,
        });
    }

    Line {
        range: plan.range.clone(),
        content,
        runs: out,
        atoms,
        boxes: fragments,
        direction: plan.direction,
        x: 0.0,
        width: pen,
        top,
        baseline,
        height,
        ascent: metrics.ascent,
        descent: metrics.descent,
        ellipsis: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(cluster: u32) -> Glyph {
        Glyph {
            id: GlyphId(1),
            cluster,
            x_advance: 10.0,
            y_advance: 0.0,
            x_offset: 0.0,
            y_offset: 0.0,
            unsafe_to_break: false,
        }
    }

    #[test]
    fn letter_spacing_is_once_per_cluster() {
        // A two-glyph cluster (a base and its mark) gets the spacing once,
        // on its last glyph.
        let mut glyphs = vec![glyph(0), glyph(1), glyph(1), glyph(3)];
        letter_space(&mut glyphs, 2.0);
        let advances: Vec<f32> = glyphs.iter().map(|g| g.x_advance).collect();
        assert_eq!(advances, [12.0, 10.0, 12.0, 12.0]);
        let mut none: Vec<Glyph> = Vec::new();
        letter_space(&mut none, 2.0);
    }
}
