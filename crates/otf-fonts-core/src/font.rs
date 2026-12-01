//! A loaded font.

use core::fmt;
use std::sync::Arc;

use read_fonts::{FileRef, ReadError, TableProvider};
use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, Size},
};

use crate::{Error, FontInfo, GlyphId, Metrics};

/// One font from a font file, ready to inspect.
///
/// A `Font` holds the whole file and the index of its font within it.
/// Cloning is cheap (the bytes are shared) and a `Font` is immutable, so it
/// can be used from any number of threads at once.
#[derive(Clone)]
pub struct Font {
    data: Arc<[u8]>,
    index: u32,
}

impl Font {
    /// Loads the font at `index` from a TrueType or OpenType file (index 0)
    /// or a `.ttc`/`.otc` collection.
    ///
    /// The table directory and the tables every font needs (`head`, `maxp`)
    /// are checked here; the rest are read when asked for, and damage there
    /// shows up as missing data rather than an error.
    pub fn from_bytes(data: Arc<[u8]>, index: u32) -> Result<Self, Error> {
        check_signature(&data)?;
        let font = match FontRef::from_index(&data, index) {
            Ok(font) => font,
            Err(ReadError::InvalidCollectionIndex(_)) => {
                return Err(Error::InvalidIndex {
                    index,
                    count: Self::count(&data)?,
                });
            }
            Err(error) => return Err(error.into()),
        };
        let head = font.head()?;
        font.maxp()?;
        if head.units_per_em() == 0 {
            return Err(Error::Malformed("head.unitsPerEm is zero".into()));
        }
        Ok(Self { data, index })
    }

    /// How many fonts `data` holds: 1 for a single font, the number of
    /// entries for a collection.
    pub fn count(data: &[u8]) -> Result<u32, Error> {
        check_signature(data)?;
        Ok(match FileRef::new(data)? {
            FileRef::Font(_) => 1,
            FileRef::Collection(collection) => collection.len(),
        })
    }

    /// The whole file this font came from.
    pub fn data(&self) -> &Arc<[u8]> {
        &self.data
    }

    /// The index of this font within its file.
    pub fn index(&self) -> u32 {
        self.index
    }

    /// Names, style, axes and embedding rights.
    pub fn info(&self) -> FontInfo {
        self.font_ref()
            .map_or_else(FontInfo::empty, |font| FontInfo::read(&font))
    }

    /// Font-wide metrics at the default instance, scaled to `size` (pixels
    /// or points per em). Pass [`FontInfo::units_per_em`] for design units.
    pub fn metrics(&self, size: f32) -> Result<Metrics, Error> {
        if !(size.is_finite() && size > 0.0) {
            return Err(Error::InvalidSize(size));
        }
        let font = self.font_ref().ok_or(Error::NotAFont)?;
        Ok(Metrics::from_skrifa(
            &font.metrics(Size::new(size), LocationRef::default()),
        ))
    }

    /// The glyph `ch` maps to, or `None` if the font does not cover it.
    pub fn glyph_id(&self, ch: char) -> Option<GlyphId> {
        let glyph = self.font_ref()?.charmap().map(ch)?;
        Some(GlyphId(glyph.to_u32()))
    }

    /// Every character the font maps, in code point order, with its glyph.
    pub fn chars(&self) -> impl Iterator<Item = (char, GlyphId)> + '_ {
        self.font_ref().into_iter().flat_map(|font| {
            font.charmap()
                .mappings()
                .filter_map(|(cp, glyph)| Some((char::from_u32(cp)?, GlyphId(glyph.to_u32()))))
        })
    }

    /// Re-borrows the parsed font. The data was validated by `from_bytes` and
    /// never changes, so this only fails if that validation was bypassed.
    fn font_ref(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(&self.data, self.index).ok()
    }
}

/// Fails with [`Error::NotAFont`] unless `data` starts with the signature of
/// a font or collection, so a truncated or foreign file is not reported as a
/// damaged font. WOFF and WOFF2 are not loaded here (`otf-fonts-woff`).
fn check_signature(data: &[u8]) -> Result<(), Error> {
    const SIGNATURES: [&[u8; 4]; 4] = [b"\0\x01\0\0", b"OTTO", b"true", b"ttcf"];
    match data.get(..4) {
        Some(magic) if SIGNATURES.iter().any(|s| magic == s.as_slice()) => Ok(()),
        _ => Err(Error::NotAFont),
    }
}

impl fmt::Debug for Font {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Font")
            .field("index", &self.index)
            .field("len", &self.data.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_is_send_sync_and_cheap_to_clone() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Font>();
    }

    #[test]
    fn rejects_non_fonts() {
        assert_eq!(
            Font::from_bytes(Arc::from(&b""[..]), 0).unwrap_err(),
            Error::NotAFont
        );
        assert_eq!(
            Font::from_bytes(Arc::from(&b"%PDF-1.7 not a font"[..]), 0).unwrap_err(),
            Error::NotAFont
        );
        assert_eq!(Font::count(b"").unwrap_err(), Error::NotAFont);
        assert_eq!(Font::count(b"wOF2\0\0\0\0").unwrap_err(), Error::NotAFont);
        // A recognised signature with nothing after it is damage, not a foreign file.
        assert!(matches!(Font::count(b"OTTO"), Err(Error::Malformed(_))));
    }

    #[test]
    fn rejects_font_without_required_tables() {
        let empty: Arc<[u8]> = Arc::from(&[0u8, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][..]);
        assert_eq!(Font::count(&empty).unwrap(), 1);
        assert!(matches!(
            Font::from_bytes(empty, 0),
            Err(Error::MissingTable(_))
        ));
    }
}
