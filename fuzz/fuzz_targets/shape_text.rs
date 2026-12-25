//! Itemize and shape hostile text (bidi controls, isolates, marks, mixed
//! scripts) across the committed fonts. The first byte picks options; the
//! rest is the text. Every byte of the text must land in exactly one run.
//!
//! An input reaches the target if its text shapes into two runs or more.
#![no_main]

use std::sync::{Arc, OnceLock};

use libfuzzer_sys::fuzz_target;
use otf_fonts_fuzz::record;
use otf_fonts_core::{Font, Tag, Variations};
use otf_fonts_shape::{Direction, ShapeOptions, Shaper, shape_text};

fn stack() -> &'static [Shaper] {
    static STACK: OnceLock<Vec<Shaper>> = OnceLock::new();
    STACK.get_or_init(|| {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../corpus/fonts/");
        [
            "Cantarell-VF.otf",
            "NotoSansTamil-Regular.ttf",
            "NotoSansArabic-Regular.ttf",
            "NotoSansHebrew-Regular.ttf",
        ]
        .iter()
        .filter_map(|name| std::fs::read(format!("{dir}{name}")).ok())
        .filter_map(|bytes| Font::from_bytes(Arc::from(bytes), 0).ok())
        .filter_map(|font| Shaper::new(&font, &Variations::new()).ok())
        .collect()
    })
}

fuzz_target!(|data: &[u8]| {
    record(run(data));
});

fn run(data: &[u8]) -> bool {
    let Some((&flags, rest)) = data.split_first() else {
        return false;
    };
    // Bound each run so the fuzzer explores many inputs rather than a few
    // whole font files read as text; shaping is linear in the length.
    let text = String::from_utf8_lossy(&rest[..rest.len().min(16 * 1024)]);
    let mut options = ShapeOptions::new(12.0);
    options.direction = match flags & 3 {
        1 => Some(Direction::LeftToRight),
        2 => Some(Direction::RightToLeft),
        _ => None,
    };
    if flags & 4 != 0 {
        options = options.feature(Tag::new(b"liga"), 0);
    }
    if flags & 8 != 0 {
        options = options.language("ar");
    }
    let Ok(shaped) = shape_text(stack(), &text, &options) else {
        return false;
    };
    let mut at = 0;
    for run in &shaped.runs {
        assert_eq!(run.range.start, at, "runs must tile the text");
        at = run.range.end;
    }
    assert_eq!(at, text.len());
    let _ = shaped.visual_runs();
    shaped.runs.len() >= 2
}
