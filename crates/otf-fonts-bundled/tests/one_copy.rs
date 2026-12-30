//! Every crate of a program sees the same bundled fonts, so the binary holds
//! them once. A `const` would give each crate that uses it its own copy.

#![allow(clippy::unwrap_used)]

use otf_fonts_bundled::{FONTS, add_to};
use otf_fonts_core::{Collection, Font};

#[test]
fn the_binary_holds_each_font_once() {
    let mut fonts = Collection::new();
    for (face, bundled) in add_to(&mut fonts).into_iter().zip(&FONTS) {
        let added = fonts.font(face).unwrap();
        assert!(core::ptr::eq(added.data(), bundled.data));
        // One a caller loads is the same file too, with an equal fingerprint.
        let own = Font::from_static(bundled.data, 0).unwrap();
        assert!(core::ptr::eq(added.data(), own.data()));
        assert_eq!(added.fingerprint(), own.fingerprint());
    }
}
