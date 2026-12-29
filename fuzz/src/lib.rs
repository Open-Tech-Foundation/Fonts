//! What the layout fuzz targets share: styles, spans and boxes from bytes,
//! and the count of inputs that got as far as what a target is for.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use otf_fonts_core::{Font, Tag, Variations};
use otf_fonts_layout::{
    Align, Atom, BaselineShift, DecorationBreak, InlineBox, InlineEdge, Layout, LineHeight,
    OBJECT_REPLACEMENT, OverflowWrap, Span, Style, WhiteSpace, WordBreak,
};
use otf_fonts_shape::{Direction, Shaper};

struct Tally {
    inputs: u64,
    reached: u64,
    printed: Option<Instant>,
}

static TALLY: Mutex<Tally> = Mutex::new(Tally {
    inputs: 0,
    reached: 0,
    printed: None,
});

/// Count an input, and whether it reached what the target tests. The totals
/// go to stderr about once a second, as libFuzzer ends the process without a
/// chance to do it last. `scripts/fuzz.sh` fails a target under a fifth.
pub fn record(reached: bool) {
    let mut tally = TALLY.lock().unwrap();
    tally.inputs += 1;
    tally.reached += u64::from(reached);
    if tally
        .printed
        .is_none_or(|at| at.elapsed() >= Duration::from_secs(1))
    {
        tally.printed = Some(Instant::now());
        eprintln!(
            "reach: {} of {} inputs, {}%",
            tally.reached,
            tally.inputs,
            tally.reached * 100 / tally.inputs
        );
    }
}

/// The characters that end a line.
pub const HARD_BREAKS: [char; 7] = [
    '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
];

/// Whether a line of `text` wraps: another follows it without a hard break.
pub fn wraps(text: &str, block: &Layout) -> bool {
    let mut lines = block.lines.windows(2);
    lines.any(|pair| !text[pair[0].range.clone()].ends_with(HARD_BREAKS))
}

/// The committed fonts at a weight (Cantarell is variable).
fn load(weight: f32) -> Vec<Shaper> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../corpus/fonts/");
    let variations = Variations::new().set(Tag::new(b"wght"), weight);
    [
        "Cantarell-VF.otf",
        "NotoSansTamil-Regular.ttf",
        "NotoSansArabic-Regular.ttf",
        "NotoSansHebrew-Regular.ttf",
    ]
    .iter()
    .filter_map(|name| std::fs::read(format!("{dir}{name}")).ok())
    .filter_map(|bytes| Font::from_bytes(Arc::from(bytes), 0).ok())
    .filter_map(|font| Shaper::new(&font, &variations).ok())
    .collect()
}

pub fn stacks() -> &'static [Vec<Shaper>; 2] {
    static STACKS: OnceLock<[Vec<Shaper>; 2]> = OnceLock::new();
    STACKS.get_or_init(|| [load(400.0), load(700.0)])
}

/// A language from a byte: inherited, with its own glyphs (Turkish, Urdu),
/// line breaks (Japanese, Chinese) or neither (Greek), or not a language.
pub fn language(b: u8) -> Option<&'static str> {
    match b % 9 {
        0..=2 => None,
        3 => Some("tr"),
        4 => Some("ja"),
        5 => Some("zh-Hant"),
        6 => Some("ur"),
        7 => Some("el"),
        _ => Some("not a language!"),
    }
}

/// Whether an input has [`whole_pixels`](otf_fonts_layout::LayoutOptions::whole_pixels),
/// from a byte that also picks other things.
pub fn whole_pixels(b: u8) -> bool {
    b.count_ones() % 2 == 1
}

/// A `text-align-last` from a byte.
pub fn align(b: u8) -> Option<Align> {
    Some(match b % 7 {
        0 => return None,
        1 => Align::Start,
        2 => Align::End,
        3 => Align::Left,
        4 => Align::Right,
        5 => Align::Center,
        _ => Align::Justify,
    })
}

