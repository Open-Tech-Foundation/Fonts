//! Bitmap glyphs: colour images embedded in `sbix` (Apple) and `CBDT`/`CBLC`
//! (Google) tables, as most colour emoji fonts store them.
//!
//! Nothing here decodes an image. [`Font::bitmap`] picks the strike (image
//! size) nearest a requested size and returns the glyph's image bytes with
//! the rectangle they cover, in font units, so a caller can draw them in
//! the same space as outlines and colour glyphs.

use read_fonts::{ReadError, TableProvider};
use skrifa::{
    FontRef,
    bitmap::{self as sk, BitmapStrikes},
    instance::Size,
};

use crate::{Error, Font, GlyphId, Rect};

/// Which table a bitmap comes from.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BitmapFormat {
    /// Apple's `sbix` (Apple Color Emoji).
    Sbix,
    /// Google's `CBDT` with its `CBLC` index (Noto Color Emoji as most
    /// Linux distributions and Android ship it).
    Cbdt,
}

/// A bitmap glyph's image bytes, borrowed from the font.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BitmapData<'a> {
    /// A PNG file. Its signature and `IHDR` size are checked; decoding it
    /// is the caller's, with its own limits.
    Png(&'a [u8]),
    /// Raw pixels, `width × height × 4` bytes, row by row from the top, in
    /// B, G, R, A order with premultiplied alpha (`CBDT` formats with a
    /// 32-bit depth that are not PNG).
    Bgra(&'a [u8]),
}

/// One bitmap glyph: an image and where it goes.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Bitmap<'a> {
    /// The table it came from.
    pub format: BitmapFormat,
    /// The image.
    pub data: BitmapData<'a>,
    /// The image's width, in pixels.
    pub width: u32,
    /// The image's height, in pixels.
    pub height: u32,
    /// The size the image was made for, in pixels per em: the strike's
    /// size, not the one asked for.
    pub ppem: f32,
    /// Where the image is drawn, in font units with y up, relative to the
    /// glyph origin: stretch the whole image over it. Multiply by
    /// `size / units_per_em` to draw at a size.
    pub rect: Rect,
}

