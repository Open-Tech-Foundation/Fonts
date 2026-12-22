//! Lay out hostile text in hostile spans: styles from two stacks at
//! several sizes and spacings, atoms at every U+FFFC, and, when the input
//! asks, spans that are not a valid tiling at all; text spans carry
//! baseline shifts, inline edges (once or on every line) and languages, and
//! every word-break mode is tried. Each span's text also changes case in its
//! language.
//!
//! Byte 0 picks the width, byte 1 the options, byte 2 the number of span
//! cuts `n` and the base style; the next `n` bytes place the cuts and choose
//! each span's style;
//! the rest is the text. Invalid spans must be errors; valid ones must lay
//! out with lines that tile the text, every run inside its span, and every
//! atom of the kept text placed once.
#![no_main]

use std::sync::{Arc, OnceLock};

use libfuzzer_sys::fuzz_target;
use otf_fonts_core::{Font, Tag, Variations};
use otf_fonts_layout::{
    Align, Atom, BaselineShift, Case, DecorationBreak, EdgeSide, InlineEdge, LayoutOptions,
    LineHeight, OBJECT_REPLACEMENT, Span, Style, WordBreak, change_case, layout_spans,
};
use otf_fonts_shape::Shaper;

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

fn stacks() -> &'static [Vec<Shaper>; 2] {
    static STACKS: OnceLock<[Vec<Shaper>; 2]> = OnceLock::new();
    STACKS.get_or_init(|| [load(400.0), load(700.0)])
}

/// A language from a byte: inherited, with its own glyphs (Turkish, Urdu),
/// line breaks (Japanese, Chinese) or case rules, or not a language.
fn language(b: u8) -> Option<&'static str> {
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

/// A style from a byte: stack, size, letter spacing, line height and
/// language.
fn style(b: u8) -> Style<'static> {
    let stack = &stacks()[usize::from(b & 1)];
    let size = [6.0, 12.0, 16.0, 40.0][usize::from((b >> 1) & 3)];
    let spacing = [0.0, 0.0, 1.5, -1.0][usize::from((b >> 3) & 3)];
    let mut style = Style::new(stack, size).letter_spacing(spacing);
    style.language = language(b);
    match (b >> 5) & 3 {
        0 => style,
        1 => style.line_height(LineHeight::Fixed(f32::from(b))),
        2 => style.line_height(LineHeight::Relative(f32::from(b) / 100.0)),
        _ => style.line_height(LineHeight::Normal),
    }
}

/// A span's baseline shift (text or atom), inline edges and whether they
/// repeat, from a byte.
fn decorate(span: Span<'static>, p: u8) -> Span<'static> {
    let shift = match p % 6 {
        0 | 1 => BaselineShift::Baseline,
        2 => BaselineShift::Sub,
        3 => BaselineShift::Super,
        4 => BaselineShift::Middle,
        _ => BaselineShift::Length(f32::from(p) / 8.0 - 16.0),
    };
    let edge = |b: u8| match b & 3 {
        0 => InlineEdge::default(),
        1 => InlineEdge::new(0.0, 1.0, 4.0),
        2 => InlineEdge::new(-3.0, 0.0, 2.0),
        _ => InlineEdge::new(f32::from(b), 2.0, 30.0),
    };
    let span = span.edges(edge(p >> 2), edge(p >> 4));
    let repeat = if p & 0x80 == 0 {
        DecorationBreak::Slice
    } else {
        DecorationBreak::Clone
    };
    let span = match span.style() {
        Some(style) => {
            let (range, tag, start, end) = (span.range.clone(), span.tag, span.start, span.end);
            Span::text(range, style.baseline_shift(shift))
                .tag(tag)
                .edges(start, end)
        }
        None => match span.as_atom() {
            Some(atom) => {
                let (range, tag, start, end) = (span.range.clone(), span.tag, span.start, span.end);
                Span::atom(range, atom.baseline_shift(shift))
                    .tag(tag)
                    .edges(start, end)
            }
            None => span,
        },
    };
    span.decoration_break(repeat)
}

/// Valid spans: cuts snapped to character boundaries, each U+FFFC an atom
/// when `atoms` is set.
fn tiling(text: &str, params: &[u8], atoms: bool) -> Vec<Span<'static>> {
    let snap = |mut i: usize| {
        while !text.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let mut cuts: Vec<(usize, u8)> = params
        .iter()
        .map(|&p| (snap(usize::from(p) * text.len() / 255), p))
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
                let atom = Span::atom(i..i + 3, Atom::new(size, size / 2.0, size / 4.0)).tag(tag);
                spans.push(decorate(atom, style_byte.rotate_left(3)));
                start = i + 3;
            }
        }
        if cut > start {
            let span = Span::text(start..cut, style(style_byte)).tag(tag);
            spans.push(decorate(span, style_byte));
        }
        at = cut;
        tag += 1;
        style_byte = p;
    }
    spans
}

