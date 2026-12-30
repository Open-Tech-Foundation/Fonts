//! What preparing a paragraph costs, and its smallest width, for eight kinds
//! of text that are each hard in their own way. The lengths are the longest
//! that 131,072 steps of work allow.
//!
//! `cargo bench -p otf-fonts-layout --bench texts -- [KIND] [ROUNDS]`. Prints
//! the fastest of the rounds, in milliseconds.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::hint::black_box;
use std::time::Instant;

use otf_fonts_core::{Font, Variations};
use otf_fonts_layout::{InlineBox, InlineEdge, LayoutOptions, LineOptions, Paragraph, Span, Style};
use otf_fonts_shape::Shaper;

/// Each with how many of its parts are in the text.
const KINDS: [(&str, usize); 8] = [
    ("words", 21_824),
    ("no breaks", 131_008),
    ("Hebrew", 21_824),
    ("both ways", 13_056),
    ("marks", 65_472),
    ("breaks", 65_472),
    ("boxes", 65_472),
    ("nested", 320),
];

/// The bundled fonts, as a browser has them.
const NAMES: [&str; 4] = [
    "NotoSans-Regular.ttf",
    "NotoSansSymbols2-Subset.ttf",
    "NotoSansMath-Subset.ttf",
    "NotoSansSymbols-Subset.ttf",
];

fn text(kind: &str, count: usize) -> (String, Vec<InlineBox>) {
    let edge = InlineEdge::new(0.0, 0.0, 1.0);
    let new = |range| InlineBox::new(range).edges(edge, edge);
    match kind {
        "words" => ("word ".repeat(count), Vec::new()),
        "no breaks" => ("a".repeat(count), Vec::new()),
        "Hebrew" => ("אב ".repeat(count), Vec::new()),
        "both ways" => ("א a 1 ".repeat(count), Vec::new()),
        "marks" => (format!("a{}", "\u{301}".repeat(count)), Vec::new()),
        "breaks" => ("a\n".repeat(count), Vec::new()),
        "boxes" => {
            let boxes = (0..count).map(|at| new(at..at + 1)).collect();
            ("a".repeat(count), boxes)
        }
        // Around many lines, each of which has a piece of all.
        _ => {
            let text = "a ".repeat(count);
            let boxes = (0..count).map(|_| new(0..text.len())).collect();
            (text, boxes)
        }
    }
}

fn shaper(name: &str) -> Shaper {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let data = std::fs::read(format!("{root}/crates/otf-fonts-bundled/fonts/{name}")).unwrap();
    let font = Font::from_bytes(data.into(), 0).unwrap();
    Shaper::new(&font, &Variations::new()).unwrap()
}

/// The fastest of some rounds, in milliseconds.
fn fastest<T>(rounds: usize, mut run: impl FnMut() -> T) -> f64 {
    let times = (0..rounds).map(|_| {
        let start = Instant::now();
        black_box(run());
        start.elapsed().as_secs_f64() * 1e3
    });
    times.fold(f64::INFINITY, f64::min)
}

fn main() {
    let args: Vec<String> = (std::env::args().skip(1))
        .filter(|a| !a.starts_with("--"))
        .collect();
    let rounds = args.iter().find_map(|a| a.parse().ok()).unwrap_or(7);
    let only = args.iter().find(|a| a.parse::<usize>().is_err());
    let stack = NAMES.map(shaper);
    let base = Style::new(&stack, 16.0);
    println!(
        "{:12}{:>9}{:>9}{:>9}{:>9}{:>9}{:>9}",
        "ms", "bytes", "new", "own", "line", "min", "max"
    );
    for (kind, count) in KINDS {
        if only.is_some_and(|o| o != kind) {
            continue;
        }
        let (text, boxes) = text(kind, count);
        let options = LayoutOptions::new(16.0);
        let spans = [Span::text(0..text.len(), base)];
        let new = || Paragraph::new(&text, &base, &spans, &boxes, &options).unwrap();
        let p = new();
        // Without the time to copy the paragraph first.
        let own = || {
            let p = new();
            let start = Instant::now();
            let p = black_box(p.into_owned());
            (start.elapsed(), p).0.as_secs_f64() * 1e3
        };
        let line = || p.line(0, &LineOptions::new(1e9)).unwrap();
        println!(
            "{kind:12}{:>9}{:>9.1}{:>9.2}{:>9.1}{:>9.1}{:>9.1}",
            text.len(),
            fastest(rounds, new),
            (0..rounds).map(|_| own()).fold(f64::INFINITY, f64::min),
            fastest(rounds, line),
            fastest(rounds, || p.min_content_width().unwrap()),
            fastest(rounds, || p.max_content_width().unwrap()),
        );
    }
}
