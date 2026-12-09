//! Colour glyphs: `COLR` paint graphs and `CPAL` palettes, as data.
//!
//! Nothing here paints. [`Instance::paint_color`] walks a glyph's paint graph
//! at the instance's variation location and reports it to a
//! [`ColorPainter`], the way [`Instance::outline`] reports an outline to a
//! [`Pen`](crate::Pen); [`Font::palette`] gives the colours the walk's
//! palette indices refer to. Rasterizing and compositing are the caller's.

use read_fonts::{
    ReadError, TableProvider,
    tables::colr::{self, Colr},
    types::GlyphId16,
};
use skrifa::{
    FontRef, MetadataProvider,
    color::{self as sk, ColorGlyphFormat},
    instance::Size,
};

use crate::{Error, Font, GlyphId, Instance};

/// The palette index that means "the text's foreground colour": not an entry
/// of any palette, but the colour the caller is drawing the text in.
pub const FOREGROUND_COLOR: u16 = 0xFFFF;

/// Gradients with at most this many stops are passed on without allocating,
/// as skrifa resolves them without allocating.
const INLINE_STOPS: usize = 32;

/// Which `COLR` data a glyph is drawn from.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ColorFormat {
    /// `COLRv0`: layers of glyphs, each filled with one palette colour.
    ColrV0,
    /// `COLRv1`: a paint graph with gradients, transforms and compositing.
    ColrV1,
}

/// A 2×3 affine transform: `(x, y)` maps to
/// `(xx·x + xy·y + dx, yx·x + yy·y + dy)`.
///
/// In a paint walk it is in font units with the y axis up, like the font.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Transform {
    /// x scale and rotation: the x coordinate's factor of x.
    pub xx: f32,
    /// The y coordinate's factor of x.
    pub yx: f32,
    /// The x coordinate's factor of y.
    pub xy: f32,
    /// y scale and rotation: the y coordinate's factor of y.
    pub yy: f32,
    /// x translation.
    pub dx: f32,
    /// y translation.
    pub dy: f32,
}

impl Transform {
    /// The transform that changes nothing.
    pub const IDENTITY: Self = Self {
        xx: 1.0,
        yx: 0.0,
        xy: 0.0,
        yy: 1.0,
        dx: 0.0,
        dy: 0.0,
    };
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// A point in font units, y up.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Point {
    /// The x coordinate.
    pub x: f32,
    /// The y coordinate, up from the baseline.
    pub y: f32,
}

/// An axis-aligned rectangle in font units, y up.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Rect {
    /// The left edge.
    pub x_min: f32,
    /// The bottom edge.
    pub y_min: f32,
    /// The right edge.
    pub x_max: f32,
    /// The top edge.
    pub y_max: f32,
}

/// One colour of a gradient.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct ColorStop {
    /// Where on the gradient, from 0 to 1. Stops come in increasing order.
    pub offset: f32,
    /// The palette entry, or [`FOREGROUND_COLOR`].
    pub palette_index: u16,
    /// Multiplies the entry's own alpha.
    pub alpha: f32,
}

/// What a gradient does outside its stops.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Extend {
    /// The end colours continue.
    Pad,
    /// The gradient repeats.
    Repeat,
    /// The gradient repeats, reversed every other time.
    Reflect,
}

