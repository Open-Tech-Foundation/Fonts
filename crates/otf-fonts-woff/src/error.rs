//! Decoding errors.

use std::fmt;

/// Why a web font could not be decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The data does not start with `wOFF` or `wOF2`.
    NotWoff,
    /// The container, a compressed stream or a transformed table is damaged.
    Malformed(String),
    /// The decompressed data or the output would exceed the limit.
    TooLarge {
        /// The size claimed or reached, in bytes.
        size: u64,
        /// The limit, in bytes.
        limit: u64,
    },
    /// Valid but not decoded here: WOFF2 collections, reserved transforms.
    Unsupported(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotWoff => f.write_str("not a WOFF or WOFF2 font"),
            Self::Malformed(detail) => write!(f, "malformed web font: {detail}"),
            Self::TooLarge { size, limit } => {
                write!(
                    f,
                    "web font data of {size} bytes is over the {limit}-byte limit"
                )
            }
            Self::Unsupported(detail) => write!(f, "unsupported web font: {detail}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<otf_compress::Error> for Error {
    fn from(e: otf_compress::Error) -> Self {
        // A stream past its declared size is damage here, not a caller's
        // limit: the limit passed down is the size the container declared.
        match e.kind() {
            otf_compress::ErrorKind::Unsupported => Self::Unsupported(e.to_string()),
            _ => Self::Malformed(e.to_string()),
        }
    }
}

/// A [`Error::Malformed`] with this message.
pub(crate) fn malformed(detail: impl Into<String>) -> Error {
    Error::Malformed(detail.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use otf_compress::ErrorKind;

    #[test]
    fn compression_errors_keep_their_kind() {
        let e = |kind| Error::from(otf_compress::Error::new(kind, "brotli", "x"));
        assert!(matches!(e(ErrorKind::Unsupported), Error::Unsupported(_)));
        for kind in [
            ErrorKind::Malformed,
            ErrorKind::Truncated,
            ErrorKind::LimitExceeded,
            ErrorKind::CheckMismatch,
        ] {
            assert!(matches!(e(kind), Error::Malformed(_)), "{kind:?}");
        }
    }
}
