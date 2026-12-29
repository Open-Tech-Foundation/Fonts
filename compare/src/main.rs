//! Lay out random paragraphs with the working tree and with a published
//! release, and compare everything in the results, to the bit.
//!
//! The release had bugs that are fixed here, so some differences are meant.
//! [`Accepted`] lists every one, each with what must hold for it; anything
//! else is an error. All are counted and printed. After a line that ends
//! elsewhere, the lines up to the next place where both have a line start
//! cannot be compared; they are counted too.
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
const SEPARATORS: [&str; 13] = [
    " ", " ", " ", " ", " ", "  ", "\u{a0}", "", "", "\t", "\n", "\u{2028}", "\u{2029}",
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

/// A block, to compare with the other version's.
pub struct Seen {
    lines: Vec<SeenLine>,
    /// Everything but the lines.
    rest: String,
    /// Right-to-left lines moved to where they overflow now.
    moved: u64,
    /// Boxes left out, as they have moved since.
    left_out: u64,
    /// Boxes that start later, after spaces.
    shortened: u64,
    /// It was given no width.
    natural: bool,
    /// It has a limit on lines and more text than that.
    truncated: bool,
}

pub struct SeenLine {
    start: usize,
    end: usize,
    content_end: usize,
    /// It is wider than the width it was given.
    overflows: bool,
    ellipsis: bool,
    /// It shows no text, and is not just a line break.
    blank: bool,
    tabs: bool,
    /// It leaves out a no-break space at its end.
    no_break_space: bool,
    /// It is justified though it ends in a hard break, one that ends no bidi
    /// paragraph.
    justified_break: bool,
    /// It has text of a box that goes on over the hard break at its end.
    boxed_break: bool,
    /// How many pieces of boxes it has.
    boxes: usize,
    /// How many edges of boxes it has.
    edges: usize,
    width: f32,
    /// Its glyphs, atoms and height, but not where they are.
    glyphs: String,
    /// Everything but the boxes, where it starts, its width and `heights`.
    bare: String,
    /// Everything but `heights`.
    placed: String,
    /// Where the line and all on it are below its top. Lines above decide the
    /// rounding of these.
    heights: Vec<f32>,
    all: String,
}

impl SeenLine {
    /// All on it is as far below its top as in the other.
    fn level_with(&self, other: &Self) -> bool {
        let pairs = self.heights.iter().zip(&other.heights);
        self.heights.len() == other.heights.len()
            && pairs.into_iter().all(|(a, b)| (a - b).abs() < 0.02)
    }
}

impl Seen {
    fn line_at(&self, start: usize) -> Option<&SeenLine> {
        self.lines.iter().find(|l| l.start == start)
    }
}

/// A change to the options, to see why the release gave what it did.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Probe {
    /// Added to the width.
    nudge: f32,
    /// Without a limit on lines and an ellipsis.
    uncut: bool,
    /// In a width that fits everything, where there is none.
    wide: bool,
    /// Aligned to the start.
    start: bool,
}

/// The hard breaks in the texts.
const BREAKS: [char; 3] = ['\n', '\u{2028}', '\u{2029}'];

/// How far the rounding of 0.9.1's sums can be off.
const ROUNDING: f32 = 0.003;

/// A difference that is meant. Two more are made equal before comparing, and
/// counted: right-to-left lines that overflow are moved to the right edge
/// (item 2, CSS Text 3 §6.1), and no box is put where item 3 moves it (see
/// [`moves_box`]). A box that starts with spaces before text starts after
/// them, as its start edge is on the line of the first now (D38).
#[derive(Copy, Clone, Debug, PartialEq)]
enum Accepted {
    /// Item 1: 0.9.1's line overflows, and this one ends earlier.
    Shorter,
    /// Item 1: the last line there is room for ends earlier, both have the
    /// ellipsis, and without the limit 0.9.1's overflows. Or it ends at the
    /// same place, and 0.9.1's overflows with its ellipsis.
    CutShorter,
    /// Item 1: 0.9.1 cut a line that fits. It has tabs, or 0.9.1 gives the same
    /// line, which fits, when nothing is cut: it measured letters that no font
    /// has with another font than it drew them with.
    NotCut,
    /// Item 3: a line of only spaces has boxes that 0.9.1 left out. Nothing
    /// else on it differs.
    BlankLineBoxes,
    /// A box has one more piece, for the hard break it holds, and maybe its
    /// edge there. The line is otherwise the same.
    BreakPiece,
    /// The line ends with a no-break space, which 0.9.1 left out: it shows
    /// more text and ends at the same place, or it ends earlier, or it is cut.
    NoBreakSpace,
    /// The line ends in U+2028 and 0.9.1 justified it. This is the line that it
    /// gives when it aligns to the start.
    LastLine,
    /// 0.9.1 gives this line too in a width that is [`ROUNDING`] more or less:
    /// it summed long texts with less precision.
    Rounding,
}

