//! The error type.

use core::fmt;

use crate::{BoxProblem, SpanProblem};

/// Why a paragraph could not be laid out.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Error {
    /// Shaping failed: a font could not be used, the text is too long, or
    /// there are no fonts.
    Shape(otf_fonts_shape::Error),
    /// The width is negative, NaN or infinite.
    InvalidWidth(f32),
    /// The line height or tab size is negative, NaN or infinite, or the
    /// indent or a line's place ([`LineOptions`](crate::LineOptions)) is not
    /// finite.
    InvalidSpacing(f32),
    /// A span is malformed, or the spans do not tile the text.
    InvalidSpan {
        /// The span at fault; `spans.len()` when the spans stop before the
        /// text does.
        index: usize,
        /// What is wrong.
        problem: SpanProblem,
    },
    /// An inline box is malformed, or partly overlaps another.
    InvalidBox {
        /// The box at fault.
        index: usize,
        /// What is wrong.
        problem: BoxProblem,
    },
    /// The base style of [`layout_spans`](crate::layout_spans) is unusable.
    InvalidBase(SpanProblem),
    /// A line was asked for at a byte that is past the end of the text or
    /// inside a character.
    InvalidPosition(usize),
    /// The call would take more steps than
    /// [`LayoutOptions::max_work`](crate::LayoutOptions::max_work) allows.
    TooMuchWork {
        /// The limit.
        max: u64,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shape(e) => e.fmt(f),
            Self::InvalidWidth(w) => write!(f, "invalid layout width {w}"),
            Self::InvalidSpacing(v) => write!(
                f,
                "invalid line height, tab size, indent or line position {v}"
            ),
            Self::InvalidSpan { index, problem } => write!(f, "span {index}: {problem}"),
            Self::InvalidBox { index, problem } => write!(f, "inline box {index}: {problem}"),
            Self::InvalidPosition(at) => write!(f, "no line can start at byte {at}"),
            Self::TooMuchWork { max } => {
                write!(f, "layout needs more than the {max} steps allowed")
            }
            Self::InvalidBase(problem) => write!(f, "base style: {problem}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Shape(e) => Some(e),
            _ => None,
        }
    }
}

impl From<otf_fonts_shape::Error> for Error {
    fn from(e: otf_fonts_shape::Error) -> Self {
        Self::Shape(e)
    }
}
