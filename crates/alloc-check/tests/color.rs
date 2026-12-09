//! A colour glyph's walk and a bitmap lookup do not allocate: 2D-Engine walks one on every
//! glyph-cache miss inside a frame, where allocation is forbidden.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use otf_fonts_core::{
    Brush, ColorPainter, CompositeMode, Font, GlyphId, Rect, Tag, Transform, Variations,
};

/// Counts allocations made on this thread while `COUNTING` is set.
struct Counting;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: forwards to `System`, only counting on the way.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.with(Cell::get) {
            ALLOCATIONS.with(|n| n.set(n.get() + 1));
        }
        // SAFETY: the caller's contract is `System`'s.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Touches every argument, so nothing is optimized away, and allocates
/// nothing.
#[derive(Default)]
struct Sink(f32);

impl ColorPainter for Sink {
    fn push_transform(&mut self, t: Transform) {
        self.0 += t.dx;
    }
    fn pop_transform(&mut self) {}
    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        self.0 += glyph.0 as f32;
    }
    fn push_clip_box(&mut self, r: Rect) {
        self.0 += r.x_max;
    }
    fn pop_clip(&mut self) {}
    fn fill(&mut self, b: Brush<'_>) {
        if let Brush::LinearGradient { stops, .. }
        | Brush::RadialGradient { stops, .. }
        | Brush::SweepGradient { stops, .. } = b
        {
            self.0 += stops.iter().map(|s| s.offset).sum::<f32>();
        }
    }
    fn push_layer(&mut self, mode: CompositeMode) {
        self.0 += mode as u8 as f32;
    }
    fn pop_layer(&mut self) {}
}

#[test]
fn colour_glyphs_and_bitmaps_do_not_allocate() {
    let path = format!(
        "{}/../../corpus/fonts/NotoSansVF-Colr.ttf",
        env!("CARGO_MANIFEST_DIR")
    );
    let font = Font::from_bytes(std::fs::read(path).unwrap().into(), 0).unwrap();
    let instance = font
        .instance(1000.0, &Variations::new().set(Tag::new(b"wght"), 700.0))
        .unwrap();
    // Every glyph that walks without error: each brush, transforms, clips,
    // composites, reuse, COLRv0 and the variable glyph.
    let glyphs = [12, 16, 17, 18, 19, 20, 21, 22, 23, 24, 26, 29, 27];
    let mut sink = Sink::default();
    let walk = |sink: &mut Sink| {
        for glyph in glyphs {
            instance.paint_color(GlyphId(glyph), sink).unwrap();
            instance.color_clip_box(GlyphId(glyph)).unwrap();
            instance.color_format(GlyphId(glyph)).unwrap();
        }
    };
    walk(&mut sink); // warm-up
    COUNTING.with(|c| c.set(true));
    walk(&mut sink);
    COUNTING.with(|c| c.set(false));
    assert_eq!(ALLOCATIONS.with(Cell::get), 0);
    assert!(sink.0.is_finite());

    // Bitmap glyphs: the lookup borrows the image from the font.
    let read = |name: &str| {
        let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
        Font::from_bytes(std::fs::read(path).unwrap().into(), 0).unwrap()
    };
    let (emoji, sbix) = (
        read("NotoColorEmoji-Subset.ttf"),
        read("NotoSansVF-Sbix.ttf"),
    );
    let lookups = || {
        for glyph in 0..8 {
            std::hint::black_box(emoji.bitmap(GlyphId(glyph), 64.0).unwrap());
        }
        for glyph in [12, 16, 17, 24] {
            std::hint::black_box(sbix.bitmap(GlyphId(glyph), 40.0).unwrap());
        }
    };
    lookups(); // warm-up
    COUNTING.with(|c| c.set(true));
    lookups();
    COUNTING.with(|c| c.set(false));
    assert_eq!(ALLOCATIONS.with(Cell::get), 0);

    // Control: the counter does see an allocation.
    COUNTING.with(|c| c.set(true));
    drop(std::hint::black_box(Box::new(1u8)));
    COUNTING.with(|c| c.set(false));
    assert_eq!(ALLOCATIONS.with(Cell::get), 1);
}