/// Spans straight from the bytes, valid or not.
fn raw(text: &str, params: &[u8]) -> Vec<Span<'static>> {
    params
        .chunks(2)
        .map(|c| {
            let a = usize::from(c[0]) * (text.len() + 8) / 255;
            let b = usize::from(*c.get(1).unwrap_or(&0)) * (text.len() + 8) / 255;
            if c[0] & 1 == 0 {
                Span::text(a..b, style(c[0]))
            } else {
                Span::atom(a..b, Atom::new(f32::from(c[0]) - 8.0, 4.0, 1.0))
            }
        })
        .collect()
}

fuzz_target!(|data: &[u8]| {
    let Some((head, rest)) = data.split_first_chunk::<3>() else {
        return;
    };
    let n = usize::from(head[2] % 32).min(rest.len());
    let (params, rest) = rest.split_at(n);
    // Bound the work: layout is linear, but a fuzzer run should stay short.
    let text = String::from_utf8_lossy(&rest[..rest.len().min(2048)]);
    let flags = head[1];
    let mut options = LayoutOptions::new(12.0);
    options.width = match head[0] {
        0 => None,
        w => Some(f32::from(w)),
    };
    options.align = match flags % 3 {
        0 => Align::Start,
        1 => Align::Center,
        _ => Align::Justify,
    };
    options.line_height = match (flags >> 2) % 3 {
        0 => LineHeight::Normal,
        1 => LineHeight::Relative(1.5),
        _ => LineHeight::Fixed(14.0),
    };
    if flags & 0x10 != 0 {
        options = options.max_lines(usize::from(head[0] % 4), "…");
    }
    if flags & 0x20 != 0 {
        options = options.no_wrap("...");
    }
    options.word_break = match head[0] % 3 {
        0 => WordBreak::Normal,
        1 => WordBreak::BreakAll,
        _ => WordBreak::KeepAll,
    };
    options.overflow_wrap = head[2] & 0x40 == 0;
    options.shape.language = language(head[1] ^ head[2]).map(str::to_owned);
    let valid = flags & 0x80 == 0;
    let spans = if valid {
        tiling(&text, params, flags & 0x40 != 0)
    } else {
        raw(&text, params)
    };
    for span in &spans {
        let language = span.style().and_then(|s| s.language);
        for case in [Case::Upper, Case::Lower, Case::Title] {
            let mapped = change_case(&text, span.range.clone(), case, language);
            assert_eq!(mapped.is_ok(), text.get(span.range.clone()).is_some());
        }
    }
    let base = style(head[2] >> 3 | head[0] << 5);
    let block = match layout_spans(&text, &base, &spans, &options) {
        Ok(block) => block,
        Err(e) => {
            assert!(!valid, "valid spans failed: {e}");
            let _ = e.to_string();
            return;
        }
    };
    let mut at = 0;
    let mut placed = 0;
    let mut edges_seen = Vec::new();
    for line in &block.lines {
        assert_eq!(line.range.start, at, "lines must tile the text");
        assert!(line.content.end <= line.range.end);
        at = line.range.end;
        assert!(line.height.is_finite() && line.baseline.is_finite());
        for run in &line.runs {
            assert_eq!(run.ellipsis, run.span.is_none());
        }
        for run in line.runs.iter().filter_map(|r| r.span.map(|s| (r, s))) {
            let (run, span) = (run.0, &spans[run.1]);
            assert!(
                span.range.contains(&run.range.start),
                "run outside its span"
            );
            assert!(span.style().is_some());
        }
        for edge in &line.edges {
            let span = &spans[edge.span];
            let want = match edge.side {
                EdgeSide::Start => span.start,
                EdgeSide::End => span.end,
            };
            assert_eq!(edge.edge, want);
            assert!(edge.x.is_finite());
            if span.decoration_break == DecorationBreak::Slice {
                assert!(
                    !edges_seen.contains(&(edge.span, edge.side)),
                    "edge placed twice"
                );
                edges_seen.push((edge.span, edge.side));
            }
        }
        // A cloned span has both edges, once each, on exactly the lines
        // that show some of it.
        for (i, span) in spans.iter().enumerate() {
            if span.decoration_break == DecorationBreak::Slice {
                continue;
            }
            let shown =
                span.range.start.max(line.content.start) < span.range.end.min(line.content.end);
            for (side, edge) in [(EdgeSide::Start, span.start), (EdgeSide::End, span.end)] {
                let placed = line.edges.iter().filter(|e| (e.span, e.side) == (i, side));
                let want = usize::from(shown && !edge.is_empty());
                assert_eq!(placed.count(), want, "{side:?} edge of span {i}");
            }
        }
        for run in &line.runs {
            assert!(run.baseline.is_finite());
        }
        for atom in &line.atoms {
            assert_eq!(spans[atom.span].range, atom.range);
            assert!(line.content.contains(&atom.range.start));
            placed += 1;
        }
    }
    if !block.truncated {
        assert_eq!(at, text.len());
        let atoms = spans.iter().filter(|s| s.as_atom().is_some()).count();
        assert_eq!(placed, atoms, "every atom placed once");
    }
    assert!(block.height.is_finite() && block.width.is_finite());
});
