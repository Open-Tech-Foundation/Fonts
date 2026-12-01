//! Font-wide metrics.

use read_fonts::TableProvider;

use crate::Error;

/// Metrics need `head` for units per em; nothing scales without it.
pub(crate) fn check_head(font: &skrifa::FontRef<'_>) -> Result<(), Error> {
    if font.head()?.units_per_em() == 0 {
        return Err(Error::Malformed("head.unitsPerEm is zero".into()));
    }
    Ok(())
}

/// Metrics that apply to every glyph in a font, scaled to a size.
///
/// Distances are in the units of the size passed to
/// [`Font::metrics`](crate::Font::metrics): pass the font's `units_per_em` to
/// get design units. The y axis points up, so `descent` is zero or negative.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Metrics {
    /// Design units per em, the scale the font was drawn at.
    pub units_per_em: u16,
    /// Height above the baseline that lines reserve. Never negative.
    pub ascent: f32,
    /// Depth below the baseline that lines reserve, as a negative value.
    /// Never positive.
    pub descent: f32,
    /// Extra space the font recommends between lines.
    pub line_gap: f32,
    /// Height of a flat capital letter, if the font records it.
    pub cap_height: Option<f32>,
    /// Height of a flat lowercase letter such as `x`, if the font records it.
    pub x_height: Option<f32>,
    /// Slant in degrees, counter-clockwise from vertical: negative for text
    /// that leans right.
    pub italic_angle: f32,
    /// Where to draw an underline, if the font says.
    pub underline: Option<Decoration>,
    /// Where to draw a strikeout, if the font says.
    pub strikeout: Option<Decoration>,
}

impl Metrics {
    /// The distance from one baseline to the next with the font's own line
    /// spacing: `ascent - descent + line_gap`.
    pub fn line_height(&self) -> f32 {
        self.ascent - self.descent + self.line_gap
    }

    pub(crate) fn from_skrifa(m: &skrifa::metrics::Metrics) -> Self {
        let decoration = |d: skrifa::metrics::Decoration| Decoration {
            offset: d.offset,
            thickness: d.thickness,
        };
        Self {
            units_per_em: m.units_per_em,
            ascent: m.ascent,
            descent: m.descent,
            line_gap: m.leading,
            cap_height: m.cap_height,
            x_height: m.x_height,
            italic_angle: m.italic_angle,
            underline: m.underline.map(decoration),
            strikeout: m.strikeout.map(decoration),
        }
    }
}

/// Placement of an underline or strikeout.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Decoration {
    /// Distance from the baseline to the top of the line; negative is below.
    pub offset: f32,
    /// Thickness of the line.
    pub thickness: f32,
}
