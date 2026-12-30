//! Laid-out text, and placing the glyphs of a line.

use core::ops::Range;
use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};

use otf_fonts_core::{Decoration, GlyphId, Metrics};
use otf_fonts_shape::bidi::visual_order;
use otf_fonts_shape::{Direction, Glyph, Shaper};

use crate::boxes::{InlineBox, InlineEdge, Ordered};
use crate::metrics::{WholePixelMetrics, extent};
use crate::paragraph::{self, EPSILON, Paragraph};
use crate::spans::{Atom, BaselineShift, Group, NEAR, Prepared, Span, Style};
use crate::{Align, Error, LayoutOptions, LineHeight};

/// A laid-out block of text: lines from top to bottom.
///
/// Coordinates are in the units of the font size, with the origin at the
/// top left of the block and y growing downwards, as in a canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// The lines, top to bottom.
    pub lines: Vec<Line>,
    /// The widest line's width (content and any ellipsis, without spaces that
    /// hang, and with the first line's indent).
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
    /// The part of [`range`](Self::range) that is drawn: without the break and
    /// without any text an ellipsis replaced. It starts later than the range
    /// where a box starts with the spaces the line before wrapped at, and its
    /// start edge had no room there. Whether it has the spaces at the
    /// end is up to [`WhiteSpace`](crate::WhiteSpace).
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
    /// Left edge of the line's content. A line too wide for its width starts
    /// at its paragraph's start and overflows at the end, whatever the
    /// alignment: in right-to-left text, to the left.
    pub x: f32,
    /// Width of the content (and ellipsis), without the part of its spaces that
    /// hangs: all of them where the line wraps. Those glyphs are outside of it, after its end.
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
/// In a left-to-right box the start edge sits left of its leftmost piece on the
/// line and the end edge right of its rightmost, and in a right-to-left one the
/// other way round (CSS 2.1 §8.6). A box is in the paragraph's direction, or in
/// its own [`direction`](InlineBox::direction). A box whose text bidi
/// reordering pulls apart has a fragment for each piece.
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
/// grapheme clusters unless `options.overflow_wrap` is `Normal`. `options.word_break`
/// adds or removes break opportunities between letters.
///
/// This is [`layout_spans`] with one span over the whole text, in the same
/// style as the base.
pub fn layout(stack: &[Shaper], text: &str, options: &LayoutOptions) -> Result<Layout, Error> {
    paragraph::validate(options)?;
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
/// end edge after it, on the start and end sides of the box's
/// [`direction`](InlineBox::direction) or else the paragraph's, and no line
/// break separates an edge from the box's first or its last visible character.
/// A box that wraps has its edges once, or with
/// [`DecorationBreak::Clone`](crate::DecorationBreak::Clone) on every line
/// that shows some of it, a line cut by the ellipsis included. An empty line
/// inside a box shows a piece of it, too; a line where only spaces at the
/// start or end of the box fall does not. [`Line::boxes`] gives every box on
/// each line, ready to paint. An empty box with edges has a line even where
/// there is no text for one: in empty text, and after a hard break that ends
/// the text. That line's range is empty.
///
/// For lines that differ in width, such as beside a float, take them one at a
/// time from a [`Paragraph`], which this is a loop over.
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
    // One limit for both.
    let work = options.work();
    Paragraph::prepare(text, base, spans, boxes, options, &work)?.layout(&work)
}

/// What a run on a line is.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum RunKind {
    Text,
    Atom,
    Ellipsis,
    /// The place of a box without any text on the line, by its index in the
    /// list of the line's boxes. It has no glyphs.
    Box(usize),
}

/// A run of one span (or the ellipsis) before placement: glyphs in visual
/// order, or an atom as one glyph as wide as it.
#[derive(Clone, Debug)]
pub(crate) struct LineRun {
    pub kind: RunKind,
    /// The span; `None` for the ellipsis.
    pub span: Option<usize>,
    /// The id of the style's group ([`Prepared::group`]); unused for atoms.
    pub group: usize,
    pub font: usize,
    pub level: u8,
    pub range: Range<usize>,
    pub glyphs: Vec<Glyph>,
}

