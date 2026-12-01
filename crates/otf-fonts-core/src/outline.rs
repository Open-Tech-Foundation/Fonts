//! Glyph outlines, variation settings and sized instances.

use core::fmt::Write as _;

use skrifa::{
    FontRef, MetadataProvider,
    instance::{Location, Size},
    outline::{DrawSettings, OutlinePen},
};

use crate::{Error, Font, GlyphId, Metrics, Tag};

/// Receives a glyph outline as path commands.
///
/// Coordinates are in the units of the instance's size, with the y axis
/// pointing up from the baseline. Every contour starts with `move_to` and
/// ends with `close`.
pub trait Pen {
    /// Starts a new contour at `(x, y)`.
    fn move_to(&mut self, x: f32, y: f32);
    /// A straight line to `(x, y)`.
    fn line_to(&mut self, x: f32, y: f32);
    /// A quadratic Bézier curve through control point `(cx, cy)` to `(x, y)`.
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32);
    /// A cubic Bézier curve through control points `(cx0, cy0)` and
    /// `(cx1, cy1)` to `(x, y)`.
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32);
    /// Closes the current contour.
    fn close(&mut self);
}

/// User-space positions on a variable font's axes: `wght` 700, `wdth` 75.
///
/// Values are clamped to each axis's range; tags the font does not have are
/// ignored; axes left out stay at their default. A static font ignores them
/// all.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Variations {
    settings: Vec<(Tag, f32)>,
}

impl Variations {
    /// The default instance: no axis moved.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets `tag` to `value`, replacing an earlier setting for it.
    #[must_use]
    pub fn set(mut self, tag: Tag, value: f32) -> Self {
        self.settings.retain(|(t, _)| *t != tag);
        self.settings.push((tag, value));
        self
    }

    /// The settings, in the order they were made.
    pub fn settings(&self) -> &[(Tag, f32)] {
        &self.settings
    }
}

impl<T: Into<Tag>> FromIterator<(T, f32)> for Variations {
    fn from_iter<I: IntoIterator<Item = (T, f32)>>(iter: I) -> Self {
        iter.into_iter()
            .fold(Self::new(), |v, (tag, value)| v.set(tag.into(), value))
    }
}

impl From<&[u8; 4]> for Tag {
    fn from(bytes: &[u8; 4]) -> Self {
        Self(*bytes)
    }
}

/// A font at one size and one position in its variation space.
///
/// Building an instance resolves the variation settings once (including
/// `avar`), so metrics, advances and outlines from it are cheap. Like
/// [`Font`], it is immutable, cheap to clone and can be shared across threads.
#[derive(Clone, Debug)]
pub struct Instance {
    font: Font,
    size: f32,
    location: Location,
}

impl Instance {
    pub(crate) fn new(font: &Font, size: f32, variations: &Variations) -> Result<Self, Error> {
        if !(size.is_finite() && size > 0.0) {
            return Err(Error::InvalidSize(size));
        }
        let location = match font.font_ref() {
            Some(font_ref) => font_ref.axes().location(
                variations
                    .settings()
                    .iter()
                    .map(|(tag, value)| (read_fonts::types::Tag::new(&tag.0), *value)),
            ),
            None => Location::default(),
        };
        Ok(Self {
            font: font.clone(),
            size,
            location,
        })
    }

    /// The font this instance draws.
    pub fn font(&self) -> &Font {
        &self.font
    }

    /// The size, in units per em.
    pub fn size(&self) -> f32 {
        self.size
    }

    /// Font-wide metrics at this size and location, with `MVAR` applied.
    pub fn metrics(&self) -> Result<Metrics, Error> {
        let font = self.font_ref()?;
        crate::metrics::check_head(&font)?;
        Ok(Metrics::from_skrifa(
            &font.metrics(Size::new(self.size), &self.location),
        ))
    }

    /// The horizontal advance of `glyph`, with `HVAR` (or `gvar` phantom
    /// points) applied. `None` if the glyph does not exist or the font has no
    /// horizontal metrics.
    pub fn advance(&self, glyph: GlyphId) -> Option<f32> {
        let font = self.font_ref().ok()?;
        font.glyph_metrics(Size::new(self.size), &self.location)
            .advance_width(skrifa::GlyphId::new(glyph.0))
    }

    /// Draws `glyph` into `pen`, unhinted.
    ///
    /// Coordinates are exact in design units when the size is the font's
    /// units per em. At other sizes they are rounded to 1/64 of a unit (26.6
    /// fixed point, as FreeType does), which is invisible at rendering sizes;
    /// to scale exactly, draw at `units_per_em` and scale the points yourself.
    /// CFF and CFF2 points are whole design units even where a charstring
    /// carries fractions (DECISIONS.md D10).
    ///
    /// An empty glyph (a space) draws nothing and succeeds. A glyph the font
    /// has no outline for is [`Error::NoOutline`].
    pub fn outline(&self, glyph: GlyphId, pen: &mut impl Pen) -> Result<(), Error> {
        let font = self.font_ref()?;
        let outline = font
            .outline_glyphs()
            .get(skrifa::GlyphId::new(glyph.0))
            .ok_or(Error::NoOutline(glyph))?;
        let settings = DrawSettings::unhinted(Size::new(self.size), &self.location);
        outline
            .draw(settings, &mut PenAdapter(pen))
            .map(|_| ())
            .map_err(|e| Error::Malformed(format!("glyph {}: {e}", glyph.0)))
    }

