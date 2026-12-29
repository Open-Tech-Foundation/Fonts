//! Lay out hostile text in hostile spans: styles from two stacks at
//! several sizes and spacings, atoms at every U+FFFC, and, when the input
//! asks, spans that are not a valid tiling at all; text spans carry
//! baseline shifts, languages and settings for how lines break, nested inline boxes (sliced and cloned)
//! hold any part of the text, and every word-break mode is tried.
//!
//! Byte 0 picks the width, byte 1 the options, byte 2 the number of span
//! cuts `n` and the base style; the next `n` bytes place the cuts and choose
//! each span's style;
//! the rest is the text. Invalid spans must be errors; valid ones must lay
//! out with lines that tile the text, every run inside its span, every
//! atom of the kept text placed once, and every box on exactly the lines
//! that show it, inside the boxes around it.
//!
//! An input reaches the target if its spans are valid, there are two or more,
//! its text wraps, and a box shows on a line.
#![no_main]

use libfuzzer_sys::fuzz_target;
use otf_fonts_fuzz::{
    HARD_BREAKS, align, boxes, is_inside, language, record, style, tiling, white_space,
    whole_pixels, wraps,
};
use otf_fonts_layout::{
    Align, Atom, BoxFragment, DecorationBreak, EdgeSide, Error, LayoutOptions, LineHeight,
    OverflowWrap, Span, Style, WhiteSpace, WordBreak, layout_spans,
};
use otf_fonts_shape::Direction;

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