/// Each with what is printed for it.
const ACCEPTED: [(Accepted, &str); 8] = [
    (
        Accepted::Shorter,
        "item 1: a line that overflowed is shorter",
    ),
    (
        Accepted::CutShorter,
        "item 1: a line cut by an ellipsis is shorter",
    ),
    (Accepted::NotCut, "item 1: a line that fits is not cut"),
    (
        Accepted::BlankLineBoxes,
        "item 3: a line of spaces has its boxes",
    ),
    (
        Accepted::BreakPiece,
        "a box has a piece at the line break in it",
    ),
    (
        Accepted::NoBreakSpace,
        "a no-break space at the end of a line is kept",
    ),
    (Accepted::LastLine, "a line before U+2028 is not justified"),
    (
        Accepted::Rounding,
        "rounding: 0.9.1 agrees a hair wider or narrower",
    ),
];

/// What comparing two blocks gave.
#[derive(Debug, Default, PartialEq)]
struct Outcome {
    accepted: Vec<Accepted>,
    /// Lines after one that ends elsewhere, until both start one at the same
    /// place, and those by a limit that only one of the two has reached.
    not_compared: usize,
}

/// Compares two blocks; an error if they differ in what [`Accepted`] does not
/// list. `probe` gives the old block with other options.
fn compare(new: &Seen, old: &Seen, probe: impl Fn(Probe) -> Seen) -> Result<Outcome, String> {
    let mut out = Outcome::default();
    let (mut i, mut j) = (0, 0);
    // A line ended elsewhere, or was set in another way.
    let mut drifted = false;
    let cut = new.truncated || old.truncated;
    while let (Some(a), Some(b)) = (new.lines.get(i), old.lines.get(j)) {
        // On to the next place where both have a line start.
        if a.start < b.start {
            (i, out.not_compared) = (i + 1, out.not_compared + 1);
            continue;
        }
        if b.start < a.start {
            j += 1;
            continue;
        }
        // The last line there is room for is cut, and only in one of them.
        let last = i + 1 == new.lines.len() || j + 1 == old.lines.len();
        if i != j && cut && last {
            break;
        }
        (i, j) = (i + 1, j + 1);
        if a.all == b.all || (drifted && a.placed == b.placed && a.level_with(b)) {
            continue;
        }
        let blank = a.blank && b.blank && a.end == b.end && a.level_with(b);
        if blank && b.boxes == 0 && a.boxes > 0 && a.bare == b.bare {
            out.accepted.push(Accepted::BlankLineBoxes);
            continue;
        }
        if b.justified_break && a.end == b.end {
            let start = probe(Probe {
                start: true,
                ..Probe::default()
            });
            let same = |l: &SeenLine| {
                // It can have a piece at the break as well.
                let boxes = b.boxed_break && a.boxes > l.boxes && a.edges == l.edges;
                let close = a.glyphs == l.glyphs && (a.width - l.width).abs() < 0.01;
                a.level_with(l) && (a.placed == l.placed || (boxes && close))
            };
            if start.line_at(b.start).is_some_and(same) {
                out.accepted.push(Accepted::LastLine);
                continue;
            }
        }
        let as_wide = b.tabs || (a.width - b.width).abs() < 0.01;
        let same = a.glyphs == b.glyphs && a.edges == b.edges && as_wide && a.level_with(b);
        if b.boxed_break && same && a.boxes > b.boxes {
            out.accepted.push(Accepted::BreakPiece);
            continue;
        }
        let Some(why) = accept(a, b, &probe) else {
            return Err(different(&a.all, &b.all));
        };
        out.accepted.push(why);
        drifted = true;
    }
    out.not_compared += new.lines.len() - i;
    let end = |seen: &Seen| seen.lines.last().map(|l| l.end);
    let same_count = new.lines.len() == old.lines.len();
    if (!drifted && !same_count) || (!cut && end(new) != end(old)) {
        return Err(format!(
            "{} lines up to {:?}, not {} up to {:?}",
            new.lines.len(),
            end(new),
            old.lines.len(),
            end(old)
        ));
    }
    // Boxes can make the block wider.
    if new.rest != old.rest && out.accepted.is_empty() {
        return Err(different(&new.rest, &old.rest));
    }
    Ok(out)
}