/// How to fill: one colour or a gradient.
///
/// Gradients are normalized as skrifa does: their stops run from 0 to 1, and
/// the geometry is moved to match, so an end stop is at an end point.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Brush<'a> {
    /// One colour.
    Solid {
        /// The palette entry, or [`FOREGROUND_COLOR`].
        palette_index: u16,
        /// Multiplies the entry's own alpha.
        alpha: f32,
    },
    /// Colour changes along the line from `p0` to `p1`, constant across it.
    /// The font's third point, which sets the angle of the colour bands, is
    /// already folded in: the bands are perpendicular to `p0`–`p1`.
    LinearGradient {
        /// Where offset 0 is.
        p0: Point,
        /// Where offset 1 is.
        p1: Point,
        /// The colours.
        stops: &'a [ColorStop],
        /// Outside `p0`–`p1`.
        extend: Extend,
    },
    /// A two-point conical gradient: colour changes from the circle
    /// (`c0`, `r0`) to the circle (`c1`, `r1`). Normalizing the stops can
    /// make a radius negative; nothing is drawn where it is.
    RadialGradient {
        /// The centre of the offset-0 circle.
        c0: Point,
        /// Its radius.
        r0: f32,
        /// The centre of the offset-1 circle.
        c1: Point,
        /// Its radius.
        r1: f32,
        /// The colours.
        stops: &'a [ColorStop],
        /// Outside the two circles.
        extend: Extend,
    },
    /// Colour changes with the angle around `center`, counter-clockwise
    /// from `start_angle` to `end_angle`.
    ///
    /// Angles are in degrees, counter-clockwise from the positive x axis
    /// with y up, as in the font (OpenType 1.9.1, the 180° bias removed);
    /// `start_angle <= end_angle`. Normalizing the stops can take them
    /// outside 0–360°; only 0–360° is drawn.
    SweepGradient {
        /// The centre.
        center: Point,
        /// The angle of offset 0.
        start_angle: f32,
        /// The angle of offset 1.
        end_angle: f32,
        /// The colours.
        stops: &'a [ColorStop],
        /// Outside the two angles.
        extend: Extend,
    },
}

/// How a layer is merged into what is below it: every `COLRv1` composite
/// mode. The Porter-Duff modes are followed by the separable blends
/// (`Screen` to `Multiply`) and the non-separable ones (`HslHue` to
/// `HslLuminosity`), with the meanings of the W3C Compositing and Blending
/// spec. A mode the font has but this version does not know is `Clear`, as
/// the `COLR` spec requires.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum CompositeMode {
    Clear,
    Src,
    Dest,
    SrcOver,
    DestOver,
    SrcIn,
    DestIn,
    SrcOut,
    DestOut,
    SrcAtop,
    DestAtop,
    Xor,
    Plus,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Multiply,
    HslHue,
    HslSaturation,
    HslColor,
    HslLuminosity,
}

/// Receives a colour glyph's paint graph, from [`Instance::paint_color`].
///
/// Every coordinate is in font units with the y axis up, whatever the
/// instance's size: scale by `size / units_per_em` to draw. The glyphs named
/// by [`push_clip_glyph`](Self::push_clip_glyph) and
/// [`fill_glyph`](Self::fill_glyph) are outlines to fetch with
/// [`Instance::outline`]; at a size of `units_per_em` they are in the same
/// units.
///
/// Pushes and pops nest. A walk that succeeds leaves them balanced; a walk
/// that fails can stop between a push and its pop, so its drawing should be
/// thrown away.
pub trait ColorPainter {
    /// Concatenates `transform` to the current transform, applying it to
    /// everything up to the matching [`pop_transform`](Self::pop_transform).
    fn push_transform(&mut self, transform: Transform);
    /// Restores the transform before the matching push.
    fn pop_transform(&mut self);
    /// Clips to the outline of `glyph`.
    fn push_clip_glyph(&mut self, glyph: GlyphId);
    /// Clips to `clip_box`.
    fn push_clip_box(&mut self, clip_box: Rect);
    /// Restores the clip before the matching push.
    fn pop_clip(&mut self);
    /// Fills the current clip with `brush`.
    fn fill(&mut self, brush: Brush<'_>);
    /// Clips to the outline of `glyph` and fills it with `brush`, the brush
    /// transformed by `brush_transform` but the outline not. The default
    /// does exactly that through the other methods; override it to do it in
    /// one step. `COLRv0` layers arrive here, one per layer.
    fn fill_glyph(&mut self, glyph: GlyphId, brush_transform: Option<Transform>, brush: Brush<'_>) {
        self.push_clip_glyph(glyph);
        match brush_transform {
            Some(transform) => {
                self.push_transform(transform);
                self.fill(brush);
                self.pop_transform();
            }
            None => self.fill(brush),
        }
        self.pop_clip();
    }
    /// Starts a layer, to be merged into what is below it with `mode` at the
    /// matching [`pop_layer`](Self::pop_layer).
    ///
    /// A `COLRv1` composite arrives as `push_layer(SrcOver)`, the backdrop,
    /// `push_layer(mode)`, the source, then two `pop_layer`s.
    fn push_layer(&mut self, mode: CompositeMode);
    /// Merges the layer of the matching push.
    fn pop_layer(&mut self);
}

/// An sRGB colour with straight (not premultiplied) alpha.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgba {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha: 0 is transparent.
    pub a: u8,
}

