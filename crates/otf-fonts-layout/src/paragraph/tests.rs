//! The content widths, which measure lines without placing them, against the
//! lines placed.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::OnceLock;

use otf_fonts_core::{Font, Variations};
use otf_fonts_shape::Shaper;

use super::*;
use crate::{Atom, DecorationBreak, InlineEdge, WordBreak};

/// A xorshift generator.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    fn pick<T: Clone>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())].clone()
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

fn stacks() -> &'static [Vec<Shaper>; 2] {
    static STACKS: OnceLock<[Vec<Shaper>; 2]> = OnceLock::new();
    STACKS.get_or_init(|| {
        let load = |path: &str| {
            let path = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
            let font = Font::from_bytes(std::fs::read(path).unwrap().into(), 0).unwrap();
            Shaper::new(&font, &Variations::new()).unwrap()
        };
        let all = [
            "crates/otf-fonts-bundled/fonts/NotoSans-Regular.ttf",
            "corpus/fonts/NotoSansArabic-Regular.ttf",
            "corpus/fonts/NotoSansHebrew-Regular.ttf",
            "corpus/fonts/NotoSansTamil-Regular.ttf",
        ]
        .map(load)
        .to_vec();
        let other = [
            "corpus/fonts/Cantarell-VF.otf",
            "corpus/fonts/NotoSansHebrew-Regular.ttf",
        ];
        [all, other.map(load).to_vec()]
    })
}

const PARTS: [&str; 40] = [
    " ",
    " ",
    " ",
    " ",
    "  ",
    "\n",
    "\t",
    "\u{a0}",
    "\u{ad}",
    "\u{200b}",
    "\u{200d}",
    "\u{2028}",
    "\u{2029}",
    "\r\n",
    "word",
    "office",
    "AV To",
    "waffle-iron",
    "a",
    "e\u{301}",
    "\u{301}",
    "12",
    "3.5",
    "(",
    ")",
    ",",
    "שלום",
    "אב",
    "ב\u{5bc}",
    "السلام",
    "لا",
    "١٢",
    "தமிழ்",
    "漢字",
    "🇮🇳🇮🇳",
    "👩\u{200d}👧",
    "\u{2067}",
    "\u{2066}",
    "\u{2069}",
    "\u{202e}",
];

/// A paragraph's text, and where its characters and its objects start.
fn random_text(r: &mut Random) -> String {
    // Some texts are in few kinds of parts, so that these meet often.
    let few: Vec<&str> = (0..1 + r.below(6)).map(|_| r.pick(&PARTS)).collect();
    let of = if r.one_in(2) { &few[..] } else { &PARTS[..] };
    let mut text = String::new();
    for _ in 0..r.below(24) {
        text.push_str(if r.one_in(14) { "\u{fffc}" } else { r.pick(of) });
    }
    text
}

fn random_style(r: &mut Random) -> Style<'static> {
    let stacks = stacks();
    let stack = &stacks[usize::from(r.one_in(4))];
    let mut style = Style::new(stack, r.pick(&[16.0, 16.0, 11.3]));
    if r.one_in(4) {
        style.letter_spacing = r.pick(&[0.7, -1.3, -20.0]);
    }
    if r.one_in(4) {
        style.word_spacing = r.pick(&[2.1, -3.7, -30.0]);
    }
    if r.one_in(4) {
        style.white_space = Some(r.pick(&WHITE_SPACES));
    }
    if r.one_in(4) {
        style.overflow_wrap = Some(r.pick(&WRAPS));
    }
    style
}

const WHITE_SPACES: [WhiteSpace; 6] = [
    WhiteSpace::Normal,
    WhiteSpace::NoWrap,
    WhiteSpace::Pre,
    WhiteSpace::PreWrap,
    WhiteSpace::PreLine,
    WhiteSpace::BreakSpaces,
];
const WRAPS: [OverflowWrap; 3] = [
    OverflowWrap::Anywhere,
    OverflowWrap::Normal,
    OverflowWrap::BreakWord,
];

