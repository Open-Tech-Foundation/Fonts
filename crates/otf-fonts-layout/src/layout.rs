//! Breaking paragraphs into lines and placing their glyphs.

use core::ops::Range;

use icu_segmenter::GraphemeClusterSegmenter;
use otf_fonts_core::GlyphId;
use otf_fonts_shape::bidi::visual_order;
use otf_fonts_shape::{
    BidiParagraphs, Direction, GlyphRun, ShapeOptions, Shaper, shape_line, shape_text,
};

use crate::breaks::{Break, break_opportunities};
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
    /// The paragraph's direction.
    pub direction: Direction,
    /// Left edge of the line's content.
    pub x: f32,
    /// Width of the content (and ellipsis).
    pub width: f32,
    /// Top of the line box.
    pub top: f32,
    /// The baseline glyphs sit on.
    pub baseline: f32,
    /// Height of the line box.
    pub height: f32,
    /// The largest ascent among the line's fonts.
    pub ascent: f32,
    /// The largest descent among the line's fonts, as a positive distance
    /// below the baseline.
    pub descent: f32,
    /// The line ends with an ellipsis.
    pub ellipsis: bool,
}

/// A run of glyphs from one font, placed on its line.
#[derive(Clone, Debug, PartialEq)]
pub struct PositionedRun {
    /// Index of the font in the stack.
    pub font: usize,
    /// The bidi level: odd runs are right to left.
    pub level: u8,
    /// The text the run covers; empty for the ellipsis.
    pub range: Range<usize>,
    /// This run is the ellipsis, not text from the paragraph.
    pub ellipsis: bool,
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
    /// The space the glyph takes on the line, after tabs and justification.
    pub advance: f32,
}

impl Layout {
    /// Every glyph with the index of its font, in drawing order.
    pub fn glyphs(&self) -> impl Iterator<Item = (usize, &PositionedGlyph)> + '_ {
        self.lines
            .iter()
            .flat_map(|line| &line.runs)
            .flat_map(|run| run.glyphs.iter().map(move |g| (run.font, g)))
    }

    /// Every glyph with the index of its font and the text it stands for, in
    /// drawing order: what a PDF `ToUnicode` map, or the glyph set of a font
    /// subset, needs. `text` is the text that was laid out.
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

