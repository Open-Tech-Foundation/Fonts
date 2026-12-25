//! Whole-pixel line metrics (D40).

use otf_fonts_core::{Font, Metrics};

use crate::LineHeight;
use crate::paragraph::EPSILON;

/// The vertical metrics of a font at a size in whole pixels: those that
/// [`LayoutOptions::whole_pixels`](crate::LayoutOptions::whole_pixels) lays
/// out lines with, for what a caller places itself, such as the backgrounds of
/// inline boxes and objects with a CSS `vertical-align`.
///
/// ```
/// # fn background(font: &otf_fonts_core::Font, baseline: f32) -> (f32, f32) {
/// use otf_fonts_layout::{LineHeight, WholePixelMetrics};
///
/// let metrics = WholePixelMetrics::new(font, 16.0);
/// // An inline box's background, whatever its line height is.
/// let background = (baseline - metrics.ascent, baseline + metrics.descent);
/// // Its part of the line box.
/// let (above, below) = metrics.leading(LineHeight::Relative(1.5));
/// let line = (background.0 - above, background.1 + below);
/// # line
/// # }
/// ```
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct WholePixelMetrics {
    /// The size, not rounded.
    pub size: f32,
    /// The height above the baseline.
    pub ascent: f32,
    /// The depth below the baseline, as a positive distance.
    pub descent: f32,
    /// The space the font asks for between lines, which only
    /// [`LineHeight::Normal`] uses.
    pub line_gap: f32,
}

impl WholePixelMetrics {
    /// The metrics of `font` at `size`: its ascent, descent and line gap, each
    /// rounded on its own. A font without usable metrics counts as 0.8 em up
    /// and 0.2 em down, as in layout.
    pub fn new(font: &Font, size: f32) -> Self {
        Self::rounded(extent(font.metrics(size).ok().as_ref(), size), size)
    }

    /// Rounds what [`extent`] gives.
    pub(crate) fn rounded((ascent, descent, line_gap): (f32, f32, f32), size: f32) -> Self {
        Self {
            size,
            ascent: ascent.round(),
            descent: descent.round(),
            line_gap: line_gap.round(),
        }
    }

    /// The space that `line_height` adds above the ascent and below the
    /// descent (CSS's half-leading), negative where the line is less high than
    /// the text. Half of it, rounded down to a whole pixel, is above, and the
    /// rest below. With [`LineHeight::Normal`] it is the line gap.
    pub fn leading(&self, line_height: LineHeight) -> (f32, f32) {
        let text = self.ascent + self.descent;
        let leading = match line_height {
            LineHeight::Normal => self.line_gap,
            LineHeight::Relative(f) => f * self.size - text,
            LineHeight::Fixed(h) => h - text,
        };
        // Rounding of the size times a number is not a pixel less.
        let above = (leading / 2.0 + EPSILON).floor();
        (above, leading - above)
    }
}

/// (ascent, descent as a positive distance, line gap) of a font at `size`. One
/// without usable metrics counts as 0.8 em up and 0.2 em down.
pub(crate) fn extent(metrics: Option<&Metrics>, size: f32) -> (f32, f32, f32) {
    metrics.map_or((0.8 * size, 0.2 * size, 0.0), |m| {
        (m.ascent, -m.descent, m.line_gap)
    })
}
