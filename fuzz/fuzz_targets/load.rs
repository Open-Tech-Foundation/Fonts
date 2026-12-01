//! Load every font in the input and read everything `otf-fonts-core` exposes:
//! info, metrics, coverage, and outlines and advances at the default instance
//! and at each axis's extremes. No input may panic, and every call must stay
//! bounded in time and memory.
#![no_main]

use std::sync::Arc;

use libfuzzer_sys::fuzz_target;
use otf_fonts_core::{Font, GlyphId, Path, Variations};

/// Collections can claim millions of fonts; each one is still bounded, but
/// the run would time out without finding anything new.
const MAX_FONTS: u32 = 16;
/// Glyphs drawn per instance. Reading is lazy per glyph, so a few hundred
/// reach every table-level code path without slowing each run.
const MAX_GLYPHS: u32 = 256;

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
        // A malformed cmap can make iteration and lookup disagree (overlapping
        // segments, say), so only absence of panics is checked here.
        for (ch, _) in font.chars().take(4096) {
            let _ = font.glyph_id(ch);
        }

        let mut locations = vec![Variations::new()];
        for axis in info.axes.iter().take(4) {
            locations.push(Variations::new().set(axis.tag, axis.min));
            locations.push(Variations::new().set(axis.tag, axis.max));
        }
        for (i, variations) in locations.iter().enumerate() {
            // Alternate a design-unit size with a small one, so both the
            // unscaled and the 26.6 scaled paths run.
            let size = if i % 2 == 0 {
                f32::from(info.units_per_em.max(1))
            } else {
                13.0
            };
            let Ok(instance) = font.instance(size, variations) else {
                continue;
            };
            let _ = instance.metrics();
            for glyph in 0..info.glyph_count.min(MAX_GLYPHS) {
                let _ = instance.advance(GlyphId(glyph));
                let mut path = Path::default();
                let _ = instance.outline(GlyphId(glyph), &mut path);
            }
        }
    }
});