fn is_control(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fuzz_target!(|data: &[u8]| {
    record(run(data));
});

fn run(data: &[u8]) -> bool {
    let Some((head, rest)) = data.split_first_chunk::<3>() else {
        return false;
    };
    let n = usize::from(head[2] % 32).min(rest.len());
    let (params, rest) = rest.split_at(n);
    // Bound the work: layout is linear, but a fuzzer run should stay short.
    let text = String::from_utf8_lossy(&rest[..rest.len().min(2048)]);
    // Bidi controls are rare in the bytes.
    let text = text
        .replace('\u{1}', "\u{2067}")
        .replace('\u{2}', "\u{2069}");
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
    options.align_last = align(head[0].rotate_left(5) ^ head[2]);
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
    } else {
        options.white_space = white_space(head[0].rotate_left(3) ^ head[2]);
    }
    options.word_break = match head[0] % 3 {
        0 => WordBreak::Normal,
        1 => WordBreak::BreakAll,
        _ => WordBreak::KeepAll,
    };
    options.overflow_wrap = match (head[2] & 0x40 == 0, head[2] & 0x80 == 0) {
        (false, _) => OverflowWrap::Normal,
        (true, true) => OverflowWrap::Anywhere,
        (true, false) => OverflowWrap::BreakWord,
    };
    options.shape.language = language(head[1] ^ head[2]).map(str::to_owned);
    options.whole_pixels = whole_pixels(head[2]);
    let valid = flags & 0x80 == 0;
    let spans = if valid {
        tiling(&text, params, flags & 0x40 != 0)
    } else {
        raw(&text, params)
    };
    let boxes = boxes(&text, params, valid);
    let base = style(head[2] >> 3 | head[0] << 5);
    let block = match layout_spans(&text, &base, &spans, &boxes, &options) {
        Ok(block) => block,
        Err(e) => {
            assert!(!valid, "valid spans failed: {e}");
            let _ = e.to_string();
            return false;
        }
    };
    // Under a limit it is the same, or the typed error.
    let max = u64::from(head[1] ^ head[2]) * 8;
    match layout_spans(&text, &base, &spans, &boxes, &options.clone().max_work(max)) {
        Ok(limited) => assert_eq!(limited, block),
        Err(e) => assert_eq!(e, Error::TooMuchWork { max }),
    }
    let mut at = 0;
    let mut placed = 0;
    // How often each sliced box's start and end edge is placed.
    let mut seen = vec![[0; 2]; boxes.len()];
    let mut pieces = vec![0; boxes.len()];
    let tame = boxes
        .iter()
        .all(|b| b.start.margin >= 0.0 && b.end.margin >= 0.0)
        && spans.iter().all(|s| {
            s.style()
                .is_none_or(|s| s.letter_spacing >= 0.0 && s.word_spacing >= 0.0)
                && s.as_atom().is_none_or(|a| a.width >= 0.0)
        });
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
        // As wide as what is on it.
        let glyphs: f32 = line
            .runs
            .iter()
            .flat_map(|r| &r.glyphs)
            .map(|g| g.advance)
            .sum();
        let atoms: f32 = line.atoms.iter().map(|a| a.width).sum();
        let sizes: f32 = line.atoms.iter().map(|a| a.width.abs()).sum();
        let edges: f32 = line
            .boxes
            .iter()
            .flat_map(BoxFragment::edges)
            .map(|e| e.edge.width())
            .sum();
        let slack = 0.01 + 1e-4 * (glyphs.abs() + sizes + edges.abs());
        // Without what hangs: spaces where it wraps, and those with no room
        // before a hard break.
        let hung = glyphs + atoms + edges - line.width;
        if hung.abs() > slack {
            let hangs = |s: &Style<'_>| s.white_space == Some(WhiteSpace::PreWrap);
            let all = spans.iter().filter_map(|s| s.style()).chain([&base]);
            assert!(options.white_space == WhiteSpace::PreWrap || all.into_iter().any(hangs));
            let wraps = at < text.len() && !text[line.range.clone()].ends_with(HARD_BREAKS);
            assert!(!line.ellipsis);
            if wraps {
                // It is some of the last spaces, which can be of less than no
                // width with negative spacing.
                let shown = &text[line.content.clone()];
                let from = line.content.start
                    + shown
                        .trim_end_matches(|c: char| c.is_whitespace() || is_control(c))
                        .len();
                let mut spaces: Vec<_> = line
                    .runs
                    .iter()
                    .flat_map(|r| &r.glyphs)
                    .filter(|g| g.cluster as usize >= from)
                    .map(|g| (g.cluster, g.advance))
                    .collect();
                spaces.sort_by_key(|s| std::cmp::Reverse(s.0));
                let mut sum = 0.0;
                let mut sums = spaces.iter().map(|s| {
                    sum += s.1;
                    sum
                });
                assert!(sums.any(|sum| (sum - hung).abs() <= slack), "hangs {hung}");
            } else {
                assert!(hung > 0.0 && text[line.content.clone()].ends_with(char::is_whitespace));
                assert!(line.width >= options.width.unwrap() - slack);
            }
        }
        for (i, b) in boxes.iter().enumerate() {
            let on: Vec<(usize, &BoxFragment)> = line
                .boxes
                .iter()
                .enumerate()
                .filter(|(_, f)| f.index == i)
                .collect();
            // It is where some of its text shows, and not off its lines. Its
            // spaces, its breaks and empty boxes can put it on others.
            let shown = b.range.start.max(line.content.start) < b.range.end.min(line.content.end);
            let touches = b.range.start <= line.range.end && b.range.end >= line.range.start;
            assert!(
                !on.is_empty() || !shown,
                "box {i} not on {:?}",
                line.content
            );
            assert!(on.is_empty() || touches, "box {i} on {:?}", line.content);
            pieces[i] += on.len();
            let mut count = [0; 2];
            for edge in on.iter().flat_map(|(_, f)| f.edges()) {
                let (n, want) = match edge.side {
                    EdgeSide::Start => (0, b.start),
                    EdgeSide::End => (1, b.end),
                };
                assert_eq!(edge.edge, want);
                // Its start is on the left if it is left to right.
                let ltr = b.direction.unwrap_or(line.direction) == Direction::LeftToRight;
                assert_eq!(edge.left, (edge.side == EdgeSide::Start) == ltr);
                assert!(edge.x.is_finite());
                count[n] += 1;
            }
            match b.decoration_break {
                DecorationBreak::Clone => assert_eq!(count, [usize::from(!on.is_empty()); 2]),
                DecorationBreak::Slice => {
                    seen[i][0] += count[0];
                    seen[i][1] += count[1];
                }
            }
            // Every fragment is in one of each box around it, listed before.
            for (at, f) in &on {
                assert!(f.x.is_finite() && f.width.is_finite());
                for o in (0..boxes.len()).filter(|&o| is_inside(&boxes, i, o)) {
                    let mut around = line.boxes[..*at].iter().filter(|g| g.index == o);
                    let (from, to) = (f.x, f.x + f.width);
                    assert!(
                        around.any(|g| {
                            let c = g.content_box();
                            !tame || (c.start <= from + slack && to <= c.end + slack)
                        }),
                        "box {i} outside box {o}"
                    );
                }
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
    for (i, b) in boxes.iter().enumerate() {
        assert!(seen[i].iter().all(|&n| n <= 1), "edge placed twice");
        if block.truncated {
            continue;
        }
        // Only an empty box without edges can have no line: after the text.
        let bare = b.range.is_empty() && b.start.width() == 0.0 && b.end.width() == 0.0;
        assert!(pieces[i] > 0 || bare, "box {i} is nowhere");
        if b.decoration_break == DecorationBreak::Slice && pieces[i] > 0 {
            assert_eq!(seen[i], [1; 2], "edges of box {i} placed once");
        }
    }
    if !block.truncated {
        assert_eq!(at, text.len());
        let atoms = spans.iter().filter(|s| s.as_atom().is_some()).count();
        assert_eq!(placed, atoms, "every atom placed once");
    }
    assert!(block.height.is_finite() && block.width.is_finite());
    valid && spans.len() >= 2 && wraps(&text, &block) && pieces.iter().any(|&n| n > 0)
}