impl LineRun {
    /// The place, at byte `at` and a bidi level, of the line's box `index`.
    pub fn of_box(index: usize, at: usize, level: u8) -> Self {
        Self {
            kind: RunKind::Box(index),
            span: None,
            group: usize::MAX,
            font: 0,
            level,
            range: at..at,
            glyphs: Vec::new(),
        }
    }

    pub fn width(&self) -> f32 {
        self.glyphs.iter().map(|g| g.x_advance).sum()
    }
}

/// Adds `spacing` after each cluster of `glyphs`, a run in visual order.
pub(crate) fn letter_space(glyphs: &mut [Glyph], spacing: f32) {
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

/// Adds `spacing` after each word separator of `glyphs`, a run of `text` in
/// visual order.
pub(crate) fn word_space(text: &str, glyphs: &mut [Glyph], spacing: f32) {
    if spacing == 0.0 {
        return;
    }
    let mut glyphs = glyphs.iter_mut().peekable();
    while let Some(g) = glyphs.next() {
        let last = glyphs.peek().is_none_or(|next| next.cluster != g.cluster);
        let mut rest = text.get(g.cluster as usize..).unwrap_or_default().chars();
        if last && rest.next().is_some_and(is_word_separator) {
            g.x_advance += spacing;
        }
    }
}

/// The byte offset and the advance of each of `glyphs`, a run of `text` in one
/// style, with the letter and the word spacing that [`letter_space`] and
/// [`word_space`] add.
pub(crate) fn spaced_advances<'g>(
    text: &'g str,
    glyphs: &'g [Glyph],
    (letter, word): (f32, f32),
) -> impl Iterator<Item = (usize, f32)> + 'g {
    glyphs.iter().enumerate().map(move |(i, g)| {
        let at = g.cluster as usize;
        let mut advance = g.x_advance;
        if (letter != 0.0 || word != 0.0)
            && glyphs
                .get(i + 1)
                .is_none_or(|next| next.cluster != g.cluster)
        {
            if letter != 0.0 {
                advance += letter;
            }
            let mut rest = text.get(at..).unwrap_or_default().chars();
            if word != 0.0 && rest.next().is_some_and(is_word_separator) {
                advance += word;
            }
        }
        (at, advance)
    })
}

/// What each group needs for placing. Groups close by with the same fonts and
/// options share it.
#[derive(Clone, Debug)]
pub(crate) struct Fonts {
    /// The place in `looks` of each group's, by its id (the base style last).
    of: Vec<usize>,
    looks: Vec<Look>,
}

#[derive(Clone, Debug)]
struct Look {
    /// Per font of the stack, read when a line first uses it.
    metrics: Vec<OnceLock<Option<Metrics>>>,
    /// The distance between tab stops, if the text has tabs.
    tab_width: f32,
}

impl Fonts {
    pub fn new(text: &str, prep: &Prepared<'_>, tab_size: f32) -> Result<Self, Error> {
        let has_tabs = text.contains('\t');
        let mut new = Self {
            of: Vec::with_capacity(prep.groups.len() + 1),
            looks: Vec::new(),
        };
        // The latest groups with a look of their own.
        let mut near: VecDeque<(&Group<'_>, usize)> = VecDeque::new();
        for group in prep.groups.iter().chain([&prep.base]) {
            let alike = near.iter().find(|(g, _)| {
                core::ptr::eq(g.style.stack, group.style.stack)
                    && Arc::ptr_eq(&g.shape, &group.shape)
            });
            let look = match alike {
                Some(&(_, look)) => look,
                None => {
                    new.looks.push(Look {
                        metrics: vec![OnceLock::new(); group.style.stack.len()],
                        tab_width: match has_tabs {
                            true => tab_width(group, tab_size, prep.base.style.word_spacing)?,
                            false => 0.0,
                        },
                    });
                    near.truncate(NEAR - 1);
                    near.push_front((group, new.looks.len() - 1));
                    new.looks.len() - 1
                }
            };
            new.of.push(look);
        }
        Ok(new)
    }

    fn look(&self, group: usize) -> Option<&Look> {
        self.looks.get(*self.of.get(group)?)
    }
}

/// [`Fonts`] with the groups they are of.
struct FontCache<'p, 'a> {
    prep: &'p Prepared<'a>,
    fonts: &'p Fonts,
}

impl FontCache<'_, '_> {
    fn metrics(&self, group: usize, font: usize) -> Option<Metrics> {
        let cached = self.fonts.look(group)?.metrics.get(font)?;
        *cached.get_or_init(|| {
            let style = &self.prep.group(group)?.style;
            style.stack.get(font)?.font().metrics(style.size).ok()
        })
    }

