//! Small value types shared across the API.

use core::fmt;

/// A glyph index within one font.
///
/// Glyph IDs are only meaningful together with the [`Font`](crate::Font) they
/// came from. `u32` leaves room for fonts with more than 65 535 glyphs
/// (ISO/IEC 14496-22:2026 `MAXP`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlyphId(pub u32);

impl GlyphId {
    /// The `.notdef` glyph, which every font has at index 0.
    pub const NOTDEF: Self = Self(0);

    /// The glyph index as a number.
    pub const fn to_u32(self) -> u32 {
        self.0
    }
}

impl From<u32> for GlyphId {
    fn from(value: u32) -> Self {
        Self(value)
    }
}

/// A four-byte OpenType tag, such as a table (`b"glyf"`) or variation axis
/// (`b"wght"`).
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tag(pub [u8; 4]);

impl Tag {
    /// Builds a tag from its four bytes.
    pub const fn new(bytes: &[u8; 4]) -> Self {
        Self(*bytes)
    }

    /// The tag's four bytes.
    pub const fn to_bytes(self) -> [u8; 4] {
        self.0
    }

    pub(crate) fn from_raw(tag: read_fonts::types::Tag) -> Self {
        Self(tag.to_be_bytes())
    }
}

impl fmt::Display for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for &byte in &self.0 {
            if byte.is_ascii_graphic() || byte == b' ' {
                write!(f, "{}", byte as char)?;
            } else {
                write!(f, "\\x{byte:02x}")?;
            }
        }
        Ok(())
    }
}

impl fmt::Debug for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Tag(\"{self}\")")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_display_escapes_non_printable_bytes() {
        assert_eq!(Tag::new(b"wght").to_string(), "wght");
        assert_eq!(Tag::new(b"OS/2").to_string(), "OS/2");
        assert_eq!(Tag::new(b"cvt ").to_string(), "cvt ");
        assert_eq!(Tag([0, b'a', 0xff, b'b']).to_string(), "\\x00a\\xffb");
        assert_eq!(format!("{:?}", Tag::new(b"head")), "Tag(\"head\")");
    }

    #[test]
    fn glyph_id_round_trips() {
        assert_eq!(GlyphId::from(7).to_u32(), 7);
        assert_eq!(GlyphId::default(), GlyphId::NOTDEF);
    }
}
