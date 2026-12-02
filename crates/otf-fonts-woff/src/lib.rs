//! Decode WOFF and WOFF2 web fonts to OpenType.
//!
//! ```no_run
//! # fn main() -> Result<(), otf_fonts_woff::Error> {
//! let web = std::fs::read("NotoSans-Regular.woff2").unwrap_or_default();
//! let sfnt = otf_fonts_woff::decode(&web)?;
//! // `sfnt` is a TrueType or CFF font, ready for `Font::from_bytes`.
//! # Ok(())
//! # }
//! ```
//!
//! The output is byte-identical to fontTools' decompression (`fonttools
//! ttLib.woff2 decompress`): tables in the OpenType-recommended order, each
//! padded to four bytes, checksums and `head.checkSumAdjustment` recomputed,
//! and WOFF2's transformed `glyf`, `loca` and `hmtx` rebuilt the way fontTools
//! rebuilds them. The one deliberate difference is a rebuilt `hmtx`, which
//! keeps the font's own `numberOfHMetrics` (see `docs/UPSTREAM.md`).
//!
//! Input is untrusted: every length is checked against the data, the
//! decompressed size is capped ([`Options::max_size`], 300 MiB by default),
//! and a stream claiming more than 100 times its compressed size past 1 MiB
//! is refused, as fontTools and Google's decoder do. Errors, never panics.
//!
//! WOFF2 font collections (`ttcf`) are [`Error::Unsupported`].

mod error;
mod glyf;
mod hmtx;
mod read;
mod sfnt;
mod woff;
mod woff2;

pub use error::Error;

/// A web font container.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// WOFF 1.0: zlib-compressed tables.
    Woff,
    /// WOFF 2.0: one Brotli stream, with `glyf`, `loca` and `hmtx` optionally
    /// transformed.
    Woff2,
}

/// The container `data` claims to be, from its signature.
pub fn format(data: &[u8]) -> Option<Format> {
    match data.get(..4)? {
        b"wOFF" => Some(Format::Woff),
        b"wOF2" => Some(Format::Woff2),
        _ => None,
    }
}

/// Limits on decoding.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Options {
    /// The largest decompressed font data, and the largest output, in bytes
    /// (default 300 MiB, the OpenType Sanitizer's file limit).
    pub max_size: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            max_size: 300 << 20,
        }
    }
}

impl Options {
    /// The default limits.
    pub fn new() -> Self {
        Self::default()
    }

    /// The default limits, with output capped at `max_size` bytes.
    #[must_use]
    pub fn max_size(mut self, max_size: usize) -> Self {
        self.max_size = max_size;
        self
    }
}

/// Decode a WOFF or WOFF2 font to OpenType, with the default [`Options`].
///
/// # Errors
///
/// [`Error::NotWoff`] for other data, [`Error::Malformed`] for damaged
/// input, [`Error::TooLarge`] past the limits, [`Error::Unsupported`] for
/// WOFF2 collections and reserved transforms.
pub fn decode(data: &[u8]) -> Result<Vec<u8>, Error> {
    decode_with(data, &Options::default())
}

/// Decode a WOFF or WOFF2 font to OpenType under `options`.
///
/// # Errors
///
/// As [`decode`].
pub fn decode_with(data: &[u8], options: &Options) -> Result<Vec<u8>, Error> {
    match format(data) {
        Some(Format::Woff) => woff::decode(data, options),
        Some(Format::Woff2) => woff2::decode(data, options),
        None => Err(Error::NotWoff),
    }
}

/// The fontTools limits on decompressed data: `max_size` in all, and no
/// more than 100 times the compressed size once past 1 MiB.
fn check_size(compressed: u64, uncompressed: u64, options: &Options) -> Result<(), Error> {
    let limit = options.max_size as u64;
    if uncompressed > limit {
        return Err(Error::TooLarge {
            size: uncompressed,
            limit,
        });
    }
    const MIN_RATIO_CHECK: u64 = 1 << 20;
    const MAX_RATIO: u64 = 100;
    if uncompressed > MIN_RATIO_CHECK && uncompressed > compressed.saturating_mul(MAX_RATIO) {
        return Err(Error::Malformed(format!(
            "{uncompressed} bytes from {compressed} is over the 100:1 compression ratio"
        )));
    }
    Ok(())
}
