//! A font compiled into the program is never copied to the heap, by loading,
//! shaping or a collection: processes of one program share it in memory.

#![allow(clippy::unwrap_used)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use otf_fonts_core::{Collection, Font, Variations};
use otf_fonts_shape::{ShapeOptions, Shaper, shape_text};

/// Notes the largest allocation of this thread.
struct Largest;

thread_local! {
    static LARGEST: Cell<usize> = const { Cell::new(0) };
}

fn note(size: usize) {
    LARGEST.with(|n| n.set(n.get().max(size)));
}

// SAFETY: forwards to `System`, only noting sizes on the way.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for Largest {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: the caller's contract is `System`'s.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Largest = Largest;

/// The largest allocation that `font` and using it make.
fn largest(font: impl FnOnce() -> Font) -> usize {
    LARGEST.with(|n| n.set(0));
    let font = font();
    let shaper = Shaper::new(&font, &Variations::new()).unwrap();
    let shaped = shape_text(&[shaper], "Hello, world", &ShapeOptions::new(16.0)).unwrap();
    assert!(shaped.width() > 0.0);
    font.fingerprint();
    let mut fonts = Collection::new();
    let face = fonts.add(font);
    assert!(fonts.font(face).is_some());
    LARGEST.with(Cell::get)
}

#[test]
fn a_static_font_is_not_copied() {
    let file = otf_fonts_bundled::FONTS[0].data;
    let fixed = largest(|| Font::from_static(file, 0).unwrap());
    assert!(fixed < file.len() / 10, "{fixed} of {}", file.len());
    // The check sees a copy where there is one.
    assert!(largest(|| Font::from_bytes(file.into(), 0).unwrap()) >= file.len());

    LARGEST.with(|n| n.set(0));
    otf_fonts_bundled::add_to(&mut Collection::new());
    let bundled = LARGEST.with(Cell::get);
    assert!(bundled < file.len() / 10, "{bundled}");
}