/// Why a line may differ, if it may.
fn accept(a: &SeenLine, b: &SeenLine, probe: impl Fn(Probe) -> Seen) -> Option<Accepted> {
    let same_end = a.end == b.end;
    if b.overflows && !b.ellipsis && a.end < b.end {
        return Some(Accepted::Shorter);
    }
    if b.overflows && same_end && a.ellipsis && a.content_end <= b.content_end {
        return Some(Accepted::CutShorter);
    }
    if b.no_break_space && (a.end < b.end || (same_end && a.content_end > b.content_end)) {
        return Some(Accepted::NoBreakSpace);
    }
    if b.no_break_space && same_end && a.ellipsis && !b.ellipsis && !a.overflows {
        return Some(Accepted::NoBreakSpace);
    }
    if same_end && b.tabs && b.ellipsis && !a.ellipsis && !a.overflows {
        return Some(Accepted::NotCut);
    }
    if same_end && b.ellipsis && !a.ellipsis && !a.overflows {
        let uncut = probe(Probe {
            uncut: true,
            ..Probe::default()
        });
        let same = |l: &SeenLine| l.glyphs == a.glyphs && !l.overflows;
        if uncut.line_at(b.start).is_some_and(same) {
            return Some(Accepted::NotCut);
        }
    }
    if a.end < b.end && a.ellipsis && b.ellipsis {
        let uncut = probe(Probe {
            uncut: true,
            ..Probe::default()
        });
        if uncut.line_at(b.start).is_some_and(|l| l.overflows) {
            return Some(Accepted::CutShorter);
        }
    }
    let rounded = [ROUNDING, -ROUNDING].into_iter().any(|nudge| {
        let near = probe(Probe {
            nudge,
            ..Probe::default()
        });
        near.line_at(a.start).is_some_and(|l| {
            (l.end, l.content_end, l.ellipsis) == (a.end, a.content_end, a.ellipsis)
        })
    });
    // Only where the line ends: the same text set in another way is an error.
    let elsewhere = (a.end, a.content_end) != (b.end, b.content_end);
    (rounded && elsewhere).then_some(Accepted::Rounding)
}

