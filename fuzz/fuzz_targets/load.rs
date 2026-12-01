//! Load every font in the input and read everything `otf-fonts-core` exposes.
//! No input may panic, and loading must stay bounded in time and memory.
#![no_main]

use std::sync::Arc;

use libfuzzer_sys::fuzz_target;
use otf_fonts_core::Font;

/// Collections can claim millions of fonts; each one is still bounded, but
/// the run would time out without finding anything new.
const MAX_FONTS: u32 = 16;

fuzz_target!(|data: &[u8]| {
    let Ok(count) = Font::count(data) else {
        return;
    };
    let data: Arc<[u8]> = Arc::from(data);
    for index in 0..count.min(MAX_FONTS) {
        let Ok(font) = Font::from_bytes(data.clone(), index) else {
            continue;
        };
        let info = font.info();
        let _ = font.metrics(12.0);
        let _ = font.metrics(f32::from(info.units_per_em.max(1)));
        // A malformed cmap can make iteration and lookup disagree (overlapping
        // segments, say), so only absence of panics is checked here.
        for (ch, _) in font.chars().take(4096) {
            let _ = font.glyph_id(ch);
        }
    }
});