fn random_options(r: &mut Random) -> LayoutOptions {
    let mut options = LayoutOptions::new(16.0);
    options.white_space = r.pick(&WHITE_SPACES);
    options.overflow_wrap = r.pick(&WRAPS);
    options.word_break = r.pick(&[WordBreak::Normal, WordBreak::BreakAll, WordBreak::KeepAll]);
    options.align = r.pick(&[Align::Start, Align::Justify, Align::End]);
    options.align_last = r.pick(&[None, Some(Align::Justify)]);
    options.indent = r.pick(&[0.0, 0.0, 7.3, -9.1]);
    options.shape.direction = r.pick(&[
        None,
        Some(Direction::LeftToRight),
        Some(Direction::RightToLeft),
    ]);
    options
}

/// Spans that tile `text`, cut at some of `places`.
fn random_spans(r: &mut Random, text: &str, places: &[usize]) -> Vec<Span<'static>> {
    let mut cuts: Vec<usize> = Vec::new();
    for (i, _) in text.match_indices('\u{fffc}') {
        cuts.extend([i, i + 3]);
    }
    let rare = r.pick(&[4, 1000]);
    cuts.extend(places.iter().filter(|_| r.one_in(rare)));
    cuts.extend([0, text.len()]);
    cuts.sort_unstable();
    cuts.dedup();
    let one = random_style(r);
    let ranges = cuts.windows(2).map(|two| two[0]..two[1]);
    let spans = ranges.map(|range| {
        if &text[range.clone()] == "\u{fffc}" {
            let width = r.pick(&[10.7, 50.0, -20.3]);
            return Span::atom(range, Atom::new(width, 8.0, 2.0));
        }
        let style = if r.one_in(3) { random_style(r) } else { one };
        Span::text(range, style)
    });
    spans.collect()
}

/// Boxes that nest, at `places`.
fn random_boxes(r: &mut Random, places: &[usize]) -> Vec<InlineBox> {
    let mut boxes: Vec<InlineBox> = Vec::new();
    for _ in 0..r.pick(&[0, 0, 1, 2, 6]) {
        let (a, b) = (r.pick(places), r.pick(places));
        let range = a.min(b)..a.max(b);
        let crosses = |o: &InlineBox| {
            let (a, b) = (&o.range, &range);
            let apart = a.end <= b.start || b.end <= a.start;
            let holds = |a: &Range<usize>, b: &Range<usize>| a.start <= b.start && b.end <= a.end;
            !(apart || holds(a, b) || holds(b, a))
        };
        if boxes.iter().any(crosses) {
            continue;
        }
        let edge =
            |r: &mut Random| InlineEdge::new(r.pick(&[0.0, 1.1, -6.3]), 0.0, r.pick(&[0.0, 2.7]));
        let mut b = InlineBox::new(range).edges(edge(r), edge(r));
        b.decoration_break = r.pick(&[DecorationBreak::Slice, DecorationBreak::Clone]);
        b.direction = r.pick(&[
            None,
            Some(Direction::LeftToRight),
            Some(Direction::RightToLeft),
        ]);
        boxes.push(b);
    }
    // Outer before inner, as they are nested.
    boxes.sort_by_key(|b| (b.range.start, core::cmp::Reverse(b.range.end)));
    boxes
}

