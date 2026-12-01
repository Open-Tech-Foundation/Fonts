//! The error type.

use core::fmt;

/// Why text could not be shaped.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Error {
    /// The font could not be used, or a size was invalid.
    Font(otf_fonts_core::Error),
    /// The text is longer than [`ShapeOptions::max_len`](crate::ShapeOptions::max_len).
    TooLong {
        /// The text's length in bytes.
        len: usize,
        /// The limit.
        max: usize,
    },
    /// [`shape_text`](crate::shape_text) was given no fonts.
    NoFonts,
    /// The shaper rejected the input.
    Shaping(String),
    /// An internal range fell outside the text or split a character.
    InvalidRange,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Font(e) => e.fmt(f),
            Self::TooLong { len, max } => {
                write!(f, "text of {len} bytes is over the {max}-byte limit")
            }
            Self::NoFonts => f.write_str("no fonts to shape with"),
            Self::Shaping(reason) => write!(f, "shaping failed: {reason}"),
            Self::InvalidRange => f.write_str("text range out of bounds"),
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
