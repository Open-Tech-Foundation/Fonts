//! Golden tests: each case lays out text with the fonts in `corpus/fonts`
//! and compares a text description of every line (its text, position,
//! width, baseline and runs in visual order) with `tests/golden/<case>.txt`.
//!
//! Run with `UPDATE_GOLDEN=1` to rewrite the files after a deliberate
//! change, then review the diff. `cargo run --example svg` draws any case
//! for checking by eye.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::fmt::Write as _;

use otf_fonts_core::{Font, Variations};
use otf_fonts_layout::{Align, Layout, LayoutOptions, LineHeight, OverflowWrap, layout};
use otf_fonts_shape::{Direction, Shaper};

fn shaper(name: &str) -> Shaper {
    let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
    let font = Font::from_bytes(std::fs::read(&path).unwrap().into(), 0).unwrap();
    Shaper::new(&font, &Variations::new()).unwrap()
}

fn stack() -> Vec<Shaper> {
    [
        "Cantarell-VF.otf",
        "NotoSansTamil-Regular.ttf",
        "NotoSansArabic-Regular.ttf",
        "NotoSansHebrew-Regular.ttf",
    ]
    .iter()
    .map(|n| shaper(n))
    .collect()
}

fn hebrew_first() -> Vec<Shaper> {
    let mut s = stack();
    s.rotate_right(1);
    s
}

/// One decimal: enough to catch layout changes, robust to float noise.
fn n(v: f32) -> String {
    format!("{:.1}", v + 0.0)
}

fn describe(text: &str, block: &Layout) -> String {
    let mut out = String::new();
    writeln!(
        out,
        "block width={} height={} truncated={} missing={:?}",
        n(block.width),
        n(block.height),
        block.truncated,
        block.missing
    )
    .unwrap();
    for (i, line) in block.lines.iter().enumerate() {
        writeln!(
            out,
            "line {i} {:?} x={} width={} top={} baseline={} height={}{}",
            &text[line.content.clone()],
            n(line.x),
            n(line.width),
            n(line.top),
            n(line.baseline),
            n(line.height),
            if line.ellipsis { " ellipsis" } else { "" }
        )
        .unwrap();
        for run in &line.runs {
            let first_x = run.glyphs.first().map_or(0.0, |g| g.x);
            let label = if run.ellipsis {
                "<ellipsis>".to_string()
            } else {
                format!("{:?}", &text[run.range.clone()])
            };
            writeln!(
                out,
                "  run font={} level={} x={} glyphs={} {label}",
                run.font,
                run.level,
                n(first_x),
                run.glyphs.len()
            )
            .unwrap();
        }
    }
    out
}

