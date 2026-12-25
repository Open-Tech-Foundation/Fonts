//! Load every font in the input and read everything `otf-fonts-core` exposes:
//! info, metrics, coverage, palettes, bitmap glyphs, and outlines, advances and colour
//! glyphs (format, clip box and paint walk) at the default instance and at
//! each axis's extremes. No input may panic, and every call must stay
//! bounded in time and memory.
//!
//! An input reaches the target if a font loads and one of its instances is read.
#![no_main]

use std::sync::Arc;

use libfuzzer_sys::fuzz_target;
use otf_fonts_fuzz::record;
use otf_fonts_core::{
    Brush, ColorPainter, CompositeMode, Font, GlyphId, Path, Rect, Transform, Variations,
};

/// Collections can claim millions of fonts; each one is still bounded, but
/// the run would time out without finding anything new.
const MAX_FONTS: u32 = 16;
/// Glyphs drawn per instance. Reading is lazy per glyph, so a few hundred
/// reach every table-level code path without slowing each run.
const MAX_GLYPHS: u32 = 256;

fuzz_target!(|data: &[u8]| {
    record(run(data));
});

fn run(data: &[u8]) -> bool {
    let Ok(count) = Font::count(data) else {
        return false;
    };
    let data: Arc<[u8]> = Arc::from(data);
    let mut reached = false;
    for index in 0..count.min(MAX_FONTS) {
        let Ok(font) = Font::from_bytes(data.clone(), index) else {
            continue;
        };
        let info = font.info();
        let _ = font.metrics(12.0);
        let palettes = font.palette_count().unwrap_or(0);
        for palette in 0..palettes.min(4) {
            let _ = font.palette(palette);
        }
        let _ = font.palette(palettes);
        let _ = font.bitmap_sizes();
        for glyph in 0..info.glyph_count.min(MAX_GLYPHS) {
            for ppem in [16.0, 64.0, 300.0] {
                if let Ok(Some(bitmap)) = font.bitmap(GlyphId(glyph), ppem) {
                    // Every factor is bounded (u16 units per em, ppem at
                    // least 1), so the placement is finite and ordered.
                    let r = bitmap.rect;
                    assert!(r.x_min <= r.x_max && r.y_min <= r.y_max, "{r:?}");
                }
            }
        }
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
            reached = true;
            let _ = instance.metrics();
            for glyph in 0..info.glyph_count.min(MAX_GLYPHS) {
                let _ = instance.advance(GlyphId(glyph));
                let mut path = Path::default();
                let _ = instance.outline(GlyphId(glyph), &mut path);
                let _ = instance.color_format(GlyphId(glyph));
                let _ = instance.color_clip_box(GlyphId(glyph));
                let mut painter = Balance::default();
                if let Ok(Some(_)) = instance.paint_color(GlyphId(glyph), &mut painter) {
                    // A walk that succeeds pops everything it pushes.
                    assert_eq!(painter.depth, 0, "unbalanced walk of glyph {glyph}");
                }
            }
        }
    }
    reached
}

/// Checks that pushes and pops nest, and reads every brush.
#[derive(Default)]
struct Balance {
    depth: i64,
}

impl ColorPainter for Balance {
    fn push_transform(&mut self, _: Transform) {
        self.depth += 1;
    }
    fn pop_transform(&mut self) {
        self.depth -= 1;
    }
    fn push_clip_glyph(&mut self, _: GlyphId) {
        self.depth += 1;
    }
    fn push_clip_box(&mut self, _: Rect) {
        self.depth += 1;
    }
    fn pop_clip(&mut self) {
        self.depth -= 1;
    }
    fn fill(&mut self, brush: Brush<'_>) {
        if let Brush::LinearGradient { stops, .. }
        | Brush::RadialGradient { stops, .. }
        | Brush::SweepGradient { stops, .. } = brush
        {
            std::hint::black_box(stops.iter().map(|s| s.offset).sum::<f32>());
        }
    }
    fn push_layer(&mut self, _: CompositeMode) {
        self.depth += 1;
    }
    fn pop_layer(&mut self) {
        self.depth -= 1;
    }
}
