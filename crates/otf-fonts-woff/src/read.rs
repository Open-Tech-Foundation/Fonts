//! A big-endian reader over untrusted bytes, and WOFF2's variable-length
//! integers.

use crate::Error;
use crate::error::malformed;

/// Reads from the front of a slice; every read is checked.
#[derive(Clone, Debug)]
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    /// What is being read, for error messages.
    what: &'static str,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8], what: &'static str) -> Self {
        Self { data, what }
    }

    /// The bytes not yet read.
    pub(crate) fn rest(&self) -> &'a [u8] {
        self.data
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    fn short(&self) -> Error {
        malformed(format!("not enough {} data", self.what))
    }

    pub(crate) fn bytes(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if n > self.data.len() {
            return Err(self.short());
        }
        let (head, tail) = self.data.split_at(n);
        self.data = tail;
        Ok(head)
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut out = [0; N];
        out.copy_from_slice(self.bytes(N)?);
        Ok(out)
    }

    pub(crate) fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.array::<1>()?[0])
    }

    pub(crate) fn i8(&mut self) -> Result<i8, Error> {
        Ok(i8::from_be_bytes(self.array()?))
    }

    pub(crate) fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    pub(crate) fn i16(&mut self) -> Result<i16, Error> {
        Ok(i16::from_be_bytes(self.array()?))
    }

    pub(crate) fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    /// WOFF2's UIntBase128: one to five bytes, no leading zeros, at most
    /// `u32::MAX`.
    pub(crate) fn base128(&mut self) -> Result<u32, Error> {
        let mut value: u32 = 0;
        for i in 0..5 {
            let byte = self.u8()?;
            if i == 0 && byte == 0x80 {
                return Err(malformed("UIntBase128 value starts with a zero"));
            }
            if value & 0xFE00_0000 != 0 {
                return Err(malformed("UIntBase128 value exceeds 2^32-1"));
            }
            value = (value << 7) | u32::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(malformed("UIntBase128 value is longer than 5 bytes"))
    }

    /// WOFF2's 255UInt16.
    pub(crate) fn u255(&mut self) -> Result<u16, Error> {
        match self.u8()? {
            253 => self.u16(),
            254 => Ok(506 + u16::from(self.u8()?)),
            255 => Ok(253 + u16::from(self.u8()?)),
            code => Ok(u16::from(code)),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn base128(bytes: &[u8]) -> Result<u32, Error> {
        Reader::new(bytes, "test").base128()
    }

    fn u255(bytes: &[u8]) -> Result<u16, Error> {
        Reader::new(bytes, "test").u255()
    }

    #[test]
    fn base128_follows_the_spec() {
        assert_eq!(base128(&[0x3F, 0, 0]).unwrap(), 63);
        assert_eq!(base128(&[0x81, 0x00]).unwrap(), 128);
        assert_eq!(base128(&[0x8F, 0xFF, 0xFF, 0xFF, 0x7F]).unwrap(), u32::MAX);
        // Leading zero, overflow, too long, truncated.
        assert!(base128(&[0x80, 0x80, 0x3F]).is_err());
        assert!(base128(&[0x90, 0x80, 0x80, 0x80, 0x00]).is_err());
        assert!(base128(&[0x81, 0x80, 0x80, 0x80, 0x80, 0x00]).is_err());
        assert!(base128(&[0x81]).is_err());
        assert!(base128(&[]).is_err());
    }

    #[test]
    fn u255_has_every_encoding() {
        assert_eq!(u255(&[252]).unwrap(), 252);
        // 506 three ways.
        assert_eq!(u255(&[254, 0]).unwrap(), 506);
        assert_eq!(u255(&[255, 253]).unwrap(), 506);
        assert_eq!(u255(&[253, 1, 250]).unwrap(), 506);
        assert_eq!(u255(&[253, 0xFF, 0xFF]).unwrap(), 65535);
        assert!(u255(&[253, 1]).is_err());
        assert!(u255(&[254]).is_err());
        assert!(u255(&[255]).is_err());
        assert!(u255(&[]).is_err());
    }

    #[test]
    fn reads_are_checked() {
        let mut r = Reader::new(&[1, 2, 3], "test");
        assert_eq!(r.u16().unwrap(), 0x0102);
        assert!(r.u16().is_err());
        assert_eq!(r.rest(), [3]);
        assert_eq!(r.i8().unwrap(), 3);
        assert!(r.is_empty());
        assert!(r.u8().is_err());
    }
}