/// Lays out `text` with fallback across `stack`, in order of preference.
///
/// The text is split into paragraphs at hard breaks, each paragraph into
/// lines at UAX #14 break opportunities so that each line fits
/// `options.width`, and each line is shaped and reordered for display on its
/// own (bidi rules L1 and L2 per line). Spaces at the end of a line hang
/// outside the width. A word wider than the line on its own breaks between
/// grapheme clusters if `options.break_words` is set.
pub fn layout(stack: &[Shaper], text: &str, options: &LayoutOptions) -> Result<Layout, Error> {
    validate(options)?;
    if stack.is_empty() {
        return Err(otf_fonts_shape::Error::NoFonts.into());
    }
    let shape = &options.shape;
    let bidi = BidiParagraphs::new(text, shape.direction);
    let breaks = break_opportunities(text);
    let graphemes: Vec<usize> = GraphemeClusterSegmenter::new().segment_str(text).collect();

    // Plan the lines of every paragraph.
    let mut measures = Vec::new();
    let mut plans: Vec<Plan> = Vec::new();
    for (para, direction) in bidi.paragraphs() {
        let measure = Measure::new(stack, text, para.clone(), &bidi, shape)?;
        let max = if options.wrap { options.width } else { None };
        plan_paragraph(
            text,
            &para,
            direction,
            &breaks,
            &graphemes,
            &measure,
            measures.len(),
            max,
            options.break_words,
            &mut plans,
        );
        measures.push(measure);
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
            if measure
                .is_some_and(|m| m.width(plan.range.start, plan.content_end) > width + EPSILON)
            {
                plan.ellipsis = true;
                truncated = true;
            }
        }
    }

    let mut metrics = MetricsCache::new(stack, shape.size);
    let tab_width = tab_width(stack, shape, options.tab_size)?;
    // Shapers give a tab `.notdef`, as HarfBuzz does; it is drawn as each
    // font's space glyph instead, so it never shows as a box.
    let space_glyphs: Vec<Option<GlyphId>> = stack.iter().map(|s| s.font().glyph_id(' ')).collect();
    let mut lines = Vec::with_capacity(plans.len());
    let mut missing = Vec::new();
    let mut top = 0.0;
    for plan in &plans {
        let mut content_end = plan.content_end;
        let mut ellipsis_runs = Vec::new();
        if plan.ellipsis
            && let Some(mark) = options.ellipsis.as_deref().filter(|m| !m.is_empty())
        {
            let mark_options = shape.clone().direction(plan.direction);
            let shaped = shape_text(stack, mark, &mark_options)?;
            if let (Some(width), Some(measure)) = (options.width, measures.get(plan.measure)) {
                let available = width - shaped.width();
                content_end = fit_before(
                    text,
                    &graphemes,
                    measure,
                    plan.range.start,
                    content_end,
                    available,
                );
            }
            ellipsis_runs = shaped.runs;
        }
        let content = plan.range.start..content_end;
        let shaped = if content.is_empty() {
            None
        } else {
            Some(shape_line(stack, text, content.clone(), &bidi, shape)?)
        };
        let mut runs: Vec<(GlyphRun, bool)> = Vec::new();
        if let Some(shaped) = shaped {
            missing.extend(shaped.missing);
            runs.extend(shaped.runs.into_iter().map(|r| (r, false)));
        }
        let has_ellipsis = !ellipsis_runs.is_empty();
        runs.extend(ellipsis_runs.into_iter().map(|r| (r, true)));

        let mut line = place_line(
            text,
            plan,
            content,
            runs,
            tab_width,
            &space_glyphs,
            options,
            &mut metrics,
            top,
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
    fn new(
        stack: &[Shaper],
        text: &str,
        para: Range<usize>,
        bidi: &BidiParagraphs,
        options: &ShapeOptions,
    ) -> Result<Self, Error> {
        let mut by_byte = vec![0.0f32; para.len() + 1];
        let shaped = shape_line(stack, text, para.clone(), bidi, options)?;
        for glyph in shaped.runs.iter().flat_map(|r| &r.glyphs) {
            let i = (glyph.cluster as usize).saturating_sub(para.start);
            if let Some(slot) = by_byte.get_mut(i) {
                *slot += glyph.x_advance;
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

    /// The width of the text from byte `a` to byte `b`.
    fn width(&self, a: usize, b: usize) -> f32 {
        let at = |i: usize| {
            self.prefix
                .get(i.saturating_sub(self.start))
                .copied()
                .unwrap_or(0.0)
        };
        at(b) - at(a)
    }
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
    measure_index: usize,
    max: Option<f32>,
    break_words: bool,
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
        max.is_none_or(|m| measure.width(start, visible_end(text, start, end)) <= m + EPSILON)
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
        } else if break_words {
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
        .find(|&g| measure.width(start, g) <= available + EPSILON)
        .unwrap_or(start)
}

/// Font metrics at the layout size, read once per font.
struct MetricsCache<'a> {
    stack: &'a [Shaper],
    size: f32,
    cache: Vec<Option<(f32, f32, f32)>>,
}

impl<'a> MetricsCache<'a> {
    fn new(stack: &'a [Shaper], size: f32) -> Self {
        Self {
            stack,
            size,
            cache: vec![None; stack.len()],
        }
    }

    /// (ascent, descent as a positive distance, line gap) of font `i`. A
    /// font without usable metrics counts as 0.8 em up and 0.2 em down.
    fn get(&mut self, i: usize) -> (f32, f32, f32) {
        if let Some(Some(m)) = self.cache.get(i) {
            return *m;
        }
        let m = self
            .stack
            .get(i)
            .and_then(|s| s.font().metrics(self.size).ok())
            .map_or((0.8 * self.size, 0.2 * self.size, 0.0), |m| {
                (m.ascent, -m.descent, m.line_gap)
            });
        if let Some(slot) = self.cache.get_mut(i) {
            *slot = Some(m);
        }
        m
    }
}

/// The distance between tab stops: `tab_size` spaces of the first font.
fn tab_width(stack: &[Shaper], shape: &ShapeOptions, tab_size: f32) -> Result<f32, Error> {
    let Some(first) = stack.first() else {
        return Ok(0.0);
    };
    let space: f32 = first.shape(" ", shape)?.iter().map(|g| g.x_advance).sum();
    let space = if space > 0.0 { space } else { shape.size / 4.0 };
    Ok(space * tab_size)
}

/// Word separators that justification widens (CSS Text 3, §7.1).
fn is_word_separator(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '\u{00A0}' | '\u{1361}' | '\u{10100}' | '\u{10101}' | '\u{1039F}' | '\u{1091F}'
    )
}

/// Shapes and places one line's runs at the left edge; alignment shifts it
/// later.
#[allow(clippy::too_many_arguments)]
fn place_line(
    text: &str,
    plan: &Plan,
    content: Range<usize>,
    runs: Vec<(GlyphRun, bool)>,
    tab_width: f32,
    space_glyphs: &[Option<GlyphId>],
    options: &LayoutOptions,
    metrics: &mut MetricsCache<'_>,
    top: f32,
) -> Line {
    let char_at = |cluster: u32| {
        text.get(cluster as usize..)
            .and_then(|s| s.chars().next())
            .unwrap_or('\0')
    };

    // Vertical metrics from the fonts on the line (the first font for an
    // empty line).
    let mut fonts: Vec<usize> = runs.iter().map(|(r, _)| r.font).collect();
    if fonts.is_empty() {
        fonts.push(0);
    }
    let (mut ascent, mut descent, mut gap) = (0.0f32, 0.0f32, 0.0f32);
    for &f in &fonts {
        let (a, d, g) = metrics.get(f);
        ascent = ascent.max(a);
        descent = descent.max(d);
        gap = gap.max(g);
    }
    let size = options.shape.size;
    let height = match options.line_height {
        LineHeight::Normal => ascent + descent + gap,
        LineHeight::Relative(f) => f * size,
        LineHeight::Fixed(h) => h,
    };
    let baseline = top + (height - (ascent + descent)) / 2.0 + ascent;

    // Advances, with tab stops applied in visual order.
    let levels: Vec<u8> = runs.iter().map(|(r, _)| r.level).collect();
    let order = visual_order(&levels);
    let mut advances: Vec<Vec<f32>> = runs
        .iter()
        .map(|(r, _)| r.glyphs.iter().map(|g| g.x_advance).collect())
        .collect();
    let mut pen = 0.0f32;
    for &ri in &order {
        let (Some((run, is_ellipsis)), Some(adv)) = (runs.get(ri), advances.get_mut(ri)) else {
            continue;
        };
        for (g, a) in run.glyphs.iter().zip(adv.iter_mut()) {
            if !is_ellipsis && tab_width > 0.0 && char_at(g.cluster) == '\t' {
                *a = tab_width - pen.rem_euclid(tab_width);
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
            .flat_map(|(r, _)| &r.glyphs)
            .filter(|g| is_word_separator(char_at(g.cluster)))
            .count();
        if spaces > 0 {
            extra = (width - natural) / spaces as f32;
        }
    }

    let mut out = Vec::with_capacity(runs.len());
    let mut pen = 0.0f32;
    let mut positioned: Vec<Option<PositionedRun>> = vec![None; runs.len()];
    for &ri in &order {
        let (Some((run, is_ellipsis)), Some(adv)) = (runs.get(ri), advances.get(ri)) else {
            continue;
        };
        let mut glyphs = Vec::with_capacity(run.glyphs.len());
        for (g, &a) in run.glyphs.iter().zip(adv) {
            let a = if !is_ellipsis && extra > 0.0 && is_word_separator(char_at(g.cluster)) {
                a + extra
            } else {
                a
            };
            let id = if !is_ellipsis && char_at(g.cluster) == '\t' {
                space_glyphs
                    .get(run.font)
                    .copied()
                    .flatten()
                    .unwrap_or(g.id)
            } else {
                g.id
            };
            glyphs.push(PositionedGlyph {
                id,
                cluster: if *is_ellipsis {
                    content.end as u32
                } else {
                    g.cluster
                },
                x: pen + g.x_offset,
                y: baseline - g.y_offset,
                advance: a,
            });
            pen += a;
        }
        if let Some(slot) = positioned.get_mut(ri) {
            *slot = Some(PositionedRun {
                font: run.font,
                level: run.level,
                range: if *is_ellipsis {
                    content.end..content.end
                } else {
                    run.range.clone()
                },
                ellipsis: *is_ellipsis,
                glyphs,
            });
        }
    }
    for &ri in &order {
        if let Some(Some(run)) = positioned.get_mut(ri).map(Option::take) {
            out.push(run);
        }
    }

    Line {
        range: plan.range.clone(),
        content,
        runs: out,
        direction: plan.direction,
        x: 0.0,
        width: pen,
        top,
        baseline,
        height,
        ascent,
        descent,
        ellipsis: false,
    }
}
