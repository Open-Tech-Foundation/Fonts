//! Shaping mixed text across a font stack.

use core::ops::Range;

use otf_fonts_core::Tag;

use crate::itemize::itemize;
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

    /// The runs in visual order for the text set on a single line (UAX #9
    /// rule L2: reverse every sequence at or above each odd level, from the
    /// highest level down). Line breaking reorders per line instead.
    pub fn visual_runs(&self) -> Vec<&GlyphRun> {
        let mut runs: Vec<&GlyphRun> = self.runs.iter().collect();
        let max = runs.iter().map(|r| r.level).max().unwrap_or(0);
        let min_odd = runs
            .iter()
            .map(|r| r.level)
            .filter(|l| l % 2 == 1)
            .min()
            .unwrap_or(max + 1);
        let mut level = max;
        while level >= min_odd && level > 0 {
            let mut i = 0;
            while i < runs.len() {
                if runs.get(i).is_some_and(|r| r.level >= level) {
                    let start = i;
                    while runs.get(i).is_some_and(|r| r.level >= level) {
                        i += 1;
                    }
                    if let Some(slice) = runs.get_mut(start..i) {
                        slice.reverse();
                    }
                } else {
                    i += 1;
                }
            }
            level -= 1;
        }
        runs
    }
}

/// Shapes `text` with fallback across `stack`, in order of preference.
///
/// The text is split into runs by bidi level (UAX #9, base direction from
/// `options.direction` or the first strong character), by script (UAX #24,
/// with Common and Inherited characters joining their neighbours), and by
/// font: each grapheme cluster goes to the first font that covers all of it.
/// Each run is shaped with its neighbours as context. Clusters no font covers
/// are listed in [`ShapedText::missing`], never dropped.
pub fn shape_text(
    stack: &[Shaper],
    text: &str,
    options: &ShapeOptions,
) -> Result<ShapedText, Error> {
    options.check(text)?;
    if stack.is_empty() {
        return Err(Error::NoFonts);
    }
    let itemized = itemize(text, stack, options.direction);
    let mut runs = Vec::with_capacity(itemized.items.len());
    for item in itemized.items {
        let shaper = stack.get(item.font).ok_or(Error::NoFonts)?;
        let glyphs = shaper.shape_range(
            text,
            item.range.clone(),
            Some(Direction::from_level(item.level)),
            Some(item.script),
            options,
        )?;
        runs.push(GlyphRun {
            font: item.font,
            range: item.range,
            level: item.level,
            script: item.script,
            glyphs,
        });
    }
    Ok(ShapedText {
        runs,
        missing: itemized.missing,
    })
}