impl Paragraph<'_> {
    /// What [`widest_line`](Self::widest_line) gave when it placed each line.
    fn widest_placed(&self, width: Option<f32>, purpose: Purpose) -> f32 {
        let options = LineOptions {
            width,
            ..LineOptions::default()
        };
        let work = &self.options.work();
        let (mut at, mut widest) = (0, 0.0f32);
        while let Some(laid) = self.compose(at, &options, purpose, work).unwrap() {
            widest = widest.max(laid.line.width + self.indent(at));
            let first = self.first_placed(at, laid.next, &options, work);
            if let Some(first) = first.filter(|_| purpose == Purpose::MinContent) {
                widest = widest.max(first + self.indent(at));
            }
            at = laid.next;
        }
        widest
    }

    /// [`first_piece`](Self::first_piece) from the line placed.
    fn first_placed(
        &self,
        at: usize,
        end: usize,
        options: &LineOptions,
        work: &Work,
    ) -> Option<f32> {
        let start = self.content_start(at);
        let first = self.breaks.iter().map(|b| b.pos).find(|&p| p > start);
        let first = first.filter(|&p| p < end)?;
        let part = self.parts.iter().find(|p| p.range.end > at)?;
        let shown = self.shown(at, first);
        let set = self.set(part, at..first, shown, Vec::new(), false, options, work);
        Some(set.unwrap().laid.line.width)
    }

    /// Checks the size of every line from every place to some ends after it.
    /// Gives how many could be known without placing them, and how many not.
    fn check_sizes(&self, r: &mut Random, places: &[usize], what: &str) -> (usize, usize) {
        let (mut quick, mut placed) = (0, 0);
        let pieces = &mut ShapedPieces::new();
        for &at in places {
            let Some(part) = self.parts.iter().find(|p| p.range.end > at) else {
                continue;
            };
            let options = LineOptions {
                width: r.pick(&[None, Some(0.0), Some(30.0), Some(200.0)]),
                ..LineOptions::default()
            };
            let ends = places.iter().filter(|&&p| p > at && p <= part.range.end);
            for &end in ends.take(5) {
                let shown = self.shown(at, end);
                let work = &self.options.work();
                let set = self.set(part, at..end, shown, Vec::new(), false, &options, work);
                let set = set.unwrap();
                let size = self.size_in_place(part, &(at..end), shown, &options, pieces);
                match size.unwrap() {
                    None => placed += 1,
                    Some((size, _)) => {
                        quick += 1;
                        let got = (size.natural.to_bits(), size.width.to_bits(), size.next);
                        let line = (set.natural.to_bits(), set.laid.line.width.to_bits(), end);
                        assert_eq!(got, line, "{at}..{end} of {what}");
                    }
                }
            }
        }
        (quick, placed)
    }
}

/// Without its borrows a paragraph gives the same.
fn same_when_owned(p: Paragraph<'_>, r: &mut Random, what: &str) {
    let options = LineOptions::new(r.pick(&[0.0, 60.0, 200.0]));
    let all = |p: &Paragraph<'_>| {
        let mut lines = vec![];
        let mut at = 0;
        while let Some(laid) = p.line(at, &options).unwrap() {
            at = laid.next;
            lines.push(laid);
        }
        let widths = (p.min_content_width(), p.max_content_width());
        (lines, widths)
    };
    let borrowed = all(&p);
    assert_eq!(all(&p.into_owned()), borrowed, "owned: {what}");
}

fn check(seeds: Range<u64>) {
    let (mut quick, mut placed) = (0, 0);
    for seed in seeds {
        let r = &mut Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let text = random_text(r);
        let mut places: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
        places.push(text.len());
        let spans = random_spans(r, &text, &places);
        let boxes = random_boxes(r, &places);
        let (base, options) = (random_style(r), random_options(r));
        let what = format!("{text:?} (seed {seed})");
        let p = Paragraph::new(&text, &base, &spans, &boxes, &options).unwrap();
        let min = p.widest_placed(Some(0.0), Purpose::MinContent);
        assert_eq!(
            p.min_content_width().unwrap().to_bits(),
            min.to_bits(),
            "smallest of {what}"
        );
        let mut max = p.widest_placed(None, Purpose::MaxContent);
        if p.goes_back() {
            max = max.max(min);
        }
        assert_eq!(
            p.max_content_width().unwrap().to_bits(),
            max.to_bits(),
            "largest of {what}"
        );
        let counts = p.check_sizes(r, &places, &what);
        same_when_owned(p, r, &what);
        quick += counts.0;
        placed += counts.1;
    }
    // Both ways are taken often, or this compares little.
    assert!(quick > 1000 && placed > 1000, "{quick} and {placed}");
}

// In parts, which run side by side.

#[test]
fn content_widths_are_those_of_the_lines_placed_1() {
    check(1..300);
}

#[test]
fn content_widths_are_those_of_the_lines_placed_2() {
    check(300..600);
}

#[test]
fn content_widths_are_those_of_the_lines_placed_3() {
    check(600..900);
}

#[test]
fn content_widths_are_those_of_the_lines_placed_4() {
    check(900..1200);
}