/// One `CPAL` palette.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Palette {
    /// The colours, in the font's order: palette index `i` is `colors[i]`.
    pub colors: Vec<Rgba>,
    /// The font marks it as suited to a light background.
    pub light_background: bool,
    /// The font marks it as suited to a dark background.
    pub dark_background: bool,
}

impl Font {
    /// How many `CPAL` palettes the font has: 0 without a `CPAL` table.
    /// Palette 0 is the default.
    ///
    /// A damaged `CPAL` header is [`Error::Malformed`].
    pub fn palette_count(&self) -> Result<u16, Error> {
        let Some(font) = self.font_ref() else {
            return Ok(0);
        };
        Ok(cpal(&font)?.map_or(0, |cpal| cpal.num_palettes()))
    }

    /// Palette `index`, or `None` past the last one (or without a `CPAL`
    /// table).
    ///
    /// A damaged `CPAL`, such as a palette that runs past the colour
    /// records, is [`Error::Malformed`].
    pub fn palette(&self, index: u16) -> Result<Option<Palette>, Error> {
        let Some(font) = self.font_ref() else {
            return Ok(None);
        };
        let Some(cpal) = cpal(&font)? else {
            return Ok(None);
        };
        if index >= cpal.num_palettes() {
            return Ok(None);
        }
        let damaged = |what: &str| Error::Malformed(format!("CPAL palette {index}: {what}"));
        let start = cpal
            .color_record_indices()
            .get(usize::from(index))
            .ok_or_else(|| damaged("no first colour index"))?
            .get();
        let count = usize::from(cpal.num_palette_entries());
        let records = match cpal.color_records_array() {
            Some(records) => records.map_err(|e| damaged(&e.to_string()))?,
            None => &[],
        };
        let colors = records
            .get(usize::from(start)..usize::from(start) + count)
            .ok_or_else(|| damaged("runs past the colour records"))?
            .iter()
            .map(|c| Rgba {
                r: c.red(),
                g: c.green(),
                b: c.blue(),
                a: c.alpha(),
            })
            .collect();
        let flags = match cpal.palette_types_array() {
            Some(types) => types
                .map_err(|e| damaged(&e.to_string()))?
                .get(usize::from(index))
                .ok_or_else(|| damaged("no type"))?
                .get(),
            None => read_fonts::tables::cpal::PaletteType::empty(),
        };
        Ok(Some(Palette {
            colors,
            light_background: flags
                .contains(read_fonts::tables::cpal::PaletteType::USABLE_WITH_LIGHT_BACKGROUND),
            dark_background: flags
                .contains(read_fonts::tables::cpal::PaletteType::USABLE_WITH_DARK_BACKGROUND),
        }))
    }
}

impl Instance {
    /// Which colour data `glyph` has: `COLRv1` if it has both, as browsers
    /// choose, and `None` if it has none (or the font has no `COLR`).
    ///
    /// A damaged `COLR` table or base glyph list is [`Error::Malformed`].
    pub fn color_format(&self, glyph: GlyphId) -> Result<Option<ColorFormat>, Error> {
        color_format(&self.font_ref()?, glyph)
    }

