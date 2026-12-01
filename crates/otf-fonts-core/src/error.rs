//! The error type.

use core::fmt;

use read_fonts::ReadError;

use crate::{GlyphId, Tag};

/// Why a font could not be loaded or a request could not be answered.
///
/// Malformed input is always reported through this type, never by panicking.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Error {
    /// The data is not a TrueType, OpenType or collection file.
    NotAFont,
    /// The font index is past the end of the file: a single font has one
    /// font, at index 0.
    InvalidIndex {
        /// The index asked for.
        index: u32,
        /// How many fonts the file holds.
        count: u32,
    },
    /// A table every usable font needs is absent.
    MissingTable(Tag),
    /// The font is damaged; the message says where.
    Malformed(String),
    /// A size was negative, zero, NaN or infinite.
    InvalidSize(f32),
    /// The glyph does not exist or the font has no outline for it (a
    /// bitmap-only font, say).
    NoOutline(GlyphId),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAFont => f.write_str("not a TrueType, OpenType or font collection file"),
            Self::InvalidIndex { index, count } => {
                write!(
                    f,
                    "font index {index} is out of range: the file holds {count}"
                )
            }
            Self::MissingTable(tag) => write!(f, "the font has no '{tag}' table"),
            Self::Malformed(reason) => write!(f, "malformed font: {reason}"),
            Self::InvalidSize(size) => write!(f, "invalid font size {size}"),
            Self::NoOutline(glyph) => write!(f, "no outline for glyph {}", glyph.0),
        }
    }
}

impl std::error::Error for Error {}

impl From<ReadError> for Error {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::InvalidSfnt(_) | ReadError::InvalidTtc(_) => Self::NotAFont,
            ReadError::TableIsMissing(tag) => Self::MissingTable(Tag::from_raw(tag)),
            other => Self::Malformed(other.to_string()),
        }
    }
}