impl Font {
    /// The bitmap of `glyph` from the strike that best fits `ppem` (pixels
    /// per em): an exact size, else the nearest larger, else the largest
    /// smaller, so a downscale is preferred to an upscale. `None` if the
    /// font or glyph has no colour bitmap.
    ///
    /// - **Which table:** `sbix` if the font has one, else `CBDT`. Prefer
    ///   [`Instance::paint_color`](crate::Instance::paint_color) for a glyph
    ///   that also has `COLR` data, which is vector.
    /// - **Not read:** `sbix` images other than PNG (JPEG, TIFF, `dupe`
    ///   and `mask` entries), and grayscale or monochrome bitmaps (`EBDT`,
    ///   and `CBDT` with a depth under 32 bits). These are `None`.
    /// - **Placement:** [`Bitmap::rect`] is resolved from the table's own
    ///   rules. For `sbix` it uses the glyph's left side bearing and its
    ///   `glyf` bottom (if any) plus the image's offset, as CoreText and
    ///   Skia do. For `CBDT` it uses the bitmap's own bearings.
    /// - **Variations** do not apply: bitmaps are fixed images.
    /// - **Errors:** a damaged `sbix`, `CBLC` or `CBDT` header, one of
    ///   `CBLC` and `CBDT` without the other, and an image that is not the
    ///   PNG or the pixel count it claims are [`Error::Malformed`]. A
    ///   `ppem` that is not a positive number is [`Error::InvalidSize`].
    ///
    /// Nothing is allocated.
    pub fn bitmap(&self, glyph: GlyphId, ppem: f32) -> Result<Option<Bitmap<'_>>, Error> {
        if !(ppem.is_finite() && ppem > 0.0) {
            return Err(Error::InvalidSize(ppem));
        }
        let Some(font) = self.font_ref() else {
            return Ok(None);
        };
        let Some((format, strikes)) = strikes(&font)? else {
            return Ok(None);
        };
        let Some(found) = strikes.glyph_for_size(Size::new(ppem), skrifa::GlyphId::new(glyph.0))
        else {
            return Ok(None);
        };
        let damaged =
            |what: &str| Error::Malformed(format!("{format:?} glyph {}: {what}", glyph.0));
        let data = match found.data {
            sk::BitmapData::Png(png) => {
                if png_size(png) != Some((found.width, found.height)) {
                    return Err(damaged("not a PNG of the size it claims"));
                }
                BitmapData::Png(png)
            }
            sk::BitmapData::Bgra(pixels) => {
                let expected = u64::from(found.width) * u64::from(found.height) * 4;
                if u64::try_from(pixels.len()).ok() != Some(expected) {
                    return Err(damaged("pixel data of the wrong length"));
                }
                BitmapData::Bgra(pixels)
            }
            sk::BitmapData::Mask(_) => return Ok(None),
        };
        if !(found.ppem_x > 0.0 && found.ppem_y > 0.0) {
            return Err(damaged("a strike of size 0"));
        }
        let upem = f32::from(font.head()?.units_per_em());
        let (sx, sy) = (upem / found.ppem_x, upem / found.ppem_y);
        let (w, h) = (found.width as f32 * sx, found.height as f32 * sy);
        let x_min = found.bearing_x + found.inner_bearing_x * sx;
        let rect = match found.placement_origin {
            // sbix: the offset is the image's bottom-left corner.
            sk::Origin::BottomLeft => {
                let y_min = found.bearing_y + found.inner_bearing_y * sy;
                Rect {
                    x_min,
                    y_min,
                    x_max: x_min + w,
                    y_max: y_min + h,
                }
            }
            // CBDT: the bearing is the image's top-left corner, y up.
            sk::Origin::TopLeft => {
                let y_max = found.bearing_y + found.inner_bearing_y * sy;
                Rect {
                    x_min,
                    y_min: y_max - h,
                    x_max: x_min + w,
                    y_max,
                }
            }
        };
        Ok(Some(Bitmap {
            format,
            data,
            width: found.width,
            height: found.height,
            ppem: found.ppem_y,
            rect,
        }))
    }

    /// The sizes, in pixels per em, that the font has colour bitmaps for,
    /// from the table [`bitmap`](Self::bitmap) reads; empty if it has none.
    pub fn bitmap_sizes(&self) -> Result<Vec<f32>, Error> {
        let Some(font) = self.font_ref() else {
            return Ok(Vec::new());
        };
        Ok(strikes(&font)?.map_or_else(Vec::new, |(_, strikes)| {
            strikes.iter().map(|strike| strike.ppem()).collect()
        }))
    }
}

/// The strikes `bitmap` reads, `sbix` before `CBDT`; `None` if the font has
/// neither, an error if a header is damaged.
fn strikes<'a>(font: &FontRef<'a>) -> Result<Option<(BitmapFormat, BitmapStrikes<'a>)>, Error> {
    let present = |result: Result<(), ReadError>, table: &str| match result {
        Ok(()) => Ok(true),
        Err(ReadError::TableIsMissing(_)) => Ok(false),
        Err(e) => Err(Error::Malformed(format!("{table}: {e}"))),
    };
    if present(font.sbix().map(|_| ()), "sbix")? {
        return Ok(BitmapStrikes::with_format(font, sk::BitmapFormat::Sbix)
            .map(|s| (BitmapFormat::Sbix, s)));
    }
    let cblc = present(font.cblc().map(|_| ()), "CBLC")?;
    let cbdt = present(font.cbdt().map(|_| ()), "CBDT")?;
    match (cblc, cbdt) {
        (true, true) => Ok(BitmapStrikes::with_format(font, sk::BitmapFormat::Cbdt)
            .map(|s| (BitmapFormat::Cbdt, s))),
        (false, false) => Ok(None),
        _ => Err(Error::Malformed("CBLC and CBDT must come together".into())),
    }
}

/// The width and height in a PNG's `IHDR`, if `data` starts like a PNG.
fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if data.get(..8)? != SIGNATURE || data.get(12..16)? != b"IHDR" {
        return None;
    }
    let be = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
    Some((be(16)?, be(20)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_size_needs_a_signature_and_ihdr() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x20\0\0\0\x10".to_vec();
        assert_eq!(png_size(&png), Some((32, 16)));
        assert_eq!(png_size(png.get(..23).unwrap_or_default()), None);
        png[12] = b'X';
        assert_eq!(png_size(&png), None);
        assert_eq!(png_size(b"GIF89a"), None);
        assert_eq!(png_size(b""), None);
    }
}