    /// Walks the paint graph of `glyph` into `painter`, with this instance's
    /// variations applied, and returns the format it came from; `None`, with
    /// nothing walked, if the glyph has no colour data.
    ///
    /// - **Units:** font units, y up, whatever the instance's size (see
    ///   [`ColorPainter`]).
    /// - **Clip box:** a `COLRv1` glyph with one in the font's `ClipList` is
    ///   walked inside `push_clip_box` … `pop_clip`;
    ///   [`color_clip_box`](Self::color_clip_box) gives it before the walk.
    /// - **`COLRv0`:** one [`fill_glyph`](ColorPainter::fill_glyph) per layer,
    ///   with no brush transform and a solid brush of alpha 1.
    /// - **Errors:** a damaged `COLR`, a paint graph with a cycle, one nested
    ///   more than 64 deep or with more than 16 384 paints, and a
    ///   `PaintColrGlyph` of a glyph without a `COLRv1` paint are
    ///   [`Error::Malformed`]. The painter may have been called by then.
    /// - **Allocation:** none, unless a gradient has more than 32 stops.
    pub fn paint_color(
        &self,
        glyph: GlyphId,
        painter: &mut impl ColorPainter,
    ) -> Result<Option<ColorFormat>, Error> {
        let font = self.font_ref()?;
        let Some(format) = color_format(&font, glyph)? else {
            return Ok(None);
        };
        let sk_format = match format {
            ColorFormat::ColrV0 => ColorGlyphFormat::ColrV0,
            ColorFormat::ColrV1 => ColorGlyphFormat::ColrV1,
        };
        let color_glyph = font
            .color_glyphs()
            .get_with_format(skrifa::GlyphId::new(glyph.0), sk_format)
            .ok_or_else(|| paint_error(glyph, "COLR", "unreadable"))?;
        color_glyph
            .paint(self.location(), &mut Adapter(painter))
            .map_err(|e| {
                let reason = match e {
                    sk::PaintError::Malformed => "damaged paint".to_owned(),
                    sk::PaintError::GlyphNotFound(other) => {
                        format!("PaintColrGlyph names glyph {other}, which has no COLRv1 paint")
                    }
                    sk::PaintError::PaintCycleDetected => "the paint graph has a cycle".to_owned(),
                    sk::PaintError::DepthLimitExceeded => {
                        "the paint graph is too deep or too large".to_owned()
                    }
                };
                paint_error(glyph, "COLR", &reason)
            })?;
        Ok(Some(format))
    }

    /// The clip box `COLRv1` gives `glyph` at this instance's location, in
    /// font units, y up: everything the glyph paints is inside it. `None`
    /// if the glyph has none: it is `COLRv0`, has no colour data, or the
    /// font's `ClipList` does not list it, and its bounds must be computed
    /// from what it paints.
    ///
    /// A damaged `COLR` or `ClipList` is [`Error::Malformed`].
    pub fn color_clip_box(&self, glyph: GlyphId) -> Result<Option<Rect>, Error> {
        let font = self.font_ref()?;
        if color_format(&font, glyph)? != Some(ColorFormat::ColrV1) {
            return Ok(None);
        }
        Ok(font
            .color_glyphs()
            .get_with_format(skrifa::GlyphId::new(glyph.0), ColorGlyphFormat::ColrV1)
            .and_then(|g| g.bounding_box(self.location(), Size::unscaled()))
            .map(|b| Rect {
                x_min: b.x_min,
                y_min: b.y_min,
                x_max: b.x_max,
                y_max: b.y_max,
            }))
    }
}

fn paint_error(glyph: GlyphId, table: &str, reason: &str) -> Error {
    Error::Malformed(format!("{table} glyph {}: {reason}", glyph.0))
}

fn table_error(table: &str, error: &ReadError) -> Error {
    Error::Malformed(format!("{table}: {error}"))
}

/// The `CPAL` table: `None` if absent, an error if damaged.
fn cpal<'a>(font: &FontRef<'a>) -> Result<Option<read_fonts::tables::cpal::Cpal<'a>>, Error> {
    match font.cpal() {
        Ok(cpal) => Ok(Some(cpal)),
        Err(ReadError::TableIsMissing(_)) => Ok(None),
        Err(e) => Err(table_error("CPAL", &e)),
    }
}

