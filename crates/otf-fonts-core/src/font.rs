//! A loaded font.

use core::fmt;
use std::sync::{Arc, OnceLock};

use read_fonts::{FileRef, ReadError};
use skrifa::{FontRef, MetadataProvider};

use crate::{Error, FontData, FontInfo, GlyphId, Instance, Metrics, Variations};

/// One font from a font file, ready to inspect.
///
/// A `Font` holds the whole file and the index of its font within it.
/// Cloning is cheap (the bytes are shared) and a `Font` is immutable, so it
/// can be used from any number of threads at once.
#[derive(Clone)]
pub struct Font {
    file: Arc<File>,
    index: u32,
}

/// A font file's bytes and what is computed once from them, shared by
/// every [`Font`] made from the file.
struct File {
    data: FontData,
    fingerprint: OnceLock<u64>,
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
    ///
    /// For a font compiled into the program, use
    /// [`from_static`](Self::from_static), which needs no copy of it.
    pub fn from_bytes(data: Arc<[u8]>, index: u32) -> Result<Self, Error> {
        Self::from_data(data.into(), index)
    }

    /// [`from_bytes`](Self::from_bytes) for a file that is part of the program,
    /// as from `include_bytes!`. It is read where it is and never copied, so
    /// all processes of the program share one copy in memory, of which the
    /// system loads only what is used.
    ///
    /// ```no_run
    /// use otf_fonts_core::Font;
    ///
    /// # /*
    /// static NOTO_SANS: &[u8] = include_bytes!("NotoSans-Regular.ttf");
    /// # */
    /// # static NOTO_SANS: &[u8] = &[];
    /// let font = Font::from_static(NOTO_SANS, 0)?;
    /// # Ok::<(), otf_fonts_core::Error>(())
    /// ```
    pub fn from_static(data: &'static [u8], index: u32) -> Result<Self, Error> {
        Self::from_data(data.into(), index)
    }

    pub(crate) fn from_data(data: FontData, index: u32) -> Result<Self, Error> {
        let file = Arc::new(File {
            data,
            fingerprint: OnceLock::new(),
        });
        Self::in_file(file, index)
    }

    /// Another font of the same file, sharing its bytes and fingerprint.
    pub(crate) fn sibling(&self, index: u32) -> Result<Self, Error> {
        Self::in_file(self.file.clone(), index)
    }

    /// Whether `other` shares this font's file, and so its fingerprint.
    #[cfg(test)]
    pub(crate) fn shares_file(&self, other: &Font) -> bool {
        Arc::ptr_eq(&self.file, &other.file)
    }

    fn in_file(file: Arc<File>, index: u32) -> Result<Self, Error> {
        let data = &file.data;
        check_signature(data)?;
        match FontRef::from_index(data, index) {
            Ok(_) => Ok(Self { file, index }),
            Err(ReadError::InvalidCollectionIndex(_)) => Err(Error::InvalidIndex {
                index,
                count: Self::count(data)?,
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
    ///
    /// Clones, and the fonts of one file in a
    /// [`Collection`](crate::Collection), have the same bytes, not equal ones:
    /// `core::ptr::eq(a.data(), b.data())` tells whether two fonts share a file
    /// without reading it. To keep the bytes, keep a clone of the font.
    pub fn data(&self) -> &[u8] {
        &self.file.data
    }

    /// A 64-bit fingerprint of the whole file this font came from: every
    /// byte of [`data`](Self::data), whichever font of a collection this
    /// is. Pair it with [`index`](Self::index) to identify the face.
    ///
    /// It is computed on the first call and kept with the file's bytes, so
    /// clones of this font, other fonts of the same collection loaded
    /// through [`Collection::add_data`](crate::Collection::add_data), and
    /// fonts returned by [`Collection::font`](crate::Collection::font)
    /// share one computation. Loading a font does not compute it.
    ///
    /// The algorithm is 64-bit FNV-1a over the file's bytes, in order. It
    /// is fixed within a `0.x` minor version: a change comes with a minor
    /// version bump and a changelog entry, since stored fingerprints (for
    /// example, in scenes saved as bytes) stop matching.
    ///
    /// Use it to catch mistakes, such as fonts passed in the wrong order or
    /// a scene opened against the wrong collection. It is not a security or
    /// integrity measure: FNV-1a is not cryptographic, and anyone can make
    /// a different file with the same fingerprint.
    pub fn fingerprint(&self) -> u64 {
        *self
            .file
            .fingerprint
            .get_or_init(|| fnv1a_64(&self.file.data))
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
        FontRef::from_index(&self.file.data, self.index).ok()
    }
}

/// 64-bit FNV-1a (Fowler, Noll and Vo): for each byte, xor it into the
/// hash, then multiply by the FNV prime. This is [`Font::fingerprint`]'s
/// algorithm, so it must not change within a `0.x` minor version.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    bytes.iter().fold(OFFSET_BASIS, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(PRIME)
    })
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
            .field("len", &self.file.data.len())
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
    fn fnv1a_matches_the_published_vectors() {
        // From the FNV reference test suite.
        assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn fingerprint_is_lazy_and_shared_by_clones_and_siblings() {
        let empty: Arc<[u8]> = Arc::from(&[0u8, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][..]);
        let font = Font::from_bytes(empty, 0).unwrap();
        // Loading does not compute it.
        assert_eq!(font.file.fingerprint.get(), None);
        let clone = font.clone();
        let sibling = font.sibling(0).unwrap();
        assert_eq!(font.fingerprint(), 0x23ae_4ee1_fbe6_228a);
        // One computation, seen by every font of the file.
        assert_eq!(clone.file.fingerprint.get(), Some(&0x23ae_4ee1_fbe6_228a));
        assert_eq!(sibling.file.fingerprint.get(), Some(&0x23ae_4ee1_fbe6_228a));
        assert!(Arc::ptr_eq(&font.file, &sibling.file));
        assert_eq!(
            font.sibling(1).unwrap_err(),
            Error::InvalidIndex { index: 1, count: 1 }
        );
    }

    #[test]
    fn a_static_font_is_as_lazy_and_shared() {
        static EMPTY: [u8; 12] = [0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let font = Font::from_static(&EMPTY, 0).unwrap();
        assert_eq!(font.file.fingerprint.get(), None);
        let sibling = font.sibling(0).unwrap();
        assert_eq!(font.clone().fingerprint(), 0x23ae_4ee1_fbe6_228a);
        assert_eq!(sibling.file.fingerprint.get(), Some(&0x23ae_4ee1_fbe6_228a));
        assert!(core::ptr::eq(sibling.data(), &EMPTY[..]));
        // The same errors as from an `Arc`.
        assert_eq!(
            Font::from_static(&EMPTY, 1).unwrap_err(),
            Error::InvalidIndex { index: 1, count: 1 }
        );
        assert_eq!(Font::from_static(b"", 0).unwrap_err(), Error::NotAFont);
        assert_eq!(Font::from_static(b"%PDF", 0).unwrap_err(), Error::NotAFont);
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
