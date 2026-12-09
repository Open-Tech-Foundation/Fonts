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
    /// A font's data could not be had: a [`FontSource`](crate::FontSource)
    /// failed, such as a font file that was removed or cannot be read.
    Unavailable(String),
    /// [`Variations::from_coordinates`](crate::Variations::from_coordinates)
    /// was given more values than the font has axes.
    TooManyCoordinates {
        /// How many values were given.
        given: usize,
        /// How many axes the font has (0 for a static font).
        axes: usize,
    },
    /// A variation value was NaN or infinite: refused by
    /// [`Font::instance`](crate::Font::instance),
    /// [`Variations::from_coordinates`](crate::Variations::from_coordinates)
    /// and shaping.
    InvalidCoordinate {
        /// The axis it was given for.
        axis: Tag,
        /// The value.
        value: f32,
    },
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
            Self::Unavailable(reason) => write!(f, "font data unavailable: {reason}"),
            Self::TooManyCoordinates { given, axes } => {
                write!(f, "{given} variation values for a font with {axes} axes")
            }
            Self::InvalidCoordinate { axis, value } => {
                write!(f, "invalid value {value} for the '{axis}' axis")
            }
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
