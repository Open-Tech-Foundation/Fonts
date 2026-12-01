//! The error type.

use core::fmt;

use otf_fonts_core::{Embedding, GlyphId};

/// Why a font could not be subset.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Error {
    /// The font could not be read.
    Font(otf_fonts_core::Error),
    /// The font's licence, through `OS/2` `fsType`, does not allow its
    /// outlines to be embedded as a subset. Set
    /// [`SubsetOptions::ignore_embedding_permissions`](crate::SubsetOptions::ignore_embedding_permissions)
    /// only if you hold the rights some other way.
    NotEmbeddable(Embedding),
    /// A requested glyph is not in the font.
    InvalidGlyph {
        /// The glyph asked for.
        glyph: GlyphId,
        /// How many glyphs the font has.
        count: u32,
    },
    /// No glyph outlines to subset: a bitmap-only or empty font.
    NoOutlines,
    /// The subsetter rejected the font or could not write the result.
    Subset(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Font(e) => e.fmt(f),
            Self::NotEmbeddable(embedding) => write!(
                f,
                "the font's licence does not allow subset embedding (fsType {:#06x})",
                embedding.fs_type
            ),
            Self::InvalidGlyph { glyph, count } => {
                write!(f, "glyph {} is not in a font of {count} glyphs", glyph.0)
            }
            Self::NoOutlines => f.write_str("the font has no glyph outlines to subset"),
            Self::Subset(reason) => write!(f, "subsetting failed: {reason}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Font(e) => Some(e),
            _ => None,
        }
    }
}

impl From<otf_fonts_core::Error> for Error {
    fn from(e: otf_fonts_core::Error) -> Self {
        Self::Font(e)
    }
}
