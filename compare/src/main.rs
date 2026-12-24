//! Lay out random paragraphs with the working tree and with a published
//! release, and compare everything in the results, to the bit.
//!
//! `cargo run --release [seconds] [seed]` in this directory (`tsr compare`),
//! on every core. Fonts come from `corpus/fonts`, and `corpus/external` if it
//! is fetched. Exits with an error at the first difference.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");

/// The stacks, as files; those that are not fetched are left out.
const STACKS: [&[&str]; 4] = [
    &[
        "corpus/fonts/Cantarell-VF.otf",
        "corpus/fonts/NotoSansTamil-Regular.ttf",
        "corpus/fonts/NotoSansArabic-Regular.ttf",
        "corpus/fonts/NotoSansHebrew-Regular.ttf",
        "corpus/external/noto/fonts/NotoSansDevanagari/full/ttf/NotoSansDevanagari-Regular.ttf",
        "corpus/external/noto/fonts/NotoSansThai/full/ttf/NotoSansThai-Regular.ttf",
        "corpus/external/noto-cjk/Sans/SubsetOTF/JP/NotoSansJP-Regular.otf",
    ],
    &[
        "crates/otf-fonts-bundled/fonts/NotoSans-Regular.ttf",
        "corpus/fonts/NotoSansArabic-Regular.ttf",
        "corpus/fonts/NotoSansHebrew-Regular.ttf",
    ],
    &[
        "corpus/external/source-sans/OTF/SourceSans3-Regular.otf",
        "corpus/fonts/NotoSansHebrew-Regular.ttf",
        "corpus/fonts/NotoSansArabic-Regular.ttf",
        "corpus/fonts/NotoSansJP-Subset.otf",
    ],
    // Rules that reach over 24 letters.
    &[
        "corpus/fonts/LongContext-Test.ttf",
        "corpus/fonts/Cantarell-VF.otf",
    ],
];

const FAR: &str = "bbbbbbbbbbbbbbbbbbbbbbbb";
const LATIN: [&str; 9] = [
    "office",
    "AV,",
    "To",
    "waffle",
    "(fi)",
    "fjord",
    "supercalifragilistic",
    "“LT”",
    "1/2",
];
const RIGHT_TO_LEFT: [&str; 9] = [
    "السلام",
    "عليكم",
    "وَرَحْمَةُ",
    "لا",
    "شكرا",
    "שלום",
    "עולם",
    "(שח)",
    "٤٢",
];
const OTHER: [&str; 16] = [
    "12.50",
    "வணக்கம்",
    "ஸ்ரீ",
    "क्षत्रिय",
    "हिन्दी",
    "ภาษาไทยน้ำใจ",
    "日本語、「かな」",
    "カナー",
    "\u{fffc}",
    "\u{fffc}",
    "a\u{301}e",
    "\u{202b}rlo",
    "\u{2067}iso\u{2069}",
    "\u{200b}",
    "🙂",
    "x\u{ad}y",
];
const REACHING: [&str; 6] = ["xa", "ay", FAR, FAR, "b", "a"];
const SEPARATORS: [&str; 12] = [
    " ", " ", " ", " ", " ", "  ", "\u{a0}", "", "", "\t", "\n", "\u{2029}",
];

/// A xorshift generator.
#[derive(Clone)]
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

fn random_text(r: &mut Random) -> String {
    let kind = r.below(5);
    let mut text = String::new();
    for _ in 0..r.below(40) {
        text += match kind {
            0 => r.pick(&LATIN),
            1 => r.pick(&RIGHT_TO_LEFT),
            2 => r.pick(&REACHING),
            _ => match r.below(3) {
                0 => r.pick(&LATIN),
                1 => r.pick(&RIGHT_TO_LEFT),
                _ => r.pick(&OTHER),
            },
        };
        // The long rules need their letters together.
        if kind != 2 || r.one_in(3) {
            text += r.pick(&SEPARATORS);
        }
    }
    text
}