/// Finds `glyph` in `COLR`, checking on the way the parts skrifa would
/// silently read as "no colour data" when damaged.
fn color_format(font: &FontRef<'_>, glyph: GlyphId) -> Result<Option<ColorFormat>, Error> {
    let colr: Colr<'_> = match font.colr() {
        Ok(colr) => colr,
        Err(ReadError::TableIsMissing(_)) => return Ok(None),
        Err(e) => return Err(table_error("COLR", &e)),
    };
    let Ok(id) = u16::try_from(glyph.0).map(GlyphId16::new) else {
        return Ok(None);
    };
    if let Some(list) = colr.base_glyph_list() {
        let list = list.map_err(|e| table_error("COLR base glyph list", &e))?;
        let records = list.base_glyph_paint_records();
        if let Ok(ix) = records.binary_search_by(|r| r.glyph_id().cmp(&id)) {
            let record = records
                .get(ix)
                .ok_or_else(|| paint_error(glyph, "COLR", "unreadable record"))?;
            record
                .paint(list.offset_data())
                .map_err(|e| paint_error(glyph, "COLR", &e.to_string()))?;
            if let Some(clips) = colr.clip_list() {
                clips.map_err(|e| table_error("COLR clip list", &e))?;
            }
            return Ok(Some(ColorFormat::ColrV1));
        }
    }
    if let Some(records) = colr.base_glyph_records() {
        let records = records.map_err(|e| table_error("COLR base glyph records", &e))?;
        if records.binary_search_by(|r| r.glyph_id().cmp(&id)).is_ok() {
            return Ok(Some(ColorFormat::ColrV0));
        }
    }
    Ok(None)
}

/// Passes skrifa's callbacks on in this crate's types.
struct Adapter<'p, P>(&'p mut P);

impl<P: ColorPainter> sk::ColorPainter for Adapter<'_, P> {
    fn push_transform(&mut self, transform: sk::Transform) {
        self.0.push_transform(convert_transform(transform));
    }
    fn pop_transform(&mut self) {
        self.0.pop_transform();
    }
    fn push_clip_glyph(&mut self, glyph: skrifa::GlyphId) {
        self.0.push_clip_glyph(GlyphId(glyph.to_u32()));
    }
    fn push_clip_box(&mut self, b: read_fonts::types::BoundingBox<f32>) {
        self.0.push_clip_box(Rect {
            x_min: b.x_min,
            y_min: b.y_min,
            x_max: b.x_max,
            y_max: b.y_max,
        });
    }
    fn pop_clip(&mut self) {
        self.0.pop_clip();
    }
    fn fill(&mut self, brush: sk::Brush<'_>) {
        with_brush(&brush, |b| self.0.fill(b));
    }
    fn fill_glyph(
        &mut self,
        glyph: skrifa::GlyphId,
        brush_transform: Option<sk::Transform>,
        brush: sk::Brush<'_>,
    ) {
        let glyph = GlyphId(glyph.to_u32());
        let transform = brush_transform.map(convert_transform);
        with_brush(&brush, |b| self.0.fill_glyph(glyph, transform, b));
    }
    fn push_layer(&mut self, mode: colr::CompositeMode) {
        self.0.push_layer(convert_mode(mode));
    }
    fn pop_layer(&mut self) {
        self.0.pop_layer();
    }
}

fn convert_transform(t: sk::Transform) -> Transform {
    Transform {
        xx: t.xx,
        yx: t.yx,
        xy: t.xy,
        yy: t.yy,
        dx: t.dx,
        dy: t.dy,
    }
}

fn convert_point(p: read_fonts::types::Point<f32>) -> Point {
    Point { x: p.x, y: p.y }
}

/// Unknown values are `EXTEND_PAD`, as the `COLR` spec says.
fn convert_extend(extend: colr::Extend) -> Extend {
    match extend {
        colr::Extend::Repeat => Extend::Repeat,
        colr::Extend::Reflect => Extend::Reflect,
        _ => Extend::Pad,
    }
}

