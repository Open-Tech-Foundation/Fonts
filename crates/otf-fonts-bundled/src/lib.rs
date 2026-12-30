//! Fallback fonts compiled into the binary, so text still renders on a
//! machine with no fonts installed, such as a server container.
//!
//! Noto Sans, unmodified, for Latin, Greek, Cyrillic and Devanagari text
//! (Hindi, Marathi, Nepali, …) with currency, punctuation and common signs
//! (₹ € © ™ ° ± …), and three
//! subsets of Noto's symbol fonts for 235 more symbols: arrows, math,
//! check marks and boxes, shapes, numbers in circles, warning and
//! keyboard signs (→ ≤ ✓ ☐ ● ★ ① ⚠ ⌘). `symbols.txt` in this crate lists
//! them. About 0.9 MB in all.
//!
//! Other scripts (Tamil, Arabic, Hebrew, Thai, CJK, …) are not bundled:
//! a server that needs them installs the fonts or loads them with
//! [`Collection::add_data`].
//!
//! The fonts are licensed under the SIL Open Font License 1.1, whose text
//! is in `fonts/OFL.txt` in this crate; ship that notice with binaries that
//! include them.
//!
//! ```
//! use otf_fonts_core::{Collection, Query};
//!
//! let mut fonts = Collection::new();
//! otf_fonts_bundled::add_to(&mut fonts);
//! let sans = Query::family("Noto Sans");
//! for ch in ['₹', '✓', '→', '⚠'] {
//!     assert!(fonts.match_char(&sans, ch).is_some());
//! }
//! ```

use otf_fonts_core::{Collection, FaceId, Font};

/// One bundled font.
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
pub struct BundledFont {
    /// The family name.
    pub family: &'static str,
    /// The font file, for [`Font::from_static`].
    pub data: &'static [u8],
}

/// The bundled fonts: Noto Sans first, then the symbol subsets, in the
/// order `symbols.txt` takes symbols from them.
///
/// A `static`, so that a program holds each font once, however many of its crates
/// use this.
pub static FONTS: [BundledFont; 4] = [
    BundledFont {
        family: "Noto Sans",
        data: include_bytes!("../fonts/NotoSans-Regular.ttf"),
    },
    BundledFont {
        family: "Noto Sans Symbols 2",
        data: include_bytes!("../fonts/NotoSansSymbols2-Subset.ttf"),
    },
    BundledFont {
        family: "Noto Sans Math",
        data: include_bytes!("../fonts/NotoSansMath-Subset.ttf"),
    },
    BundledFont {
        family: "Noto Sans Symbols",
        data: include_bytes!("../fonts/NotoSansSymbols-Subset.ttf"),
    },
];

/// The SIL Open Font License 1.1, under which the fonts are licensed.
pub const LICENSE: &str = include_str!("../fonts/OFL.txt");

/// Adds every bundled font to `collection`, after what it already holds. The
/// fonts stay where they are in the program; nothing is copied.
pub fn add_to(collection: &mut Collection) -> Vec<FaceId> {
    FONTS
        .iter()
        .filter_map(|f| Font::from_static(f.data, 0).ok())
        .map(|font| collection.add(font))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_font_loads_under_its_family() {
        let mut c = Collection::new();
        let faces = add_to(&mut c);
        assert_eq!(faces.len(), FONTS.len());
        for (face, bundled) in faces.into_iter().zip(FONTS) {
            let font = c.font(face).unwrap_or_else(|| panic!("no font"));
            // The one in the binary, not a copy.
            assert!(core::ptr::eq(font.data(), bundled.data));
        }
        for f in FONTS {
            assert!(c.has_family(f.family), "{}", f.family);
            let font = Font::from_static(f.data, 0).unwrap_or_else(|e| panic!("{e}"));
            let embedding = font.info().embedding.unwrap_or_else(|| panic!("no OS/2"));
            assert!(embedding.allows_subset_embedding(), "{}", f.family);
        }
        assert!(LICENSE.starts_with("SIL OPEN FONT LICENSE Version 1.1"));
    }
}
