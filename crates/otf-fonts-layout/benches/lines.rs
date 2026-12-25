//! What a line of a `Paragraph` costs, in paragraphs from a thousand to a
//! million bytes long: it must not grow with the paragraph.
//!
//! `cargo bench -p otf-fonts-layout`. Fails if a line of the longest costs
//! over three times one of the shortest: a thousand times the text leaves the
//! processor's caches, which is not free.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::time::Instant;

use otf_fonts_core::{Font, Variations};
use otf_fonts_layout::{
    DecorationBreak, InlineBox, InlineEdge, LayoutOptions, LineOptions, Paragraph, Span, Style,
    WordBreak,
};
use otf_fonts_shape::Shaper;

const SIZES: [usize; 4] = [1_000, 10_000, 100_000, 1_000_000];
/// Places timed together with the lines that follow from each, so that lines
/// start where others end, and how often; the fastest counts.
const PLACES: usize = 50;
const LINES: usize = 4;
const ROUNDS: usize = 50;

fn load(path: &str) -> Shaper {
    let path = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
    let font = Font::from_bytes(std::fs::read(path).unwrap().into(), 0).unwrap();
    Shaper::new(&font, &Variations::new()).unwrap()
}

fn main() {
    let stack = [
        load("crates/otf-fonts-bundled/fonts/NotoSans-Regular.ttf"),
        load("corpus/fonts/NotoSansArabic-Regular.ttf"),
    ];
    let latin = "The office staff waffled over AV cables, To and fro. ";
    let arabic = "السلام عليكم ورحمة الله وبركاته يا أصدقاء ";
    let mixed = format!("{latin}{arabic}");
    let mut grew = false;
    println!("microseconds a line, in a paragraph of");
    println!(
        "{:24}{:>9}{:>9}{:>9}{:>9}",
        "", "1 kB", "10 kB", "100 kB", "1 MB"
    );
    for (name, phrase, word_break) in [
        ("Latin", latin, WordBreak::Normal),
        ("Arabic", arabic, WordBreak::Normal),
        ("mixed, styled, in boxes", &mixed, WordBreak::Normal),
        ("Latin, broken in words", latin, WordBreak::BreakAll),
        ("Arabic, broken in words", arabic, WordBreak::BreakAll),
    ] {
        let styled = name.starts_with("mixed");
        let mut costs = Vec::new();
        for size in SIZES {
            let text = phrase.repeat(size / phrase.len());
            let options = LayoutOptions::new(16.0).word_break(word_break);
            let base = Style::new(&stack, 16.0);
            let big = Style::new(&stack, 20.0);
            let starts: Vec<usize> = (0..text.len()).step_by(phrase.len()).collect();
            let mut spans = Vec::new();
            let mut boxes = Vec::new();
            if styled {
                let side = InlineEdge::new(0.0, 1.0, 2.0);
                boxes.push(InlineBox::new(0..text.len()));
                for &at in &starts {
                    spans.push(Span::text(at..at + 11, big));
                    spans.push(Span::text(at + 11..at + phrase.len(), base));
                    boxes.push(
                        InlineBox::new(at + 4..at + 40)
                            .edges(side, side)
                            .decoration_break(DecorationBreak::Clone),
                    );
                }
            } else {
                spans.push(Span::text(0..text.len(), base));
            }
            let p = Paragraph::new(&text, &base, &spans, &boxes, &options).unwrap();
            // From all over the text, so that the end counts too.
            let places: Vec<usize> = (0..PLACES)
                .map(|i| starts[i * 7919 % starts.len()])
                .filter(|&at| at + 100 * LINES < text.len())
                .collect();
            let time = |_| {
                let start = Instant::now();
                for (i, &at) in places.iter().enumerate() {
                    let options = LineOptions::new(250.0 + (i % 5) as f32 * 30.0);
                    let mut at = at;
                    for _ in 0..LINES {
                        at = p.line(at, &options).unwrap().unwrap().next;
                    }
                }
                start.elapsed().as_secs_f64() * 1e6 / (places.len() * LINES) as f64
            };
            costs.push((0..ROUNDS).map(time).fold(f64::INFINITY, f64::min));
        }
        print!("{name:24}");
        costs.iter().for_each(|c| print!("{c:9.1}"));
        println!();
        grew |= costs[costs.len() - 1] > 3.0 * costs[0];
    }
    assert!(!grew, "a line costs more in a longer paragraph");
}
