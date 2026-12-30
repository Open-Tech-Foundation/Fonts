//! Shaping mixed text across a font stack.

use core::ops::Range;

use otf_fonts_core::Tag;

use crate::bidi::{BidiParagraphs, visual_order};
use crate::itemize::{Item, itemize};
use crate::paragraph::shape_item;
use crate::shaper::Runs;
use crate::{Direction, Error, Glyph, ShapeOptions, Shaper};

/// Text shaped across a font stack: runs in logical order, each with one
/// font, script and bidi level.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapedText {
    /// The runs, in the order of the text.
    pub runs: Vec<GlyphRun>,
    /// Byte ranges of grapheme clusters that no font in the stack covers.
    /// They are shaped with a fallback font and come out as `.notdef`.
    pub missing: Vec<Range<usize>>,
    /// The paragraphs (or, from [`shape_line`], the one line) the runs
    /// belong to, as byte ranges. Bidi reordering never crosses them.
    pub paragraphs: Vec<Range<usize>>,
}

/// A run of glyphs from one font, in one script and direction.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphRun {
    /// Index of the run's font in the stack passed to [`shape_text`].
    pub font: usize,
    /// The byte range of the text the run covers.
    pub range: Range<usize>,
    /// The bidi embedding level: even is left to right, odd right to left.
    pub level: u8,
    /// The run's script, as an ISO 15924 tag.
    pub script: Tag,
    /// The glyphs, in visual order within the run (right to left runs come
    /// out reversed, as from HarfBuzz). Clusters are byte offsets into the
    /// whole text.
    pub glyphs: Vec<Glyph>,
}

impl GlyphRun {
    /// The run's direction, from its level.
    pub fn direction(&self) -> Direction {
        Direction::from_level(self.level)
    }

    /// The sum of the glyphs' horizontal advances.
    pub fn width(&self) -> f32 {
        self.glyphs.iter().map(|g| g.x_advance).sum()
    }
}

impl ShapedText {
    /// The total horizontal advance: the width of the text set on one line.
    pub fn width(&self) -> f32 {
        self.runs.iter().map(GlyphRun::width).sum()
    }

    /// The runs in display order, each paragraph set as a single line (UAX
    /// #9 rule L2), paragraphs in text order. Paragraph layout reorders per
    /// line instead.
    pub fn visual_runs(&self) -> Vec<&GlyphRun> {
        // Runs and paragraphs are both in text order: one forward pass.
        let mut out = Vec::with_capacity(self.runs.len());
        let mut rest = self.runs.as_slice();
        for para in &self.paragraphs {
            let n = rest.iter().take_while(|r| r.range.start < para.end).count();
            let (runs, tail) = rest.split_at(n);
            rest = tail;
            let levels: Vec<u8> = runs.iter().map(|r| r.level).collect();
            out.extend(
                visual_order(&levels)
                    .into_iter()
                    .filter_map(|i| runs.get(i)),
            );
        }
        out.extend(rest);
        out
    }
}

/// Shapes `text` with fallback across `stack`, in order of preference.
///
/// The text is split into paragraphs and runs by bidi level (UAX #9, base
/// direction from `options.direction` or each paragraph's first strong
/// character), by script (UAX #24, with Common and Inherited characters
/// joining their neighbours), and by font: each grapheme cluster goes to the
/// first font that covers all of it. Each run is shaped with its neighbours
/// as context. Clusters no font covers are listed in
/// [`ShapedText::missing`], never dropped. Each paragraph is treated as one
/// line; for wrapping, see `otf-fonts-layout`.
pub fn shape_text(
    stack: &[Shaper],
    text: &str,
    options: &ShapeOptions,
) -> Result<ShapedText, Error> {
    options.check(text)?;
    if stack.is_empty() {
        return Err(Error::NoFonts);
    }
    let bidi = BidiParagraphs::new(text, options.direction);
    let mut out = ShapedText {
        runs: Vec::new(),
        missing: Vec::new(),
        paragraphs: Vec::new(),
    };
    for (para, _) in bidi.paragraphs() {
        let shaped = shape_line(stack, text, para, &bidi, options)?;
        out.runs.extend(shaped.runs);
        out.missing.extend(shaped.missing);
        out.paragraphs.extend(shaped.paragraphs);
    }
    Ok(out)
}