/// The same code for each version of the crates, whose types differ. In
/// 0.9.1 `overflow_wrap` was a `bool`; its `true` is now `Anywhere`.
macro_rules! version {
    ($name:ident, $core:ident, $shape:ident, $layout:ident, $normal:expr, $anywhere:expr) => {
        mod $name {
            use super::{ROOT, Random, STACKS};
            use $core::{Font, Tag, Variations};
            use $layout::*;
            use $shape::{Direction, Feature, Shaper};

            pub fn stacks() -> Vec<Vec<Shaper>> {
                let load = |path: &&str| {
                    let bytes = std::fs::read(format!("{ROOT}/{path}")).ok()?;
                    let font = Font::from_bytes(bytes.into(), 0).unwrap();
                    Some(Shaper::new(&font, &Variations::new()).unwrap())
                };
                let stack = |paths: &&[&str]| paths.iter().filter_map(load).collect();
                STACKS.iter().map(stack).collect()
            }

            fn shift(r: &mut Random) -> BaselineShift {
                match r.below(8) {
                    0 => BaselineShift::Sub,
                    1 => BaselineShift::Super,
                    2 => BaselineShift::Middle,
                    3 => BaselineShift::Length(3.3),
                    _ => BaselineShift::Baseline,
                }
            }

            fn line_height(r: &mut Random) -> LineHeight {
                match r.below(3) {
                    0 => LineHeight::Normal,
                    1 => LineHeight::Relative(1.37),
                    _ => LineHeight::Fixed(17.7),
                }
            }

            fn style<'a>(
                r: &mut Random,
                stacks: &'a [Vec<Shaper>],
                features: &'a [Feature],
            ) -> Style<'a> {
                let stack = &stacks[r.below(stacks.len())];
                let mut style = Style::new(stack, r.pick(&[9.3, 16.0, 16.0, 33.7]));
                style = style.baseline_shift(shift(r));
                if r.one_in(4) {
                    style = style.letter_spacing(1.3);
                }
                if r.one_in(4) {
                    style = style.features(features);
                }
                if r.one_in(3) {
                    style = style.line_height(line_height(r));
                }
                if r.one_in(4) {
                    style = style.language(r.pick(&["tr", "ja", "ur"]));
                }
                style
            }

            fn boxes(r: &mut Random, text: &str, places: &[usize]) -> Vec<InlineBox> {
                let mut out: Vec<InlineBox> = Vec::new();
                for _ in 0..r.below(4) * 2 {
                    let (a, b) = (r.pick(places), r.pick(places));
                    let (a, b) = (a.min(b), a.max(b));
                    let crosses = |o: &InlineBox| {
                        let o = &o.range;
                        (o.start < a && a < o.end && o.end < b)
                            || (a < o.start && o.start < b && b < o.end)
                    };
                    if a == b || out.iter().any(crosses) {
                        continue;
                    }
                    let mut edge = || match r.below(3) {
                        0 => InlineEdge::default(),
                        _ => {
                            let margin = r.below(9) as f32 * 1.1 - 2.0;
                            InlineEdge::new(margin, 1.1, r.below(6) as f32)
                        }
                    };
                    let (start, end) = (edge(), edge());
                    let mode = r.pick(&[DecorationBreak::Clone, DecorationBreak::Slice]);
                    let new = InlineBox::new(a..b).edges(start, end);
                    out.push(new.decoration_break(mode));
                }
                debug_assert!(out.iter().all(|b| b.range.end <= text.len()));
                out
            }

            fn options(r: &mut Random) -> LayoutOptions {
                let mut o = LayoutOptions::new(16.0);
                o.width = r.pick(&[
                    None,
                    Some(0.0),
                    Some(37.7),
                    Some(101.3),
                    Some(160.1),
                    Some(333.3),
                    Some(333.3),
                ]);
                o.align = r.pick(&[
                    Align::Start,
                    Align::End,
                    Align::Left,
                    Align::Right,
                    Align::Center,
                    Align::Justify,
                    Align::Justify,
                ]);
                o.line_height = line_height(r);
                o.word_break = r.pick(&[
                    WordBreak::Normal,
                    WordBreak::Normal,
                    WordBreak::BreakAll,
                    WordBreak::KeepAll,
                ]);
                o.overflow_wrap = if r.one_in(4) { $normal } else { $anywhere };
                if r.one_in(4) {
                    o = o.max_lines(r.below(5), r.pick(&["…", "", ".."]));
                }
                if r.one_in(6) {
                    o = o.no_wrap("…");
                }
                o.shape.direction = r.pick(&[
                    None,
                    None,
                    Some(Direction::RightToLeft),
                    Some(Direction::LeftToRight),
                ]);
                o
            }

            /// Everything `layout_spans` and `layout` give, as text: `{:?}`
            /// writes a number so that it reads back to the same bits.
            pub fn describe(stacks: &[Vec<Shaper>], text: &str, r: &mut Random) -> String {
                let features = [Feature::new(Tag::new(b"liga"), 0)];
                let base = style(r, stacks, &features);
                let places: Vec<usize> = (0..=text.len())
                    .filter(|&i| text.is_char_boundary(i))
                    .collect();
                let mut cuts = vec![0, text.len()];
                for _ in 0..r.below(3) * 3 {
                    cuts.push(r.pick(&places));
                }
                for (i, object) in text.match_indices(OBJECT_REPLACEMENT) {
                    cuts.extend([i, i + object.len()]);
                }
                cuts.sort_unstable();
                cuts.dedup();
                let mut spans = Vec::new();
                let mut last = base;
                for pair in cuts.windows(2) {
                    let range = pair[0]..pair[1];
                    if text[range.clone()].starts_with(OBJECT_REPLACEMENT) {
                        let atom = Atom::new(r.below(60) as f32 + 0.3, 11.1, 4.2);
                        spans.push(Span::atom(range, atom.baseline_shift(shift(r))));
                    } else {
                        if r.one_in(2) {
                            last = style(r, stacks, &features);
                        }
                        spans.push(Span::text(range, last));
                    }
                }
                let boxes = boxes(r, text, &places);
                let options = options(r);
                let styled = layout_spans(text, &base, &spans, &boxes, &options);
                let plain = layout(&stacks[r.below(stacks.len())], text, &options);
                format!("{:?}\n{:?}", styled.unwrap(), plain.unwrap())
            }
        }
    };
}

