//! Fallback fonts compiled into the binary, so text still renders on a
//! machine with no fonts installed, such as a server container.
//!
//! Three fonts from the Noto project, unmodified: Noto Sans (Latin, Greek,
//! Cyrillic), Noto Sans Tamil and Noto Sans Arabic, about 1.2 MB in all.
//! They are licensed under the SIL Open Font License 1.1, whose text is in
//! `fonts/OFL.txt` in this crate; ship that notice with binaries that
//! include them.
//!
//! ```
//! use otf_fonts_core::{Collection, Query};
//!
//! let mut fonts = Collection::new();
//! otf_fonts_bundled::add_to(&mut fonts);
//! assert!(fonts.match_char(&Query::family("Noto Sans"), 'வ').is_some());
//! ```

use std::sync::Arc;

use otf_fonts_core::{Collection, FaceId, Font};

/// One bundled font.
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
pub struct BundledFont {
    /// The family name.
    pub family: &'static str,
    /// The font file.
    pub data: &'static [u8],
}

/// The bundled fonts, Latin first.
pub const FONTS: [BundledFont; 3] = [
    BundledFont {
        family: "Noto Sans",
        data: include_bytes!("../fonts/NotoSans-Regular.ttf"),
    },
    BundledFont {
        family: "Noto Sans Tamil",
        data: include_bytes!("../fonts/NotoSansTamil-Regular.ttf"),
    },
    BundledFont {
        family: "Noto Sans Arabic",
        data: include_bytes!("../fonts/NotoSansArabic-Regular.ttf"),
    },
];

/// The SIL Open Font License 1.1, under which the fonts are licensed.
pub const LICENSE: &str = include_str!("../fonts/OFL.txt");

/// Adds every bundled font to `collection`, after what it already holds.
pub fn add_to(collection: &mut Collection) -> Vec<FaceId> {
    FONTS
        .iter()
        .filter_map(|f| Font::from_bytes(Arc::from(f.data), 0).ok())
        .map(|font| collection.add(font))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_font_loads_under_its_family() {
        let mut c = Collection::new();
        assert_eq!(add_to(&mut c).len(), FONTS.len());
        for f in FONTS {
            assert!(c.has_family(f.family), "{}", f.family);
            let font = Font::from_bytes(Arc::from(f.data), 0).unwrap_or_else(|e| panic!("{e}"));
            let embedding = font.info().embedding.unwrap_or_else(|| panic!("no OS/2"));
            assert!(embedding.allows_subset_embedding(), "{}", f.family);
        }
        assert!(LICENSE.starts_with("SIL OPEN FONT LICENSE Version 1.1"));
    }
}
