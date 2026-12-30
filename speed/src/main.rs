//! What preparing a paragraph, its content widths and a line cost, in a
//! published release and in the working tree.
//!
//! `cargo run --release` in this directory (`tsr speed`). Prints milliseconds,
//! the fastest of twelve rounds that go back and forth between the two, and the
//! load of the machine before and after: over 1, the numbers are not to be
//! trusted. RESULTS.md has those of a machine at rest.
//!
//! The first eight texts are each hard in their own way, and as long as 131,072
//! steps of work allow. They repeat themselves, so the next three do not.

use std::fmt::Write;
use std::ops::Range;

const ROUNDS: usize = 12;

/// The bundled fonts, as a browser has them.
const FONTS: [&str; 4] = [
    "NotoSans-Regular.ttf",
    "NotoSansSymbols2-Subset.ttf",
    "NotoSansMath-Subset.ttf",
    "NotoSansSymbols-Subset.ttf",
];

/// A text, with the places of its inline boxes.
struct Case {
    name: &'static str,
    text: String,
    boxes: Vec<Range<usize>>,
    /// How often each call runs in a round, for those too short to time.
    times: u32,
}

/// The milliseconds of `Paragraph::new`, `min_content_width`,
/// `max_content_width` and one line without a limit to its width.
type Times = [f64; 4];

macro_rules! side {
    ($side:ident, $core:ident, $shape:ident, $layout:ident) => {
        mod $side {
            use std::hint::black_box;
            use std::time::Instant;

            use $core::{Font, Variations};
            use $layout::{
                InlineBox, InlineEdge, LayoutOptions, LineOptions, Paragraph, Span, Style,
            };
            use $shape::Shaper;

            pub fn stack() -> Vec<Shaper> {
                let load = |name| {
                    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../crates");
                    let data = std::fs::read(format!("{root}/otf-fonts-bundled/fonts/{name}"));
                    let font = Font::from_bytes(data.unwrap().into(), 0).unwrap();
                    Shaper::new(&font, &Variations::new()).unwrap()
                };
                super::FONTS.map(load).to_vec()
            }

            pub fn measure(stack: &[Shaper], case: &super::Case) -> super::Times {
                let edge = InlineEdge::new(0.0, 0.0, 1.0);
                let new = |range: &std::ops::Range<usize>| InlineBox::new(range.clone());
                let boxes = case.boxes.iter().map(|b| new(b).edges(edge, edge));
                let boxes: Vec<InlineBox> = boxes.collect();
                let base = Style::new(stack, 16.0);
                let spans = [Span::text(0..case.text.len(), base)];
                let options = LayoutOptions::new(16.0);
                let new = || Paragraph::new(&case.text, &base, &spans, &boxes, &options).unwrap();
                let time = |run: &dyn Fn()| {
                    // Once more first, as the call before left other code and
                    // data in the caches.
                    run();
                    let start = Instant::now();
                    (0..case.times).for_each(|_| run());
                    start.elapsed().as_secs_f64() * 1e3 / f64::from(case.times)
                };
                let p = new();
                let line = LineOptions::new(1e9);
                [
                    time(&|| drop(black_box(new()))),
                    time(&|| {
                        black_box(p.min_content_width().unwrap());
                    }),
                    time(&|| {
                        black_box(p.max_content_width().unwrap());
                    }),
                    time(&|| drop(black_box(p.line(0, &line).unwrap()))),
                ]
            }
        }
    };
}

side!(old, old_core, old_shape, old_layout);
side!(new, new_core, new_shape, new_layout);

const WORDS: [&str; 16] = [
    "the", "quick", "brown", "fox", "waffle", "over", "AV", "lazy", "dog", "rivers", "of", "Tokyo",
    "find", "type", "jumps", "café",
];

fn cases() -> Vec<Case> {
    let case = |name, text: String, boxes| Case {
        name,
        text,
        boxes,
        times: 1,
    };
    let plain = |name, part: &str, count| case(name, part.repeat(count), Vec::new());
    let mut cases = vec![
        plain("words", "word ", 21_824),
        plain("no breaks", "a", 131_008),
        plain("Hebrew", "אב ", 21_824),
        plain("both ways", "א a 1 ", 13_056),
        case(
            "marks",
            format!("a{}", "\u{301}".repeat(65_472)),
            Vec::new(),
        ),
        plain("breaks", "a\n", 65_472),
        case(
            "boxes",
            "a".repeat(65_472),
            (0..65_472).map(|at| at..at + 1).collect(),
        ),
        Case {
            times: 20,
            ..case("nested", "a ".repeat(320), vec![0..640; 320])
        },
    ];

    // A xorshift generator.
    let mut state = 1u64;
    let mut word = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        WORDS[(state % 16) as usize]
    };
    let mut lines = String::new();
    for i in 0..5_000 {
        writeln!(lines, "{i} {} {} {}", word(), word(), word()).unwrap();
    }
    cases.push(case("varied lines", lines, Vec::new()));
    let (mut boxed, mut boxes) = (String::new(), Vec::new());
    for _ in 0..13_000 {
        let start = boxed.len();
        boxed.push_str(word());
        boxes.push(start..boxed.len());
        boxed.push(' ');
    }
    cases.push(case("varied boxes", boxed, boxes));
    let prose: Vec<&str> = (0..22_000).map(|_| word()).collect();
    cases.push(case("prose", prose.join(" "), Vec::new()));
    cases
}

fn print_load() {
    // Linux only.
    if let Ok(load) = std::fs::read_to_string("/proc/loadavg") {
        println!("\nload {}", load.trim());
    }
}

fn main() {
    let (old_stack, new_stack) = (old::stack(), new::stack());
    print_load();
    println!("\n| ms: before → after | bytes | `new` | `min` | `max` | one line |");
    println!("|---|---|---|---|---|---|");
    for case in cases() {
        let (mut before, mut after) = ([f64::INFINITY; 4], [f64::INFINITY; 4]);
        for _ in 0..ROUNDS {
            let least = |a: Times, b: Times| std::array::from_fn(|i| a[i].min(b[i]));
            before = least(before, old::measure(&old_stack, &case));
            after = least(after, new::measure(&new_stack, &case));
        }
        print!("| {} | {} |", case.name, case.text.len());
        for (before, after) in before.iter().zip(after) {
            print!(" {before:.2} → {after:.2} |");
        }
        println!();
    }
    print_load();
}
