//! Shape fixed text in many scripts with a hostile font: every table the
//! shaper reads (cmap, GSUB, GPOS, GDEF, morx, kerx...) comes from the input.
//!
//! An input reaches the target if its font shapes one of the texts.
#![no_main]

use std::sync::Arc;

use libfuzzer_sys::fuzz_target;
use otf_fonts_fuzz::record;
use otf_fonts_core::{Font, Variations};
use otf_fonts_shape::{ShapeOptions, Shaper, shape_text};

const SAMPLES: [&str; 6] = [
    "office affluent AV To.",
    "வணக்கம் க்ஷ ஸ்ரீ",
    "नमस्ते र्क",
    "مرحبا لا ١٢٣",
    "שָׁלוֹם abc",
    "สวัสดี 日本語",
];

fuzz_target!(|data: &[u8]| {
    record(run(data));
});

fn run(data: &[u8]) -> bool {
    let Ok(font) = Font::from_bytes(Arc::from(data), 0) else {
        return false;
    };
    let mut locations = vec![Variations::new()];
    if let Some(axis) = font.info().axes.first() {
        locations.push(Variations::new().set(axis.tag, axis.max));
    }
    let mut reached = false;
    for variations in &locations {
        let Ok(shaper) = Shaper::new(&font, variations) else {
            continue;
        };
        let options = ShapeOptions::new(1000.0);
        for text in SAMPLES {
            reached |= shaper.shape(text, &options).is_ok();
        }
        let _ = shape_text(
            std::slice::from_ref(&shaper),
            SAMPLES.concat().as_str(),
            &options,
        );
    }
    reached
}