/// The text around the first difference.
fn different(new: &str, old: &str) -> String {
    let at = new
        .bytes()
        .zip(old.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let around = |all: &str| {
        let part = &all.as_bytes()[at.saturating_sub(300)..(at + 200).min(all.len())];
        String::from_utf8_lossy(part).into_owned()
    };
    format!("new: {}\nold: {}", around(new), around(old))
}

/// Item 3 moves a box over this text, so none is put there: it has a line with
/// only a break or spaces of the box, and that is now a piece of it (CSS Text
/// 3 §4.1.3).
fn moves_box(text: &str) -> bool {
    let text = text.strip_suffix(BREAKS).unwrap_or(text);
    let mut lines = text.split(BREAKS);
    lines.any(|line| line.trim().is_empty())
}

/// How much of the end of a box over this text is a no-break space and what
/// follows it. The end edge stayed with the text before it, and is now after
/// it, so the box ends before it.
fn no_break_spaces(text: &str) -> usize {
    let end = text.trim_end().len();
    let spaces = &text[end..];
    match spaces.find('\u{a0}') {
        Some(at) if end > 0 => spaces.len() - at,
        _ => 0,
    }
}

/// The same code for each version of the crates, whose types differ. In
/// 0.9.1 `overflow_wrap` was a `bool`; its `true` is now `Anywhere`.
macro_rules! version {
    ($name:ident, $core:ident, $shape:ident, $layout:ident, $normal:expr, $anywhere:expr, $old:expr) => {
        mod $name {
            use super::{
                BREAKS, Probe, ROOT, Random, STACKS, Seen, SeenLine, moves_box, no_break_spaces,
            };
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

            fn boxes(r: &mut Random, text: &str, places: &[usize]) -> (Vec<InlineBox>, u64, u64) {
                let mut out: Vec<InlineBox> = Vec::new();
                let (mut left_out, mut shortened) = (0, 0);
                for _ in 0..r.below(4) * 2 {
                    let (a, b) = (r.pick(places), r.pick(places));
                    let (mut a, mut b) = (a.min(b), a.max(b));
                    let ends_earlier = no_break_spaces(&text[a..b]);
                    b -= ends_earlier;
                    let covered = &text[a..b];
                    let after_spaces = b - covered.trim_start().len();
                    let starts_later = a < after_spaces && after_spaces < b;
                    if starts_later && !moves_box(covered) {
                        a = after_spaces;
                    }
                    let crosses = |o: &InlineBox| {
                        let o = &o.range;
                        (o.start < a && a < o.end && o.end < b)
                            || (a < o.start && o.start < b && b < o.end)
                    };
                    if a == b || out.iter().any(crosses) {
                        continue;
                    }
                    if moves_box(&text[a..b]) {
                        left_out += 1;
                        continue;
                    }
                    shortened += u64::from(starts_later || ends_earlier > 0);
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
                (out, left_out, shortened)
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

            fn move_line(line: &mut Line, dx: f32) {
                line.x = dx;
                for glyph in line.runs.iter_mut().flat_map(|r| &mut r.glyphs) {
                    glyph.x += dx;
                }
                for atom in &mut line.atoms {
                    atom.x += dx;
                }
                for fragment in &mut line.boxes {
                    fragment.x += dx;
                    for edge in fragment.left.iter_mut().chain(&mut fragment.right) {
                        edge.x += dx;
                    }
                }
            }

            /// A block line by line, each written with `{:?}`, which gives a
            /// number so that it reads back to the same bits.
            fn seen(
                text: &str,
                boxes: &[InlineBox],
                mut block: Layout,
                options: &LayoutOptions,
            ) -> Seen {
                // 0.9.1 put text too wide at the left edge whatever its
                // direction: move it as it is moved now, by the same sums.
                let mut moved = 0;
                if $old && let Some(width) = options.width {
                    for line in &mut block.lines {
                        let free = width - line.width;
                        if line.direction == Direction::RightToLeft && free < -0.001 {
                            move_line(line, free);
                            moved += 1;
                        }
                    }
                }
                let natural = options.width.is_none();
                // The line with its top at 0, and all that is below that.
                let split = |line: &Line| {
                    let (mut line, top) = (line.clone(), line.top);
                    let mut heights = Vec::new();
                    let mut take = |y: &mut f32| heights.push(std::mem::take(y) - top);
                    take(&mut line.top);
                    take(&mut line.baseline);
                    for run in &mut line.runs {
                        take(&mut run.baseline);
                        run.glyphs.iter_mut().for_each(|g| take(&mut g.y));
                    }
                    line.atoms.iter_mut().for_each(|a| take(&mut a.baseline));
                    (line, heights)
                };
                let line = |line: &Line| SeenLine {
                    start: line.range.start,
                    end: line.range.end,
                    content_end: line.content.end,
                    overflows: options.width.is_some_and(|w| line.width > w + 0.001),
                    ellipsis: line.ellipsis,
                    blank: line.content.is_empty() && !text[line.range.clone()].starts_with(BREAKS),
                    tabs: text[line.range.clone()].contains('\t'),
                    no_break_space: text[line.content.end..line.range.end].contains('\u{a0}'),
                    justified_break: options.align == Align::Justify
                        && text[line.range.clone()].ends_with('\u{2028}'),
                    boxed_break: text[line.range.clone()].ends_with(BREAKS)
                        && boxes.iter().any(|b| {
                            b.range.start < line.content.end && line.range.end <= b.range.end
                        }),
                    boxes: line.boxes.len(),
                    edges: (line.boxes.iter())
                        .map(|b| usize::from(b.left.is_some()) + usize::from(b.right.is_some()))
                        .sum(),
                    width: line.width,
                    glyphs: {
                        let mut out =
                            format!("{:?} {:?} {}", line.range, line.content, line.height);
                        for run in &line.runs {
                            out += &format!(" {} {}:", run.font, run.level);
                            for g in &run.glyphs {
                                // A tab is as wide as where it is makes it.
                                let tab = text[g.cluster as usize..].starts_with('\t');
                                let advance = if tab { 0.0 } else { g.advance };
                                out += &format!(" {:?} {} {advance}", g.id, g.cluster);
                            }
                        }
                        out + &format!(" {} atoms", line.atoms.len())
                    },
                    bare: {
                        let (mut bare, _) = split(line);
                        (bare.x, bare.width) = (0.0, 0.0);
                        bare.boxes.clear();
                        format!("{bare:?}")
                    },
                    placed: format!("{:?}", split(line).0),
                    heights: split(line).1,
                    all: format!("{line:?}"),
                };
                let lines = block.lines.iter().map(line).collect();
                let truncated = block.truncated;
                let rest = Layout {
                    lines: Vec::new(),
                    ..block
                };
                Seen {
                    lines,
                    natural,
                    truncated,
                    rest: format!("{rest:?}"),
                    moved,
                    left_out: 0,
                    shortened: 0,
                }
            }

            /// What `layout_spans` and `layout` give.
            pub fn describe(
                stacks: &[Vec<Shaper>],
                text: &str,
                mut r: Random,
                probe: Probe,
            ) -> [Seen; 2] {
                let r = &mut r;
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
                let (boxes, left_out, shortened) = boxes(r, text, &places);
                let mut options = options(r);
                options.width = options.width.map(|w| (w + probe.nudge).max(0.0));
                if probe.wide {
                    options.width = options.width.or(Some(100_000.0));
                }
                if probe.start {
                    options.align = Align::Start;
                }
                if probe.uncut {
                    options.max_lines = None;
                    options.ellipsis = None;
                }
                let styled = layout_spans(text, &base, &spans, &boxes, &options);
                let plain = layout(&stacks[r.below(stacks.len())], text, &options);
                let mut seen = [(styled, &boxes[..]), (plain, &[])]
                    .map(|(block, boxes)| seen(text, boxes, block.unwrap(), &options));
                seen[0].left_out = left_out;
                seen[0].shortened = shortened;
                seen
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
    OverflowWrap::Anywhere,
    false
);
version!(old, old_core, old_shape, old_layout, false, true, true);

fn main() {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<u64>().unwrap());
    let time = Duration::from_secs(args.next().unwrap_or(30));
    let seed = args.next().unwrap_or(1);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let (new, old) = (new::stacks(), old::stacks());
    let [
        texts,
        lines,
        moved,
        left_out,
        shortened,
        widened,
        not_compared,
    ] = [0; 7].map(AtomicU64::new);
    let accepted = ACCEPTED.map(|_| AtomicU64::new(0));
    let add = |to: &AtomicU64, n: u64| {
        to.fetch_add(n, Ordering::Relaxed);
    };
    let run = |seed: u64| {
        let mut r = Random(seed | 1);
        let mut text = random_text(&mut r);
        // A line that keeps one can end elsewhere, and those after it are not
        // compared, so most texts have none.
        if !r.one_in(4) {
            text = text.replace('\u{a0}', "x");
        }
        let old_block = |probe| old::describe(&old, &text, r.clone(), probe);
        let got = new::describe(&new, &text, r.clone(), Probe::default());
        let want = old_block(Probe::default());
        for (k, (got, want)) in got.iter().zip(&want).enumerate() {
            // Without a width the block is as wide as its widest line, which
            // a no-break space makes wider, and a piece at a break sums in
            // another order. Lines are aligned in that width.
            let widens = |l: &SeenLine| l.no_break_space || l.boxed_break;
            let wide = want.natural && want.lines.iter().any(widens);
            let probe = |probe| {
                let [styled, plain] = old_block(Probe { wide, ..probe });
                if k == 0 { styled } else { plain }
            };
            let in_wide = wide.then(|| {
                add(&widened, 1);
                let probe_new = Probe {
                    wide,
                    ..Probe::default()
                };
                let [styled, plain] = new::describe(&new, &text, r.clone(), probe_new);
                let got = if k == 0 { styled } else { plain };
                (got, probe(Probe::default()))
            });
            let (got, want) = in_wide.as_ref().map_or((got, want), |(a, b)| (a, b));
            match compare(got, want, probe) {
                Ok(outcome) => {
                    for why in outcome.accepted {
                        let at = ACCEPTED.iter().position(|a| a.0 == why).unwrap();
                        add(&accepted[at], 1);
                    }
                    add(&not_compared, outcome.not_compared as u64);
                }
                Err(what) => {
                    eprintln!("different: {text:?}\n{what}");
                    std::process::exit(1);
                }
            }
            add(&lines, got.lines.len() as u64);
            add(&moved, want.moved);
            add(&left_out, want.left_out);
            add(&shortened, want.shortened);
        }
        add(&texts, 1);
    };
    let start = Instant::now();
    std::thread::scope(|s| {
        for thread in 0..threads as u64 {
            let run = &run;
            s.spawn(move || {
                for i in 0.. {
                    if start.elapsed() >= time {
                        break;
                    }
                    run((seed << 40 | thread << 32 | i).wrapping_mul(0x9E37_79B9_7F4A_7C15));
                }
            });
        }
    });
    let count = |n: &AtomicU64| n.load(Ordering::Relaxed);
    println!(
        "{} texts, {} lines, the same as 0.9.1 but for these accepted differences:",
        count(&texts),
        count(&lines)
    );
    for ((_, what), n) in ACCEPTED.iter().zip(&accepted) {
        println!("{:>9}  {what}", count(n));
    }
    println!("made equal before comparing:");
    println!(
        "{:>9}  item 2: right-to-left lines moved to the right edge",
        count(&moved)
    );
    println!(
        "{:>9}  item 3: boxes left out, over an empty line",
        count(&left_out)
    );
    println!(
        "{:>9}  D38, no-break spaces: boxes that start after their first spaces, or end before those",
        count(&shortened)
    );
    println!(
        "{:>9}  blocks without a width laid out in a wide one, for no-break spaces and breaks in boxes",
        count(&widened)
    );
    println!(
        "not compared: {} lines ({:.2}%), from one that ends elsewhere to the next start in both",
        count(&not_compared),
        100.0 * count(&not_compared) as f64 / count(&lines).max(1) as f64
    );
    let rounding = count(&accepted[ACCEPTED.len() - 1]);
    if rounding * 1000 > count(&texts) {
        eprintln!("too many differ for it to be rounding");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line that ends at `end` and is what its fields say.
    fn line(end: usize) -> SeenLine {
        SeenLine {
            start: 0,
            end,
            content_end: end,
            overflows: false,
            ellipsis: false,
            blank: false,
            tabs: false,
            no_break_space: false,
            justified_break: false,
            boxed_break: false,
            boxes: 0,
            edges: 0,
            width: 0.0,
            glyphs: String::new(),
            bare: format!("bare {end}"),
            placed: format!("line {end}"),
            heights: vec![0.0, 1.0],
            all: format!("line {end}"),
        }
    }

    fn block(mut lines: Vec<SeenLine>) -> Seen {
        for i in 1..lines.len() {
            lines[i].start = lines[i - 1].end;
        }
        Seen {
            lines,
            natural: false,
            truncated: false,
            rest: String::new(),
            moved: 0,
            left_out: 0,
            shortened: 0,
        }
    }

    /// Compares two lines; `near` is what 0.9.1 gives for any probe.
    fn one(new: SeenLine, old: SeenLine, near: fn() -> SeenLine) -> Option<Accepted> {
        // Both go on to the end of the text.
        let whole = |first| block(vec![first, line(99)]);
        let outcome = compare(&whole(new), &whole(old), |_| block(vec![near()]));
        outcome.ok().map(|o| o.accepted[0])
    }

    #[test]
    fn the_same_is_the_same() {
        let same = compare(
            &block(vec![line(3)]),
            &block(vec![line(3)]),
            |_| unreachable!(),
        );
        assert_eq!(same, Ok(Outcome::default()));
    }

    #[test]
    fn item_1_only_where_the_old_line_overflowed() {
        let wide = || SeenLine {
            overflows: true,
            ..line(5)
        };
        assert_eq!(one(line(3), wide(), || line(5)), Some(Accepted::Shorter));
        assert_eq!(one(line(3), line(5), || line(5)), None);
        // A longer line is no fix for one that overflows.
        assert_eq!(one(line(7), wide(), || line(5)), None);

        let cut = |end| SeenLine {
            ellipsis: true,
            ..line(end)
        };
        let accepted = one(cut(3), cut(5), || SeenLine {
            overflows: true,
            ..line(5)
        });
        assert_eq!(accepted, Some(Accepted::CutShorter));
        assert_eq!(one(cut(3), cut(5), || line(5)), None);

        let tabs = |ellipsis| SeenLine {
            ellipsis,
            tabs: true,
            all: format!("tabs {ellipsis}"),
            ..line(5)
        };
        let accepted = one(tabs(false), tabs(true), || line(5));
        assert_eq!(accepted, Some(Accepted::NotCut));
        // Without tabs, only if the old version agrees when nothing is cut.
        let no_tabs = || SeenLine {
            tabs: false,
            ..tabs(true)
        };
        let agrees = one(line(5), no_tabs(), || line(5));
        assert_eq!(agrees, Some(Accepted::NotCut));
        let other = || SeenLine {
            glyphs: "other".into(),
            ..line(5)
        };
        assert_eq!(one(line(5), no_tabs(), other), None);
        let too_wide = || SeenLine {
            overflows: true,
            ..line(5)
        };
        assert_eq!(one(line(5), no_tabs(), too_wide), None);
    }

    #[test]
    fn item_3_only_adds_boxes_to_a_blank_line() {
        let blank = |boxes, bare: &str| SeenLine {
            blank: true,
            boxes,
            bare: bare.to_owned(),
            all: format!("{boxes} {bare}"),
            ..line(5)
        };
        let of = |new, old| one(new, old, || line(9));
        let accepted = of(blank(2, "x"), blank(0, "x"));
        assert_eq!(accepted, Some(Accepted::BlankLineBoxes));
        assert_eq!(of(blank(2, "x"), blank(1, "x")), None);
        assert_eq!(of(blank(0, "x"), blank(1, "x")), None);
        assert_eq!(of(blank(2, "x"), blank(0, "y")), None);
        // What comes after it is still compared.
        let after = |all: &str| SeenLine {
            all: all.to_owned(),
            ..line(9)
        };
        let new = block(vec![blank(2, "x"), after("a")]);
        let old = block(vec![blank(0, "x"), after("b")]);
        assert!(compare(&new, &old, |_| block(vec![])).is_err());
    }

    #[test]
    fn after_a_difference_it_goes_on_where_both_have_a_line() {
        let wide = || SeenLine {
            overflows: true,
            ..line(7)
        };
        let none = |_| block(vec![line(99)]);
        let old = || block(vec![wide(), line(12), line(20), line(30)]);
        let new = || block(vec![line(5), line(9), line(12), line(20), line(30)]);
        let got = compare(&new(), &old(), none).unwrap();
        // 5..9 and 9..12.
        assert_eq!(
            (got.accepted, got.not_compared),
            (vec![Accepted::Shorter], 2)
        );

        // Lower down by the line more, and by the rounding of that.
        let mut lower = new();
        lower.lines[3].all = "lower".to_owned();
        lower.lines[3].heights[1] += 0.001;
        assert!(compare(&lower, &old(), none).is_ok());
        lower.lines[3].heights[1] += 0.1;
        assert!(compare(&lower, &old(), none).is_err());
        // Another line after it is an error, and so is another end.
        let mut other = new();
        other.lines[3].all = "other".to_owned();
        other.lines[3].placed = "other".to_owned();
        assert!(compare(&other, &old(), none).is_err());
        let mut short = new();
        short.lines.pop();
        assert!(compare(&short, &old(), none).is_err());
        // Without a difference before it, heights are compared to the bit.
        let mut lower = old();
        lower.lines[1].all = "lower".to_owned();
        assert!(compare(&lower, &old(), none).is_err());

        // With a limit, the last line of one is cut.
        let mut limited = new();
        limited.lines.truncate(4);
        limited.lines[3].placed = "cut".to_owned();
        limited.lines[3].all = "cut".to_owned();
        limited.truncated = true;
        let got = compare(&limited, &old(), none).unwrap();
        assert_eq!(got.not_compared, 3);
    }

    #[test]
    fn a_break_only_adds_a_piece() {
        let of = |all: &str, boxed_break, boxes, edges| SeenLine {
            all: all.to_owned(),
            boxed_break,
            boxes,
            edges,
            ..line(5)
        };
        let check = |new, old| {
            let none = |_| block(vec![line(9)]);
            compare(&block(vec![new, line(8)]), &block(vec![old, line(8)]), none)
        };
        let got = check(of("new", true, 2, 1), of("old", true, 1, 1)).unwrap();
        // The lines after it are compared too.
        let want = (vec![Accepted::BreakPiece], 0);
        assert_eq!((got.accepted, got.not_compared), want);
        assert!(check(of("new", false, 2, 1), of("old", false, 1, 1)).is_err());
        assert!(check(of("new", true, 1, 1), of("old", true, 1, 1)).is_err());
        assert!(check(of("new", true, 2, 0), of("old", true, 1, 1)).is_err());
        let wider = SeenLine {
            width: 1.0,
            ..of("new", true, 2, 1)
        };
        assert!(check(wider, of("old", true, 1, 1)).is_err());
        let other = SeenLine {
            glyphs: "other".to_owned(),
            ..of("new", true, 2, 1)
        };
        assert!(check(other, of("old", true, 1, 1)).is_err());
    }

    #[test]
    fn a_last_line_only_as_the_old_version_aligns_it_to_the_start() {
        let justified = || SeenLine {
            justified_break: true,
            placed: "justified".into(),
            all: "justified".into(),
            ..line(5)
        };
        let of = |new, old| one(new, old, || line(5));
        assert_eq!(of(line(5), justified()), Some(Accepted::LastLine));
        // Set in a third way, or before another break.
        let other = SeenLine {
            placed: "other".into(),
            all: "other".into(),
            glyphs: "other".into(),
            ..line(5)
        };
        assert_eq!(of(other, justified()), None);
        let elsewhere = SeenLine {
            justified_break: false,
            glyphs: "old".into(),
            ..justified()
        };
        assert_eq!(of(line(5), elsewhere), None);
    }

    #[test]
    fn a_no_break_space_only_where_the_old_line_dropped_one() {
        let old = |dropped| SeenLine {
            content_end: 3,
            no_break_space: dropped,
            all: "old".to_owned(),
            ..line(5)
        };
        let of = |new, dropped| one(new, old(dropped), || line(9));
        assert_eq!(of(line(5), true), Some(Accepted::NoBreakSpace));
        assert_eq!(of(line(2), true), Some(Accepted::NoBreakSpace));
        assert_eq!(of(line(5), false), None);
        assert_eq!(of(line(2), false), None);
        // More text, or the same in another way, is something else.
        assert_eq!(of(line(7), true), None);
        let same = SeenLine {
            content_end: 3,
            ..line(5)
        };
        assert_eq!(of(same, true), None);
    }

    #[test]
    fn rounding_only_if_the_old_version_agrees_nearby() {
        assert_eq!(one(line(6), line(5), || line(6)), Some(Accepted::Rounding));
        assert_eq!(one(line(6), line(5), || line(5)), None);
        // The same text, but set in another way.
        let moved = SeenLine {
            all: "moved".to_owned(),
            ..line(5)
        };
        assert_eq!(one(moved, line(5), || line(5)), None);
    }

    #[test]
    fn other_differences_fail() {
        let (one, two) = (|| block(vec![line(3)]), || block(vec![line(3), line(5)]));
        assert!(compare(&two(), &one(), |_| one()).is_err());
        assert!(compare(&one(), &two(), |_| two()).is_err());
        let mut taller = one();
        taller.rest = "height".to_owned();
        assert!(compare(&taller, &one(), |_| one()).is_err());
    }
}
