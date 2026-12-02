//! Decode hostile WOFF and WOFF2 files. Every outcome is an error or a font
//! that loads (or is refused) without panicking, within the size limit.
#![no_main]

use libfuzzer_sys::fuzz_target;
use otf_fonts_core::Font;
use otf_fonts_woff::{Options, decode_with};

fuzz_target!(|data: &[u8]| {
    // A small limit keeps each run fast; the limit itself is under test.
    let options = Options::new().max_size(16 << 20);
    let Ok(font) = decode_with(data, &options) else {
        return;
    };
    assert!(font.len() <= 16 << 20);
    if let Ok(font) = Font::from_bytes(font.into(), 0) {
        let _ = font.info();
        let _ = font.chars().count();
    }
});