/// Unknown values are `COMPOSITE_CLEAR`, as the `COLR` spec says.
fn convert_mode(mode: colr::CompositeMode) -> CompositeMode {
    use colr::CompositeMode as M;
    match mode {
        M::Src => CompositeMode::Src,
        M::Dest => CompositeMode::Dest,
        M::SrcOver => CompositeMode::SrcOver,
        M::DestOver => CompositeMode::DestOver,
        M::SrcIn => CompositeMode::SrcIn,
        M::DestIn => CompositeMode::DestIn,
        M::SrcOut => CompositeMode::SrcOut,
        M::DestOut => CompositeMode::DestOut,
        M::SrcAtop => CompositeMode::SrcAtop,
        M::DestAtop => CompositeMode::DestAtop,
        M::Xor => CompositeMode::Xor,
        M::Plus => CompositeMode::Plus,
        M::Screen => CompositeMode::Screen,
        M::Overlay => CompositeMode::Overlay,
        M::Darken => CompositeMode::Darken,
        M::Lighten => CompositeMode::Lighten,
        M::ColorDodge => CompositeMode::ColorDodge,
        M::ColorBurn => CompositeMode::ColorBurn,
        M::HardLight => CompositeMode::HardLight,
        M::SoftLight => CompositeMode::SoftLight,
        M::Difference => CompositeMode::Difference,
        M::Exclusion => CompositeMode::Exclusion,
        M::Multiply => CompositeMode::Multiply,
        M::HslHue => CompositeMode::HslHue,
        M::HslSaturation => CompositeMode::HslSaturation,
        M::HslColor => CompositeMode::HslColor,
        M::HslLuminosity => CompositeMode::HslLuminosity,
        _ => CompositeMode::Clear,
    }
}

/// Converts `brush` and hands it to `f`. The stops are copied to the stack
/// when they fit, so the common case does not allocate.
///
/// skrifa gives sweep angles clockwise (for Skia), with the stops reversed
/// to match; they are turned back into the font's counter-clockwise angles
/// here, so the brush means what the `COLR` spec says.
fn with_brush(brush: &sk::Brush<'_>, f: impl FnOnce(Brush<'_>)) {
    match *brush {
        sk::Brush::Solid {
            palette_index,
            alpha,
        } => f(Brush::Solid {
            palette_index,
            alpha,
        }),
        sk::Brush::LinearGradient {
            p0,
            p1,
            color_stops,
            extend,
        } => with_stops(color_stops, false, |stops| {
            f(Brush::LinearGradient {
                p0: convert_point(p0),
                p1: convert_point(p1),
                stops,
                extend: convert_extend(extend),
            });
        }),
        sk::Brush::RadialGradient {
            c0,
            r0,
            c1,
            r1,
            color_stops,
            extend,
        } => with_stops(color_stops, false, |stops| {
            f(Brush::RadialGradient {
                c0: convert_point(c0),
                r0,
                c1: convert_point(c1),
                r1,
                stops,
                extend: convert_extend(extend),
            });
        }),
        sk::Brush::SweepGradient {
            c0,
            start_angle,
            end_angle,
            color_stops,
            extend,
        } => with_stops(color_stops, true, |stops| {
            // skrifa: clockwise = 360 − counter-clockwise, start ≤ end.
            // Undoing it swaps the ends, so the stops are reversed too.
            f(Brush::SweepGradient {
                center: convert_point(c0),
                start_angle: 360.0 - end_angle,
                end_angle: 360.0 - start_angle,
                stops,
                extend: convert_extend(extend),
            });
        }),
    }
}