/// Shapes one line: `line`, a byte range of `text` inside one paragraph,
/// with the paragraph's bidi analysis. Rule L1 is applied for a line ending
/// at `line.end`, and the text around the line is the shaping context.
/// Clusters are byte offsets into the whole `text`.
///
/// This is what paragraph layout calls for each line it breaks; for text
/// without line breaking, use [`shape_text`]. It is [`shape_segments`] with
/// one segment covering the line.
pub fn shape_line(
    stack: &[Shaper],
    text: &str,
    line: Range<usize>,
    bidi: &BidiParagraphs,
    options: &ShapeOptions,
) -> Result<ShapedText, Error> {
    options.check(text)?;
    if stack.is_empty() {
        return Err(Error::NoFonts);
    }
    shape_segments(
        text,
        line.clone(),
        bidi,
        &[Segment::new(line, stack, options)],
    )
}

/// A stretch of a line shaped with its own fonts and options: one style of
/// a paragraph with mixed styles.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Segment<'a> {
    /// The byte range of the text, inside the line.
    pub range: Range<usize>,
    /// The fonts, in order of preference. A run's
    /// [`font`](GlyphRun::font) indexes the stack of its segment.
    pub stack: &'a [Shaper],
    /// Size, features and language. Its direction and script are ignored:
    /// both come from the line.
    pub options: &'a ShapeOptions,
}

impl<'a> Segment<'a> {
    /// A segment of `range` shaped with `stack` and `options`.
    pub fn new(range: Range<usize>, stack: &'a [Shaper], options: &'a ShapeOptions) -> Self {
        Self {
            range,
            stack,
            options,
        }
    }
}

/// Shapes one line made of segments with different fonts and options, as
/// [`shape_line`] shapes a line with one.
///
/// Bidi levels (rule L1 for a line ending at `line.end`) and scripts are
/// resolved over the whole line; then each segment is split into runs by
/// level, script and font from its own stack, and shaped with its own
/// options, with the text around it as context. No run crosses a segment.
/// Segments must be in order and inside the line, but need not cover it:
/// text between them is not shaped (layout leaves inline objects there).
/// A segment outside the line, out of order or not on character boundaries
/// is [`Error::InvalidRange`]; one with no fonts is [`Error::NoFonts`].
///
/// Runs come out in text order. To find a run's segment, look up its
/// `range.start`. For many lines of one paragraph,
/// [`ShapedParagraph`](crate::ShapedParagraph) gives the same without
/// shaping each line whole.
pub fn shape_segments(
    text: &str,
    line: Range<usize>,
    bidi: &BidiParagraphs,
    segments: &[Segment<'_>],
) -> Result<ShapedText, Error> {
    let mut shared = Runs::default();
    let (shaped, _) = itemize_segments(text, line, bidi, segments, |item, shaper, options| {
        shape_item(text, item, shaper, options, &mut shared)
    })?;
    Ok(shaped)
}

/// Splits a line into items as [`shape_segments`] says, with the glyphs of
/// each from `shape`, given the font and options of its segment. Also gives the
/// characters that start inside a grapheme cluster.
pub(crate) fn itemize_segments<'a>(
    text: &str,
    line: Range<usize>,
    bidi: &BidiParagraphs,
    segments: &[Segment<'a>],
    mut shape: impl FnMut(&Item, &'a Shaper, &'a ShapeOptions) -> Result<Vec<Glyph>, Error>,
) -> Result<(ShapedText, Vec<usize>), Error> {
    if text.get(line.clone()).is_none() {
        return Err(Error::InvalidRange);
    }
    let mut at = line.start;
    for segment in segments {
        segment.options.check(text)?;
        if segment.stack.is_empty() {
            return Err(Error::NoFonts);
        }
        let range = &segment.range;
        if range.start < at || range.end > line.end || text.get(range.clone()).is_none() {
            return Err(Error::InvalidRange);
        }
        at = range.end.max(range.start);
    }
    let levels = bidi.line_levels(text, line.clone());
    let parts: Vec<(Range<usize>, &[Shaper])> = segments
        .iter()
        .map(|s| (s.range.clone(), s.stack))
        .collect();
    let itemized = itemize(text, line.clone(), &levels, &parts);
    let mut runs = Vec::with_capacity(itemized.items.len());
    for item in itemized.items {
        let segment = segments.get(item.segment).ok_or(Error::InvalidRange)?;
        let shaper = segment.stack.get(item.font).ok_or(Error::NoFonts)?;
        let glyphs = shape(&item, shaper, segment.options)?;
        runs.push(GlyphRun {
            font: item.font,
            range: item.range,
            level: item.level,
            script: item.script,
            glyphs,
        });
    }
    let shaped = ShapedText {
        runs,
        missing: itemized.missing,
        paragraphs: if line.is_empty() {
            Vec::new()
        } else {
            vec![line]
        },
    };
    Ok((shaped, itemized.inside))
}
