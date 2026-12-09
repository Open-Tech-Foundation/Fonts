//! A loaded font.

use core::fmt;
use std::sync::Arc;

use read_fonts::{FileRef, ReadError};
use skrifa::{FontRef, MetadataProvider};

use crate::{Error, FontInfo, GlyphId, Instance, Metrics, Variations};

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
    /// Only the signature and table directory are checked here. Every table
    /// is read when asked for, so a stripped font, such as a subset embedded
    /// in a PDF with little more than `cmap` and `glyf`, still loads and
    /// answers what it can: a missing or damaged table shows up as absent
    /// data, or as an error from the call that needs it ([`Font::metrics`]
    /// needs `head`).
    pub fn from_bytes(data: Arc<[u8]>, index: u32) -> Result<Self, Error> {
        check_signature(&data)?;
        match FontRef::from_index(&data, index) {
            Ok(_) => Ok(Self { data, index }),
            Err(ReadError::InvalidCollectionIndex(_)) => Err(Error::InvalidIndex {
                index,
                count: Self::count(&data)?,
            }),
            Err(error) => Err(error.into()),
        }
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
    ///
    /// Fails if the font has no usable `head` table, since nothing can be
    /// scaled without its units per em.
    pub fn metrics(&self, size: f32) -> Result<Metrics, Error> {
        self.instance(size, &Variations::new())?.metrics()
    }

    /// This font at `size` (units per em) and the given position on its
    /// variation axes, for metrics, advances and outlines. Pass
    /// [`FontInfo::units_per_em`] as the size to work in design units.
    ///
    /// Fails with [`Error::InvalidSize`] for a size that is not a positive
    /// number, and [`Error::InvalidCoordinate`] for a NaN or infinite
    /// variation value.
    pub fn instance(&self, size: f32, variations: &Variations) -> Result<Instance, Error> {
        Instance::new(self, size, variations)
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

    /// Re-borrows the parsed font. `from_bytes` parsed the same immutable
    /// bytes, so this does not fail in practice.
    pub(crate) fn font_ref(&self) -> Option<FontRef<'_>> {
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
    fn font_with_no_tables_loads_but_has_nothing() {
        let empty: Arc<[u8]> = Arc::from(&[0u8, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][..]);
        assert_eq!(Font::count(&empty).unwrap(), 1);
        let font = Font::from_bytes(empty, 0).unwrap();
        assert_eq!(font.info(), FontInfo::empty());
        assert_eq!(font.glyph_id('a'), None);
        assert_eq!(font.chars().count(), 0);
        assert_eq!(
            font.metrics(12.0).unwrap_err(),
            Error::MissingTable(crate::Tag::new(b"head"))
        );
    }
}