fn with_stops(stops: &[sk::ColorStop], reverse: bool, f: impl FnOnce(&[ColorStop])) {
    let convert = |s: &sk::ColorStop| ColorStop {
        offset: if reverse { 1.0 - s.offset } else { s.offset },
        palette_index: s.palette_index,
        alpha: s.alpha,
    };
    let fill = |out: &mut dyn Iterator<Item = &mut ColorStop>| {
        if reverse {
            out.zip(stops.iter().rev())
                .for_each(|(d, s)| *d = convert(s));
        } else {
            out.zip(stops.iter()).for_each(|(d, s)| *d = convert(s));
        }
    };
    if stops.len() <= INLINE_STOPS {
        let mut buf = [ColorStop::default(); INLINE_STOPS];
        fill(&mut buf.iter_mut());
        f(buf.get(..stops.len()).unwrap_or_default());
    } else {
        let mut buf = vec![ColorStop::default(); stops.len()];
        fill(&mut buf.iter_mut());
        f(&buf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_extend_is_pad_and_unknown_mode_is_clear() {
        assert_eq!(convert_extend(colr::Extend::new(7)), Extend::Pad);
        assert_eq!(convert_extend(colr::Extend::new(2)), Extend::Reflect);
        assert_eq!(
            convert_mode(colr::CompositeMode::new(200)),
            CompositeMode::Clear
        );
        assert_eq!(
            convert_mode(colr::CompositeMode::new(0)),
            CompositeMode::Clear
        );
        assert_eq!(
            convert_mode(colr::CompositeMode::new(27)),
            CompositeMode::HslLuminosity
        );
    }

    #[test]
    fn every_composite_mode_maps_to_its_own_value() {
        let modes: Vec<_> = (0..=27)
            .map(|v| convert_mode(colr::CompositeMode::new(v)))
            .collect();
        for (i, a) in modes.iter().enumerate() {
            for b in modes.iter().skip(i + 1) {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn sweep_angles_and_stops_return_to_the_font_convention() {
        // skrifa's form of a 0° → 90° sweep from entry 0 to entry 3.
        let stops = [
            sk::ColorStop {
                offset: 0.0,
                palette_index: 3,
                alpha: 1.0,
            },
            sk::ColorStop {
                offset: 1.0,
                palette_index: 0,
                alpha: 0.5,
            },
        ];
        let brush = sk::Brush::SweepGradient {
            c0: read_fonts::types::Point::new(1.0, 2.0),
            start_angle: 270.0,
            end_angle: 360.0,
            color_stops: &stops,
            extend: colr::Extend::Reflect,
        };
        let mut seen = None;
        with_brush(&brush, |b| {
            if let Brush::SweepGradient {
                center,
                start_angle,
                end_angle,
                stops,
                extend,
            } = b
            {
                seen = Some((center, start_angle, end_angle, stops.to_vec(), extend));
            }
        });
        assert_eq!(
            seen,
            Some((
                Point { x: 1.0, y: 2.0 },
                0.0,
                90.0,
                vec![
                    ColorStop {
                        offset: 0.0,
                        palette_index: 0,
                        alpha: 0.5
                    },
                    ColorStop {
                        offset: 1.0,
                        palette_index: 3,
                        alpha: 1.0
                    },
                ],
                Extend::Reflect
            ))
        );
    }

    #[test]
    fn long_gradients_are_passed_whole() {
        let stops: Vec<_> = (0..40u16)
            .map(|i| sk::ColorStop {
                offset: f32::from(i) / 39.0,
                palette_index: i,
                alpha: 1.0,
            })
            .collect();
        for count in [0, 1, 32, 33, 40] {
            let brush = sk::Brush::LinearGradient {
                p0: read_fonts::types::Point::new(0.0, 0.0),
                p1: read_fonts::types::Point::new(1.0, 0.0),
                color_stops: stops.get(..count).unwrap_or_default(),
                extend: colr::Extend::Pad,
            };
            let mut indices = Vec::new();
            with_brush(&brush, |b| {
                if let Brush::LinearGradient { stops, .. } = b {
                    indices = stops.iter().map(|s| s.palette_index).collect();
                }
            });
            assert_eq!(indices, (0..count as u16).collect::<Vec<_>>());
        }
    }
}