/// A line that ends at `end` is a last line, with its own alignment.
pub fn ends_lines(text: &str, end: usize) -> bool {
    let breaks = |c| HARD_BREAKS.contains(&c) || matches!(c, '\u{1c}'..='\u{1e}');
    end == text.len() || text[..end].ends_with(breaks)
}

/// A `white-space` from a byte.
pub fn white_space(b: u8) -> WhiteSpace {
    match b % 8 {
        0..=2 => WhiteSpace::Normal,
        3 => WhiteSpace::PreLine,
        4 => WhiteSpace::NoWrap,
        5 => WhiteSpace::Pre,
        6 => WhiteSpace::PreWrap,
        _ => WhiteSpace::BreakSpaces,
    }
}

/// A style from a byte: stack, size, spacing, line height, language and how
/// its lines break.
pub fn style(b: u8) -> Style<'static> {
    let stack = &stacks()[usize::from(b & 1)];
    let size = [6.0, 12.0, 16.0, 40.0][usize::from((b >> 1) & 3)];
    let spacing = [0.0, 0.0, 1.5, -1.0][usize::from((b >> 3) & 3)];
    let mut style = Style::new(stack, size).letter_spacing(spacing);
    style.language = language(b);
    // Half of the styles have their own of each of these.
    let own = b.wrapping_mul(167).rotate_left(3);
    style.white_space = (own & 1 != 0).then(|| white_space(own >> 1));
    style.word_break = match own >> 2 & 7 {
        0 | 1 => Some(WordBreak::BreakAll),
        2 => Some(WordBreak::KeepAll),
        3 => Some(WordBreak::Normal),
        _ => None,
    };
    style.overflow_wrap = match own >> 4 & 7 {
        0 => Some(OverflowWrap::Normal),
        1 | 2 => Some(OverflowWrap::Anywhere),
        3 => Some(OverflowWrap::BreakWord),
        _ => None,
    };
    style.word_spacing = [0.0, 0.0, 4.0, -1.5][usize::from(own >> 6)];
    match (b >> 5) & 3 {
        0 => style,
        1 => style.line_height(LineHeight::Fixed(f32::from(b))),
        2 => style.line_height(LineHeight::Relative(f32::from(b) / 100.0)),
        _ => style.line_height(LineHeight::Normal),
    }
}