fn check(case: &str, stack: &[Shaper], text: &str, options: &LayoutOptions) {
    let block = layout(stack, text, options).unwrap();
    let got = describe(text, &block);
    let path = format!("{}/tests/golden/{case}.txt", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(format!("{}/tests/golden", env!("CARGO_MANIFEST_DIR"))).unwrap();
        std::fs::write(&path, &got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{path} missing: run with UPDATE_GOLDEN=1"));
    assert_eq!(
        got, want,
        "{case}: layout changed (UPDATE_GOLDEN=1 to accept)"
    );
}

const MIXED: &str = "Invoice 1042 — வணக்கம் உலகம். The quick brown fox jumps over the lazy dog; مرحبا بالعالم (Arabic) and שלום עולם in one paragraph.\nSecond paragraph.";

#[test]
fn wrap_start() {
    check(
        "wrap_start",
        &stack(),
        MIXED,
        &LayoutOptions::new(24.0).width(360.0),
    );
}

#[test]
fn wrap_end() {
    let o = LayoutOptions::new(24.0).width(360.0).align(Align::End);
    check("wrap_end", &stack(), MIXED, &o);
}

#[test]
fn wrap_center() {
    let o = LayoutOptions::new(24.0).width(360.0).align(Align::Center);
    check("wrap_center", &stack(), MIXED, &o);
}

#[test]
fn wrap_justify() {
    let o = LayoutOptions::new(24.0).width(360.0).align(Align::Justify);
    check("wrap_justify", &stack(), MIXED, &o);
}

const RTL: &str =
    "שלום עולם, this is English inside Hebrew 123, ועוד מילים בעברית כדי לשבור שורות.";

#[test]
fn rtl_paragraph_start() {
    // Start is the right edge in a right-to-left paragraph.
    let o = LayoutOptions::new(24.0).width(300.0);
    check("rtl_start", &hebrew_first(), RTL, &o);
}

#[test]
fn rtl_paragraph_justify() {
    let o = LayoutOptions::new(24.0).width(300.0).align(Align::Justify);
    check("rtl_justify", &hebrew_first(), RTL, &o);
}

#[test]
fn rtl_forced_on_english() {
    let mut o = LayoutOptions::new(24.0).width(300.0);
    o.shape.direction = Some(Direction::RightToLeft);
    check("rtl_forced", &stack(), "Hello, world (in an RTL box).", &o);
}

#[test]
fn arabic_paragraph() {
    let mut s = stack();
    s.swap(0, 2);
    let text =
        "مرحبا بالعالم، هذه فقرة عربية طويلة لاختبار التفاف الأسطر مع رقم ١٢٣ و English words.";
    check("arabic", &s, text, &LayoutOptions::new(24.0).width(320.0));
}

#[test]
fn max_lines_with_ellipsis() {
    let o = LayoutOptions::new(24.0).width(360.0).max_lines(2, "…");
    check("max_lines", &stack(), MIXED, &o);
}

#[test]
fn rtl_ellipsis_goes_left() {
    let o = LayoutOptions::new(24.0).width(300.0).max_lines(1, "…");
    check("rtl_ellipsis", &hebrew_first(), RTL, &o);
}

#[test]
fn nowrap_ellipsis() {
    let o = LayoutOptions::new(24.0).width(200.0).no_wrap("...");
    check(
        "nowrap",
        &stack(),
        "A single line that is far too long to fit",
        &o,
    );
}

#[test]
fn long_word_breaks() {
    let o = LayoutOptions::new(24.0).width(150.0);
    check(
        "long_word",
        &stack(),
        "Supercalifragilisticexpialidocious words",
        &o,
    );
}

#[test]
fn long_word_overflows_without_overflow_wrap() {
    let mut o = LayoutOptions::new(24.0).width(150.0);
    o.overflow_wrap = OverflowWrap::Normal;
    check(
        "long_word_overflow",
        &stack(),
        "Supercalifragilisticexpialidocious words",
        &o,
    );
}

#[test]
fn hard_breaks_and_empty_lines() {
    let o = LayoutOptions::new(24.0).width(300.0);
    check(
        "hard_breaks",
        &stack(),
        "First line\n\nAfter an empty line\u{2028}same paragraph, new line\r\nLast",
        &o,
    );
}

#[test]
fn line_heights() {
    let text = "One two three four five six seven";
    let o = LayoutOptions::new(20.0)
        .width(150.0)
        .line_height(LineHeight::Relative(1.5));
    check("line_height_relative", &stack(), text, &o);
    let o = LayoutOptions::new(20.0)
        .width(150.0)
        .line_height(LineHeight::Fixed(40.0));
    check("line_height_fixed", &stack(), text, &o);
}

#[test]
fn tabs() {
    let text = "Name\tQty\tPrice\nApple\t3\t1.20";
    let options = LayoutOptions::new(16.0);
    check("tabs", &stack(), text, &options);

    // Columns line up: the text after each tab starts at the same x on both
    // lines, and no tab is drawn as .notdef.
    let block = layout(&stack(), text, &options).unwrap();
    let x_of = |line: usize, byte: usize| {
        block.lines[line]
            .runs
            .iter()
            .flat_map(|r| &r.glyphs)
            .find(|g| g.cluster as usize == byte)
            .unwrap()
            .x
    };
    let second = text.find("Apple").unwrap();
    assert_eq!(
        x_of(0, text.find("Qty").unwrap()),
        x_of(1, second + "Apple\t".len())
    );
    assert_eq!(
        x_of(0, text.find("Price").unwrap()),
        x_of(1, text.find("1.20").unwrap())
    );
    assert!(block.glyphs().all(|(_, g)| g.id.0 != 0));
}

#[test]
fn tamil_wraps_at_spaces() {
    let mut s = stack();
    s.swap(0, 1);
    let text = "தமிழ் ஒரு திராவிட மொழி ஆகும். இது இந்தியா மற்றும் இலங்கையில் பேசப்படுகிறது.";
    check("tamil", &s, text, &LayoutOptions::new(24.0).width(300.0));
}

/// Fallback fonts under the strut (D36): with Cantarell first, a line of
/// only Tamil, Arabic or Hebrew is still at least as tall as Cantarell at
/// the line height, as in a browser, so lines of one paragraph keep even
/// spacing. A fixed height is exact (D38): a span's box comes from its
/// first font, as in CSS, so fallback glyphs never make the line taller.
#[test]
fn fallback_strut() {
    let text = "Hello world\nவணக்கம் உலகம்\nمرحبا بالعالم\nשלום עולם";
    check(
        "fallback_strut",
        &stack(),
        text,
        &LayoutOptions::new(20.0).width(300.0),
    );
    check(
        "fallback_strut_fixed",
        &stack(),
        text,
        &LayoutOptions::new(20.0)
            .width(300.0)
            .line_height(LineHeight::Fixed(10.0)),
    );
}