    fn tab_width(&self, group: usize) -> f32 {
        self.fonts.look(group).map_or(0.0, |look| look.tab_width)
    }

    /// (ascent, descent as a positive distance, line gap) of a font of a
    /// group, not rounded.
    fn exact(&self, group: usize, font: usize) -> (f32, f32, f32) {
        extent(self.metrics(group, font).as_ref(), self.size(group))
    }

    fn size(&self, group: usize) -> f32 {
        self.prep.group(group).map_or(0.0, |g| g.style.size)
    }

    /// The ascent and the descent of a font of a group.
    fn vertical(&self, group: usize, font: usize) -> (f32, f32) {
        let exact = self.exact(group, font);
        if self.prep.whole_pixels {
            let whole = WholePixelMetrics::rounded(exact, self.size(group));
            return (whole.ascent, whole.descent);
        }
        (exact.0, exact.1)
    }

    /// (above, below, gap) of the baseline for the box of a font's text. With
    /// whole pixels that is with the space `line_height` adds, for each font
    /// on its own, as in Chrome; otherwise [`line_boxes`] adds it, to all
    /// fonts together.
    fn extent(&self, group: usize, font: usize, line_height: LineHeight) -> (f32, f32, f32) {
        let exact = self.exact(group, font);
        if !self.prep.whole_pixels {
            return exact;
        }
        let whole = WholePixelMetrics::rounded(exact, self.size(group));
        let (above, below) = whole.leading(line_height);
        (whole.ascent + above, whole.descent + below, 0.0)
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
/// font, with the paragraph's word spacing (CSS Text 3 §4.2).
fn tab_width(group: &Group<'_>, tab_size: f32, word_spacing: f32) -> Result<f32, Error> {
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
    Ok((space + word_spacing) * tab_size)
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
    prep: &Prepared<'_>,
    fonts: &FontCache<'_, '_>,
) -> LineMetrics {
    // Boxes that are alike and apart on the line are listed more than once,
    // which changes nothing: the line fits all of them.
    let mut texts: Vec<TextBox> = Vec::new();
    // Each atom with its run's index.
    let mut atoms: Vec<(usize, Atom)> = Vec::new();
    // The fonts each box's text uses, for the line's ascent and descent. One
    // can be there more than once.
    let mut used: Vec<(usize, usize, usize)> = Vec::new();
    // The text box of each run, if it has one.
    let mut run_box: Vec<Option<usize>> = Vec::with_capacity(runs.len());
    // The last box with `line-height: normal`, which all of its group's fonts
    // are in, wherever their text is. Runs are in text order, and so are
    // groups, each with one shift.
    let mut normal: Option<usize> = None;
    let mut add = |texts: &mut Vec<TextBox>,
                   used: &mut Vec<(usize, usize, usize)>,
                   group: usize,
                   line_height: LineHeight,
                   shift: BaselineShift,
                   font: usize| {
        let alike = |&i: &usize| {
            let same =
                |t: &TextBox| t.group == group && t.line_height == line_height && t.shift == shift;
            texts.get(i).is_some_and(same)
        };
        // The one before, that, or for the ellipsis the strut.
        let last = texts.len().checked_sub(1);
        let known = last.into_iter().chain(normal).chain([0]).find(alike);
        let index = match known {
            Some(i) => i,
            None => {
                // The first available font sets the box.
                let (a, d, gap) = fonts.extent(group, 0, line_height);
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
                if line_height == LineHeight::Normal {
                    normal = Some(texts.len() - 1);
                }
                texts.len() - 1
            }
        };
        if font != 0 && used.last() != Some(&(index, group, font)) {
            used.push((index, group, font));
            if line_height == LineHeight::Normal
                && let Some(t) = texts.get_mut(index)
            {
                let (a, d, gap) = fonts.extent(group, font, line_height);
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
            RunKind::Box(_) => run_box.push(None),
        }
    }
    if runs.iter().all(|r| matches!(r.kind, RunKind::Box(_)))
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
            _ if prep.whole_pixels => a + d,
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
        let (a, d) = fonts.vertical(group, font);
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
/// yet. `line` is the text the line shows, with the spaces and the break that
/// end it. Each edge goes on the box's outermost piece on the side of the
/// paragraph's start or end.
fn visual_items(
    runs: &[LineRun],
    order: &[usize],
    line: &Range<usize>,
    boxes: &[&Ordered],
    direction: Direction,
) -> (Vec<Item>, Vec<BoxFragment>) {
    if boxes.is_empty() {
        return (order.iter().map(|&ri| Item::Run(ri)).collect(), Vec::new());
    }
    let mut fragments = Vec::new();
    let mut before: Vec<Vec<usize>> = vec![Vec::new(); order.len()];
    let mut after: Vec<Vec<usize>> = vec![Vec::new(); order.len()];
    let mut visual = vec![0; runs.len()];
    for (v, &ri) in order.iter().enumerate() {
        if let Some(slot) = visual.get_mut(ri) {
            *slot = v;
        }
    }
    for (b, pieces) in boxes.iter().zip(pieces_of(runs, line, boxes, &visual)) {
        let (start, end) = b.edges_on(line);
        let start = start.then_some((EdgeSide::Start, b.inline.start));
        let end = end.then_some((EdgeSide::End, b.inline.end));
        let (on_left, on_right) = match b.inline.direction.unwrap_or(direction) {
            Direction::RightToLeft => (end, start),
            Direction::LeftToRight => (start, end),
        };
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

/// For each of the line's boxes, the places in the visual order that its runs
/// are at, as pieces from the first to the last of some side by side. `visual`
/// has the place of each run.
///
/// The pieces of a box are joined from those of the boxes right inside it and
/// the runs in none of these, so boxes inside each other do not go over the
/// same runs again. There are few pieces however many runs a box holds: at most
/// about two for each bidi level.
fn pieces_of(
    runs: &[LineRun],
    line: &Range<usize>,
    boxes: &[&Ordered],
    visual: &[usize],
) -> Vec<Vec<(usize, usize)>> {
    // The box around each, by its index here.
    let around: Vec<Option<usize>> = boxes
        .iter()
        .map(|b| b.parent.map(|p| boxes.partition_point(|b| b.place < p)))
        .collect();
    let held = runs_in(runs, line, boxes, &around);
    let mut inside: Vec<Vec<usize>> = vec![Vec::new(); boxes.len()];
    let mut out: Vec<Vec<(usize, usize)>> = vec![Vec::new(); boxes.len()];
    for (i, runs) in held.iter().enumerate().rev() {
        let mut parts: Vec<(usize, usize)> = Vec::new();
        let mut at = runs.start;
        let single = |runs: Range<usize>| {
            let places = visual.get(runs).unwrap_or_default();
            places.iter().map(|&v| (v, v))
        };
        // They were added last to first.
        for inner in inside.get(i).into_iter().flatten().rev() {
            let (Some(range), Some(pieces)) = (held.get(*inner), out.get(*inner)) else {
                continue;
            };
            parts.extend(single(at..range.start.max(at)));
            parts.extend(pieces);
            at = at.max(range.end);
        }
        parts.extend(single(at..runs.end.max(at)));
        parts.sort_unstable();
        // Boxes side by side can share a run.
        parts.dedup_by(|next, last| {
            let joins = next.0 <= last.1 + 1;
            if joins {
                last.1 = last.1.max(next.1);
            }
            joins
        });
        if let Some(slot) = out.get_mut(i) {
            *slot = parts;
        }
        let outer = around.get(i).copied().flatten();
        if let Some(outer) = outer.and_then(|o| inside.get_mut(o)) {
            outer.push(i);
        }
    }
    out
}

/// For each of the line's boxes, the runs it holds. Runs are in text order, so
/// they are together. `around` has the box around each.
fn runs_in(
    runs: &[LineRun],
    line: &Range<usize>,
    boxes: &[&Ordered],
    around: &[Option<usize>],
) -> Vec<Range<usize>> {
    let mut held: Vec<Range<usize>> = vec![0..0; boxes.len()];
    let mut texts = Vec::with_capacity(runs.len());
    let mut placed = vec![None; boxes.len()];
    for (i, run) in runs.iter().enumerate() {
        match run.kind {
            RunKind::Text | RunKind::Atom => texts.push(i),
            RunKind::Box(b) => {
                if let Some(slot) = placed.get_mut(b) {
                    *slot = Some(i);
                }
            }
            RunKind::Ellipsis => {}
        }
    }
    let starts_by =
        |at: usize| texts.partition_point(|&i| runs.get(i).is_some_and(|r| r.range.start < at));
    for ((b, held), place) in boxes.iter().zip(&mut held).zip(placed) {
        let range = &b.inline.range;
        if let Some(place) = place {
            // At a hard break, that is after the text it has on the line.
            let at = runs.get(place).map_or(0, |r| r.range.start);
            let first = texts.get(starts_by(range.start.max(line.start)));
            let first = first.filter(|&&i| i < place && range.start < at);
            *held = first.copied().unwrap_or(place)..place + 1;
            continue;
        }
        let first = starts_by(range.start.max(line.start));
        // Should its text have joined a cluster that starts before it, the
        // run holding that stands for the box.
        let last = starts_by(range.end).max(first.max(1));
        let first = first.min(last - 1);
        if let (Some(&first), Some(&last)) = (texts.get(first), texts.get(last - 1)) {
            *held = first..last + 1;
        }
    }
    // With those of the boxes inside it.
    for i in (0..boxes.len()).rev() {
        let (Some(around), Some(inner)) = (around.get(i), held.get(i).cloned()) else {
            continue;
        };
        if let Some(outer) = around.and_then(|i| held.get_mut(i)) {
            *outer = outer.start.min(inner.start)..outer.end.max(inner.end);
        }
    }
    held
}

fn edge_width(edge: Option<&PositionedEdge>) -> f32 {
    edge.map_or(0.0, |e| e.edge.width())
}

/// A line to be placed.
pub(crate) struct Plan {
    pub range: Range<usize>,
    pub direction: Direction,
    /// Its spaces are widened to fill the room.
    pub justify: bool,
    /// Spaces from this byte on hang.
    pub hang_from: Option<usize>,
    /// They hang whether or not there is room for them.
    pub hang_all: bool,
    /// The width there is for its content.
    pub room: Option<f32>,
    /// How far its left edge is from where tab stops are counted.
    pub tab_origin: f32,
    pub top: f32,
}

/// Places one line's runs and boxes at the left edge; [`align_line`] shifts it
/// later. `shown` is the text the line shows, with the spaces and the break
/// that end it. Also gives its width before justification.
#[allow(clippy::too_many_arguments)]
pub(crate) fn place_line(
    text: &str,
    plan: &Plan,
    content: Range<usize>,
    shown: &Range<usize>,
    runs: Vec<LineRun>,
    prep: &Prepared<'_>,
    boxes: &[&Ordered],
    fonts: &Fonts,
) -> (Line, f32) {
    let fonts = &FontCache { prep, fonts };
    let char_at = |cluster: u32| {
        text.get(cluster as usize..)
            .and_then(|s| s.chars().next())
            .unwrap_or('\0')
    };

    // Vertical metrics: an empty line takes the style of the span it
    // starts in, and one after the text only the base style.
    let empty_span = match plan.range.is_empty() {
        true => usize::MAX,
        false => prep.span_at(plan.range.start),
    };
    let metrics = line_boxes(&runs, empty_span, prep, fonts);
    let height = metrics.line.above + metrics.line.below;
    let baseline = plan.top + metrics.line.above;

    // Runs and boxes in visual order; advances, with tab stops applied.
    let levels: Vec<u8> = runs.iter().map(|r| r.level).collect();
    let order = visual_order(&levels);
    let rtl = plan.direction == Direction::RightToLeft;
    let (items, mut fragments) = visual_items(&runs, &order, shown, boxes, plan.direction);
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
        let tab = fonts.tab_width(run.group);
        for (g, a) in run.glyphs.iter().zip(adv.iter_mut()) {
            if run.kind == RunKind::Text && tab > 0.0 && char_at(g.cluster) == '\t' {
                *a = tab - (plan.tab_origin + pen).rem_euclid(tab);
            }
            pen += *a;
        }
    }
    // Spaces that hang are out of the line, on the side of its end.
    let hung = match (plan.hang_from, plan.room) {
        (Some(from), Some(room)) if plan.hang_all || pen > room => {
            let widths = runs.iter().zip(&advances);
            let spaces: f32 = widths
                .filter(|(r, _)| r.kind == RunKind::Text)
                .flat_map(|(r, a)| r.glyphs.iter().zip(a))
                .filter(|(g, _)| g.cluster as usize >= from)
                .map(|(_, a)| a)
                .sum();
            match plan.hang_all {
                true => spaces,
                false => spaces.min(pen - room).max(0.0),
            }
        }
        _ => 0.0,
    };
    let natural = pen - hung;

    // Justification: widen word separators, but not those that hang.
    let widens = |g: &Glyph| {
        is_word_separator(char_at(g.cluster))
            && plan
                .hang_from
                .is_none_or(|from| (g.cluster as usize) < from)
    };
    let mut extra = 0.0;
    if plan.justify
        && let Some(width) = plan.room
        && width > natural
    {
        let spaces = runs
            .iter()
            .filter(|r| r.kind == RunKind::Text)
            .flat_map(|r| &r.glyphs)
            .filter(|g| widens(g))
            .count();
        if spaces > 0 {
            extra = (width - natural) / spaces as f32;
        }
    }

    let mut out = Vec::with_capacity(runs.len());
    let mut atoms = Vec::new();
    let left = if rtl { -hung } else { 0.0 };
    let mut pen = left;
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
        if let RunKind::Box(_) = run.kind {
            continue;
        }
        let is_ellipsis = run.kind == RunKind::Ellipsis;
        let run_baseline = baseline - metrics.raises.get(ri).copied().unwrap_or(0.0);
        let space = fonts.space_glyph(run.group, run.font);
        let font_metrics = fonts.metrics(run.group, run.font);
        let mut glyphs = Vec::with_capacity(run.glyphs.len());
        for (g, &a) in run.glyphs.iter().zip(adv) {
            let a = if !is_ellipsis && extra > 0.0 && widens(g) {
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

    let line = Line {
        range: plan.range.clone(),
        content,
        runs: out,
        atoms,
        boxes: fragments,
        direction: plan.direction,
        x: 0.0,
        width: pen - left - hung,
        top: plan.top,
        baseline,
        height,
        ascent: metrics.ascent,
        descent: metrics.descent,
        ellipsis: false,
    };
    (line, natural)
}

/// Moves a line placed at the left edge to where `align` puts it, in the
/// `room` that starts at `left`.
pub(crate) fn align_line(line: &mut Line, align: Align, room: f32, left: f32) {
    // Rounding alone, as of a justified line, is not overflow.
    let free = match room - line.width {
        free if free < -EPSILON => free,
        free => free.max(0.0),
    };
    let x = match (align, line.direction) {
        // Too wide, it is aligned to the start and overflows at the end (CSS
        // Text 3 §6.1).
        (_, Direction::LeftToRight) if free < 0.0 => 0.0,
        (_, Direction::RightToLeft) if free < 0.0 => free,
        (Align::Left, _)
        | (Align::Start | Align::Justify, Direction::LeftToRight)
        | (Align::End, Direction::RightToLeft) => 0.0,
        (Align::Right, _)
        | (Align::End, Direction::LeftToRight)
        | (Align::Start | Align::Justify, Direction::RightToLeft) => free,
        (Align::Center, _) => free / 2.0,
    };
    let x = left + x;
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