    /// The outline of `glyph` as a [`Path`].
    pub fn path(&self, glyph: GlyphId) -> Result<Path, Error> {
        let mut path = Path::default();
        self.outline(glyph, &mut path)?;
        Ok(path)
    }

    fn font_ref(&self) -> Result<FontRef<'_>, Error> {
        self.font.font_ref().ok_or(Error::NotAFont)
    }
}

struct PenAdapter<'p, P>(&'p mut P);

impl<P: Pen> OutlinePen for PenAdapter<'_, P> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to(cx0, cy0, x, y);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.curve_to(cx0, cy0, cx1, cy1, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

/// One path command.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PathCommand {
    /// Start a contour at a point.
    MoveTo(f32, f32),
    /// Straight line to a point.
    LineTo(f32, f32),
    /// Quadratic curve: control point, end point.
    QuadTo(f32, f32, f32, f32),
    /// Cubic curve: two control points, end point.
    CurveTo(f32, f32, f32, f32, f32, f32),
    /// Close the contour.
    Close,
}

/// A recorded outline: a [`Pen`] that keeps every command.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    /// The commands, in drawing order.
    pub commands: Vec<PathCommand>,
}

impl Path {
    /// SVG path data (`M`, `L`, `Q`, `C`, `Z`) for the outline, with the y
    /// axis flipped so it points down as SVG expects. Numbers are written
    /// with at most `precision` decimals and trailing zeros removed.
    pub fn to_svg(&self, precision: usize) -> String {
        let mut out = String::new();
        let num = |out: &mut String, v: f32| {
            if !out.is_empty() && !out.ends_with(['M', 'L', 'Q', 'C']) {
                out.push(' ');
            }
            let mut s = format!("{v:.precision$}");
            if s.contains('.') {
                s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
            }
            if s == "-0" {
                s = "0".into();
            }
            let _ = write!(out, "{s}");
        };
        for command in &self.commands {
            match *command {
                PathCommand::MoveTo(x, y) => {
                    out.push('M');
                    num(&mut out, x);
                    num(&mut out, -y);
                }
                PathCommand::LineTo(x, y) => {
                    out.push('L');
                    num(&mut out, x);
                    num(&mut out, -y);
                }
                PathCommand::QuadTo(cx, cy, x, y) => {
                    out.push('Q');
                    for v in [cx, -cy, x, -y] {
                        num(&mut out, v);
                    }
                }
                PathCommand::CurveTo(cx0, cy0, cx1, cy1, x, y) => {
                    out.push('C');
                    for v in [cx0, -cy0, cx1, -cy1, x, -y] {
                        num(&mut out, v);
                    }
                }
                PathCommand::Close => out.push('Z'),
            }
        }
        out
    }
}

impl Pen for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        self.commands.push(PathCommand::MoveTo(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.commands.push(PathCommand::LineTo(x, y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.commands.push(PathCommand::QuadTo(cx, cy, x, y));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.commands
            .push(PathCommand::CurveTo(cx0, cy0, cx1, cy1, x, y));
    }
    fn close(&mut self) {
        self.commands.push(PathCommand::Close);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variations_replace_and_collect() {
        let v = Variations::new()
            .set(Tag::new(b"wght"), 300.0)
            .set(Tag::new(b"wdth"), 80.0)
            .set(Tag::new(b"wght"), 700.0);
        assert_eq!(
            v.settings(),
            &[(Tag::new(b"wdth"), 80.0), (Tag::new(b"wght"), 700.0)]
        );
        let collected: Variations = [(b"wght", 700.0), (b"wdth", 80.0)].into_iter().collect();
        assert_eq!(collected.settings().len(), 2);
    }

    #[test]
    fn svg_path_flips_y_and_trims_numbers() {
        let mut p = Path::default();
        p.move_to(0.0, 0.0);
        p.line_to(10.5, 20.0);
        p.quad_to(1.0, -2.0, 3.25, 4.0);
        p.curve_to(1.0, 1.0, 2.0, 2.0, 3.0, 3.0);
        p.close();
        assert_eq!(p.to_svg(2), "M0 0L10.5 -20Q1 2 3.25 -4C1 -1 2 -2 3 -3Z");
        let mut q = Path::default();
        q.move_to(0.004, -0.001);
        assert_eq!(q.to_svg(2), "M0 0");
    }
}
