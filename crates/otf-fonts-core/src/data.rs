//! The bytes of a font file.

use core::fmt;
use core::ops::Deref;
use std::sync::Arc;

/// The bytes of a font file: shared, or compiled into the program.
///
/// Cloning never copies the bytes. It derefs to `[u8]`, and is made with
/// `into()` from an `Arc<[u8]>`, a `Vec<u8>` or a `&'static [u8]`. Bytes in the
/// program, as from `include_bytes!`, are used where they are: the system reads
/// them from the file when they are touched, and has them in memory once for all
/// processes of the program.
#[derive(Clone)]
pub struct FontData(Bytes);

#[derive(Clone)]
enum Bytes {
    Static(&'static [u8]),
    Shared(Arc<[u8]>),
}

impl Deref for FontData {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match &self.0 {
            Bytes::Static(data) => data,
            Bytes::Shared(data) => data,
        }
    }
}

impl AsRef<[u8]> for FontData {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl From<&'static [u8]> for FontData {
    fn from(data: &'static [u8]) -> Self {
        Self(Bytes::Static(data))
    }
}

impl From<Arc<[u8]>> for FontData {
    fn from(data: Arc<[u8]>) -> Self {
        Self(Bytes::Shared(data))
    }
}

impl From<Vec<u8>> for FontData {
    fn from(data: Vec<u8>) -> Self {
        Arc::<[u8]>::from(data).into()
    }
}

impl fmt::Debug for FontData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let is_static = matches!(self.0, Bytes::Static(_));
        f.debug_struct("FontData")
            .field("len", &self.len())
            .field("static", &is_static)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_clone_copies_the_bytes() {
        static BYTES: [u8; 3] = [1, 2, 3];
        let fixed = FontData::from(&BYTES[..]);
        assert!(core::ptr::eq(&*fixed.clone(), &BYTES[..]));
        let shared: Arc<[u8]> = Arc::from(&BYTES[..]);
        let data = FontData::from(shared.clone());
        assert!(core::ptr::eq(&*data.clone(), &*shared));
        assert_eq!(*FontData::from(vec![1, 2, 3]), BYTES);
        assert_eq!(format!("{fixed:?}"), "FontData { len: 3, static: true }");
        assert_eq!(format!("{data:?}"), "FontData { len: 3, static: false }");
    }
}