/// A span's baseline shift (text or atom) from a byte.
fn decorate(span: Span<'static>, p: u8) -> Span<'static> {
    let shift = match p % 6 {
        0 | 1 => BaselineShift::Baseline,
        2 => BaselineShift::Sub,
        3 => BaselineShift::Super,
        4 => BaselineShift::Middle,
        _ => BaselineShift::Length(f32::from(p) / 8.0 - 16.0),
    };
    let (range, tag) = (span.range.clone(), span.tag);
    match (span.style(), span.as_atom()) {
        (Some(style), _) => Span::text(range, style.baseline_shift(shift)).tag(tag),
        (_, Some(atom)) => Span::atom(range, atom.baseline_shift(shift)).tag(tag),
        _ => span,
    }
}

/// The largest character boundary of `text` at or before `i`.
fn snap(text: &str, mut i: usize) -> usize {
    while !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Boxes from every two bytes that follow each other, so that they nest,
/// share ends and repeat. Some are empty, and of those some say that they are
/// in a box that starts or ends there. With `valid`, on character boundaries
/// and without those that would partly overlap; otherwise as they come.
pub fn boxes(text: &str, params: &[u8], valid: bool) -> Vec<InlineBox> {
    let edge = |b: u8| match b & 3 {
        0 => InlineEdge::default(),
        1 => InlineEdge::new(0.0, 1.0, 4.0),
        2 => InlineEdge::new(-3.0, 0.0, 2.0),
        _ => InlineEdge::new(f32::from(b), 2.0, 30.0),
    };
    let mut out: Vec<InlineBox> = Vec::new();
    for pair in params.windows(2) {
        let (p, q) = (pair[0], pair[1]);
        let (mut a, mut b) = (
            usize::from(p) * text.len() / 255,
            usize::from(q) * text.len() / 255,
        );
        if valid {
            (a, b) = (snap(text, a.min(b)), snap(text, a.max(b)));
            // One in eight is empty.
            if p & 7 == 0 {
                b = a;
            }
            let crosses = |r: &std::ops::Range<usize>| {
                (r.start < a && a < r.end && r.end < b) || (a < r.start && r.start < b && b < r.end)
            };
            if out.iter().any(|o| crosses(&o.range)) {
                continue;
            }
        }
        // The first or the last box that it touches.
        let mut touching = (0..out.len()).filter(|&i| {
            let o = &out[i].range;
            o.start == a || o.end == a
        });
        let inside = match (a == b, valid, q & 3) {
            (true, false, 0) => Some(usize::from(p)),
            (true, _, 1) => touching.next(),
            (true, _, 2) => touching.next_back(),
            _ => None,
        };
        let mode = if (p ^ q) & 0x10 == 0 {
            DecorationBreak::Slice
        } else {
            DecorationBreak::Clone
        };
        let mut inline = InlineBox::new(a..b)
            .edges(edge(p >> 1), edge(q >> 1))
            .decoration_break(mode);
        inline.inside = inside;
        inline.direction = match (p ^ q.rotate_left(3)) & 7 {
            0 | 1 => Some(Direction::LeftToRight),
            2 | 3 => Some(Direction::RightToLeft),
            _ => None,
        };
        inline.white_space = ((p ^ q) & 0x60 == 0).then(|| white_space(p >> 2));
        out.push(inline);
    }
    out
}

/// `inner` is inside `outer`: of equal ranges, the later box, and an empty one
/// at an end of a box only if it says so.
pub fn is_inside(boxes: &[InlineBox], inner: usize, outer: usize) -> bool {
    let (i, o) = (&boxes[inner].range, &boxes[outer].range);
    if i.is_empty() {
        let says = |p: usize| p == outer || is_inside(boxes, p, outer);
        return (o.start < i.start && i.end < o.end) || boxes[inner].inside.is_some_and(says);
    }
    inner != outer && o.start <= i.start && i.end <= o.end && (i != o || outer < inner)
}

/// Valid spans: cuts snapped to character boundaries, each U+FFFC an atom
/// when `atoms` is set.
pub fn tiling(text: &str, params: &[u8], atoms: bool) -> Vec<Span<'static>> {
    let mut cuts: Vec<(usize, u8)> = params
        .iter()
        .map(|&p| (snap(text, usize::from(p) * text.len() / 255), p))
        .collect();
    cuts.sort_unstable();
    cuts.dedup_by_key(|c| c.0);
    let mut spans = Vec::new();
    let mut at = 0;
    let mut tag = 0;
    let mut style_byte = params.first().copied().unwrap_or(0);
    for (cut, p) in cuts.into_iter().chain([(text.len(), 0)]) {
        // Split [at, cut) into text and, if asked, atoms.
        let mut start = at;
        for (i, c) in text[at..cut].char_indices() {
            let i = at + i;
            if atoms && c == OBJECT_REPLACEMENT {
                if i > start {
                    let span = Span::text(start..i, style(style_byte)).tag(tag);
                    spans.push(decorate(span, style_byte));
                }
                let size = f32::from(style_byte % 64);
                // Some are narrower than nothing, by their margins.
                let width = if style_byte >= 192 { -size } else { size };
                let atom = Atom::new(width, size / 2.0, size / 4.0);
                let atom = Span::atom(i..i + 3, atom).tag(tag);
                spans.push(decorate(atom, style_byte.rotate_left(3)));
                start = i + 3;
            }
        }
        if cut > start {
            let span = Span::text(start..cut, style(style_byte)).tag(tag);
            let span = span.inserted_controls(p.count_ones() % 2 == 0);
            spans.push(decorate(span, style_byte));
        }
        at = cut;
        tag += 1;
        style_byte = p;
    }
    spans
}