version!(
    new,
    new_core,
    new_shape,
    new_layout,
    OverflowWrap::Normal,
    OverflowWrap::Anywhere
);
version!(old, old_core, old_shape, old_layout, false, true);

/// The text around the first difference.
fn around(all: &str, at: usize) -> String {
    let part = &all.as_bytes()[at.saturating_sub(300)..(at + 200).min(all.len())];
    String::from_utf8_lossy(part).into_owned()
}

fn main() {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<u64>().unwrap());
    let time = Duration::from_secs(args.next().unwrap_or(30));
    let seed = args.next().unwrap_or(1);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let (new, old) = (new::stacks(), old::stacks());
    let (texts, lines) = (AtomicU64::new(0), AtomicU64::new(0));
    let start = Instant::now();
    std::thread::scope(|s| {
        for thread in 0..threads as u64 {
            let (new, old, texts, lines) = (&new, &old, &texts, &lines);
            s.spawn(move || {
                for i in 0.. {
                    if start.elapsed() >= time {
                        break;
                    }
                    let seed = (seed << 40 | thread << 32 | i).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                    let mut r = Random(seed | 1);
                    let text = random_text(&mut r);
                    let got = new::describe(new, &text, &mut r.clone());
                    let want = old::describe(old, &text, &mut r);
                    if got != want {
                        let same = got.bytes().zip(want.bytes()).take_while(|(a, b)| a == b);
                        let at = same.count();
                        eprintln!("different: {text:?}");
                        eprintln!("new: {}\nold: {}", around(&got, at), around(&want, at));
                        std::process::exit(1);
                    }
                    texts.fetch_add(1, Ordering::Relaxed);
                    lines.fetch_add(got.matches("Line {").count() as u64, Ordering::Relaxed);
                }
            });
        }
    });
    println!(
        "{} texts, {} lines: identical",
        texts.into_inner(),
        lines.into_inner()
    );
}
