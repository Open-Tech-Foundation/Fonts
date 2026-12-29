//! Lay out hostile text with hostile options across the committed fonts.
//! The first four bytes pick the width, alignment, line height, limits and
//! language; the rest is the text. Lines must always tile the text in order, and
//! a limit on the work must give the same or its error.
//!
//! An input reaches the target if its text wraps.
#![no_main]

use std::sync::{Arc, OnceLock};

use libfuzzer_sys::fuzz_target;
use otf_fonts_core::{Font, Variations};
use otf_fonts_fuzz::{record, wraps};
use otf_fonts_layout::{Align, Error, LayoutOptions, LineHeight, layout};
use otf_fonts_shape::Shaper;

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
    let Some((head, rest)) = data.split_first_chunk::<4>() else {
        return false;
    };
    // Bound the work: layout is linear, but a fuzzer run should stay short.
    let text = String::from_utf8_lossy(&rest[..rest.len().min(4096)]);
    let mut options = LayoutOptions::new(12.0);
    options.width = match head[0] {
        0 => None,
        w => Some(f32::from(w)),
    };
    options.align = match head[1] % 6 {
        0 => Align::Start,
        1 => Align::End,
        2 => Align::Left,
        3 => Align::Right,
        4 => Align::Center,
        _ => Align::Justify,
    };
    options.align_last = otf_fonts_fuzz::align(head[1] / 6);
    options.line_height = match head[2] % 3 {
        0 => LineHeight::Normal,
        1 => LineHeight::Relative(f32::from(head[2]) / 64.0),
        _ => LineHeight::Fixed(f32::from(head[2]) / 4.0),
    };
    if head[3] & 1 != 0 {
        options = options.max_lines(usize::from(head[3] >> 4), "…");
    }
    if head[3] & 2 != 0 {
        options = options.no_wrap("...");
    }
    if head[3] & 2 == 0 {
        options.white_space = otf_fonts_fuzz::white_space(head[2] ^ head[1]);
    }
    options.overflow_wrap = match (head[3] & 4 == 0, head[3] & 0x80 == 0) {
        (false, _) => otf_fonts_layout::OverflowWrap::Normal,
        (true, true) => otf_fonts_layout::OverflowWrap::Anywhere,
        (true, false) => otf_fonts_layout::OverflowWrap::BreakWord,
    };
    options.word_break = match (head[3] >> 3) % 3 {
        0 => otf_fonts_layout::WordBreak::Normal,
        1 => otf_fonts_layout::WordBreak::BreakAll,
        _ => otf_fonts_layout::WordBreak::KeepAll,
    };
    options.shape.language = match (head[1] / 6) % 4 {
        0 => None,
        1 => Some("ja".to_owned()),
        2 => Some("tr".to_owned()),
        _ => Some("not a language!".to_owned()),
    };
    options.whole_pixels = otf_fonts_fuzz::whole_pixels(head[2]);
    let Ok(block) = layout(stack(), &text, &options) else {
        return false;
    };
    // A last line is as in a block aligned like it, and the others as without.
    if let Some(last) = options.align_last {
        let as_last = layout(stack(), &text, &options.clone().align(last)).unwrap();
        let mut auto = options.clone();
        auto.align_last = None;
        let as_others = layout(stack(), &text, &auto).unwrap();
        for (i, line) in block.lines.iter().enumerate() {
            let own = otf_fonts_fuzz::ends_lines(&text, line.range.end);
            let same = if own { &as_last } else { &as_others };
            assert_eq!(*line, same.lines[i], "alignment of the last line");
        }
    }
    // Under a limit it is the same, or the typed error.
    let max = u64::from(head[0] ^ head[3]) * 8;
    match layout(stack(), &text, &options.clone().max_work(max)) {
        Ok(limited) => assert_eq!(limited, block),
        Err(e) => assert_eq!(e, Error::TooMuchWork { max }),
    }
    let mut at = 0;
    for line in &block.lines {
        assert_eq!(line.range.start, at, "lines must tile the text");
        assert!(line.content.end <= line.range.end);
        at = line.range.end;
        if options.whole_pixels {
            assert!(line.ascent.fract() == 0.0 && line.descent.fract() == 0.0);
        }
    }
    if !block.truncated {
        assert_eq!(at, text.len());
    }
    assert!(block.height.is_finite() && block.width.is_finite());
    wraps(&text, &block)
}
