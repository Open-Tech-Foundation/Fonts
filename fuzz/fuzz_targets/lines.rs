//! Lay out hostile text one line at a time, each in a width of its own.
//!
//! Byte 0 picks the options, byte 1 the direction and language, byte 2 the
//! number of span cuts `n` and the base style; the next `n` bytes place the
//! cuts and make the boxes, and the 8 after them are the widths. The rest is
//! the text, as it is or, for half of the inputs, with each byte a word or a
//! separator, so that short inputs give lines of many scripts.
//!
//! The lines must tile the text whatever their widths; trying a line again
//! must change nothing; with one width they must be those of `layout_spans`,
//! as must the content widths; a paragraph that owns its text must give the same;
//! and the glyphs of each, mostly taken from the whole paragraph, must be
//! those of shaping the line itself, also when asked for as one piece. An input counts as reaching the target
//! if it gave three lines in at least two widths.
#![no_main]

use libfuzzer_sys::fuzz_target;
use otf_fonts_fuzz::{
    align, boxes, language, record, stacks, style, tiling, white_space, whole_pixels,
};
use otf_fonts_layout::{
    Align, Error, LayoutOptions, LineOptions, OverflowWrap, Paragraph, SpanKind, Style, WhiteSpace,
    WordBreak, layout_spans,
};
use otf_fonts_shape::{
    BidiParagraphs, Direction, Segment, ShapeOptions, ShapedParagraph, ShapedPieces, ShapedText,
    shape_segments,
};

/// Text that joins, forms ligatures, stacks marks, reorders and breaks.
const PIECES: [&str; 32] = [
    " ",
    " ",
    " ",
    " ",
    "  ",
    "\u{a0}",
    "\u{200b}",
    "\n",
    "\t",
    "\u{ad}",
    "\u{fffc}",
    "office",
    "fi",
    "ffl-",
    "To",
    "AV,",
    "(12.50)",
    "e\u{301}",
    "السلام",
    "عليكم",
    "لا",
    "وَرَحْمَةُ",
    "ـ",
    "٤٢",
    "שלום",
    "(שח)",
    "בְּ",
    "ஸ்ரீ",
    "கொடுக்க",
    "\u{202b}",
    "\u{2067}",
    "\u{2069}",
];

fn without_flags(mut shaped: ShapedText) -> ShapedText {
    for g in shaped.runs.iter_mut().flat_map(|r| &mut r.glyphs) {
        g.unsafe_to_break = false;
    }
    shaped
}

fuzz_target!(|data: &[u8]| {
    record(run(data));
});

/// Mostly room for a few words; one in eight for a letter or none.
fn width_of(w: u8) -> f32 {
    match w % 8 {
        0 => f32::from(w) / 16.0,
        _ => 40.0 + f32::from(w) * 1.5,
    }
}

fn run(data: &[u8]) -> bool {
    let Some((&[flags, more, head], rest)) = data.split_first_chunk::<3>() else {
        return false;
    };
    let Some((params, rest)) = rest.split_at_checked(usize::from(head % 16)) else {
        return false;
    };
    let Some((widths, rest)) = rest.split_first_chunk::<8>() else {
        return false;
    };
    // Bound the work: layout is linear, but a fuzzer run should stay short.
    let rest = &rest[..rest.len().min(256)];
    let text: String = if flags & 1 == 0 {
        rest.iter()
            .take(48)
            .map(|&b| PIECES[usize::from(b % 32)])
            .collect()
    } else {
        String::from_utf8_lossy(rest).into_owned()
    };

    let mut options = LayoutOptions::new(12.0);
    options.align = match (flags >> 1) % 4 {
        0 => Align::Start,
        1 => Align::Center,
        2 => Align::End,
        _ => Align::Justify,
    };
    options.align_last = align(widths[5] ^ more);
    options.word_break = match flags >> 3 & 3 {
        0 | 1 => WordBreak::Normal,
        2 => WordBreak::BreakAll,
        _ => WordBreak::KeepAll,
    };
    options.overflow_wrap = match (flags & 0x20 == 0, more & 0x10 == 0) {
        (false, _) => OverflowWrap::Normal,
        (true, true) => OverflowWrap::Anywhere,
        (true, false) => OverflowWrap::BreakWord,
    };
    options.white_space = white_space(widths[7] ^ flags >> 6);
    options.ellipsis = (flags & 0x40 != 0).then(|| "…".to_owned());
    options.indent = f32::from(more % 5) * 7.0 - 7.0;
    options.shape.language = language(more).map(str::to_owned);
    options.shape.direction = match more >> 6 {
        0 => Some(Direction::LeftToRight),
        1 => Some(Direction::RightToLeft),
        _ => None,
    };
    options.whole_pixels = whole_pixels(flags);
    let spans = tiling(&text, params, more & 0x20 == 0);
    let boxes = boxes(&text, params, true);
    let base = style(head);
    let white_space = base.white_space.unwrap_or(options.white_space);
    let wraps = !matches!(white_space, WhiteSpace::NoWrap | WhiteSpace::Pre);
    let paragraph = Paragraph::new(&text, &base, &spans, &boxes, &options).unwrap();

    // The first span's style alone, to compare shaping with.
    let shape = ShapeOptions::new(12.0);
    let stack = &stacks()[0];
    let bidi = BidiParagraphs::new(&text, options.shape.direction);
    let shaped: Vec<_> = bidi
        .paragraphs()
        .map(|(p, _)| {
            let segment = [Segment::new(p.clone(), stack, &shape)];
            let whole = ShapedParagraph::new(&text, p.clone(), &bidi, &segment).unwrap();
            (p, whole)
        })
        .collect();
    let together = [Segment::new(0..text.len(), stack, &shape)];
    let together = ShapedParagraph::all(&text, &bidi, &together).unwrap();
    assert_eq!(together.len(), shaped.len());
    for (one, (_, alone)) in together.iter().zip(&shaped) {
        assert_eq!(one.shaped(), alone.shaped(), "not as shaped alone");
    }
    let mut pieces = ShapedPieces::new();

    // Nothing has less width with more text.
    let tame = boxes
        .iter()
        .all(|b| b.start.margin >= 0.0 && b.end.margin >= 0.0)
        && spans.iter().all(|s| {
            s.style()
                .is_none_or(|s| s.letter_spacing >= 0.0 && s.word_spacing >= 0.0)
        });

    // With less work allowed, a line is the same or stops with the error.
    let max = u64::from(more ^ widths[6]) * 4;
    let limited = options.clone().max_work(max);
    let limited = Paragraph::new(&text, &base, &spans, &boxes, &limited);
    let stopped = Error::TooMuchWork { max };
    if let Err(e) = &limited {
        assert_eq!(*e, stopped);
    }

    let (mut at, mut top) = (0, 0.0);
    let (mut lines, mut used) = (0, Vec::new());
    for &w in widths.iter().cycle() {
        let width = width_of(w);
        let place = LineOptions::new(width).at(f32::from(w % 7), top);
        let Some(laid) = paragraph.line(at, &place).unwrap() else {
            break;
        };
        if let Ok(limited) = &limited {
            match limited.line(at, &place) {
                Ok(same) => assert_eq!(same.as_ref(), Some(&laid)),
                Err(e) => assert_eq!(e, stopped),
            }
        }
        let line = &laid.line;
        // The next of a line with only empty boxes, after the text, is past it.
        let end = laid.next.min(text.len());
        assert_eq!(line.range, at..end, "lines must tile the text");
        assert!(laid.next > at && text.is_char_boundary(end));
        assert!(line.content.end <= line.range.end);
        assert!(!laid.truncated || !wraps);
        assert!(line.width.is_finite() && line.height.is_finite());

        at = laid.next;
        top += line.height;
        lines += 1;
        used.push(w);
        // The rest is checked on the first lines, and on one in eight.
        if lines > 4 && lines % 8 != 0 {
            continue;
        }

        // Other tries leave it as it is.
        let at = line.range.start;
        let narrower = LineOptions::new(width / 2.0).at(place.x, place.top);
        let tried = paragraph.line(at, &narrower).unwrap().unwrap();
        if wraps && !text[line.range.clone()].contains('\t') {
            assert!(tried.next <= laid.next, "narrower, yet it holds more");
        }
        // A line that is too wide is the shortest there is.
        let indent = if at == 0 { options.indent } else { 0.0 };
        if tame && line.width > width - indent + 0.01 {
            let shortest = LineOptions::new(0.0).at(place.x, place.top);
            let shortest = paragraph.line(at, &shortest).unwrap().unwrap();
            let line = &shortest.line;
            assert_eq!(line.range.end, laid.next, "too wide, yet not the shortest");
        }
        let last = paragraph.line(at, &place.last(true)).unwrap().unwrap();
        assert_eq!(last.next, laid.next);
        assert!(last.line.content.end <= line.content.end);
        assert_eq!(paragraph.line(at, &place).unwrap().as_ref(), Some(&laid));

        let content = line.content.clone();
        if !content.is_empty() {
            let part = shaped.partition_point(|(p, _)| p.end <= at);
            let segment = [Segment::new(content.clone(), stack, &shape)];
            let got = shaped[part].1.line(&text, content.clone(), &bidi, &segment);
            let want = shape_segments(&text, content.clone(), &bidi, &segment);
            let want = without_flags(want.unwrap());
            assert_eq!(without_flags(got.unwrap()), want, "not as shaped whole");
            // The line, and its first and last letters, as pieces.
            let inside = |n: usize| text.is_char_boundary(n) && content.contains(&n);
            let first = (content.start + 1..content.end).find(|&n| inside(n));
            let last = (content.start + 1..content.end).rfind(|&n| inside(n));
            let ends = [
                Some(content.clone()),
                first.map(|n| content.start..n),
                last.map(|n| n..content.end),
            ];
            for line in ends.into_iter().flatten() {
                let all = Segment::new(0..text.len(), stack, &shape);
                let piece = shaped[part].1.piece(&text, &line, &bidi, &all, &mut pieces);
                let Some((level, glyphs)) = piece.unwrap() else {
                    continue;
                };
                let segment = [Segment::new(line.clone(), stack, &shape)];
                let want = shape_segments(&text, line, &bidi, &segment).unwrap();
                let want = without_flags(want).runs;
                let mut glyphs = glyphs.to_vec();
                glyphs.iter_mut().for_each(|g| g.unsafe_to_break = false);
                assert_eq!((want.len(), want[0].level), (1, level), "not one piece");
                assert_eq!(glyphs, want[0].glyphs, "not as shaped in a piece");
            }
        }
    }
    assert_eq!(at.min(text.len()), text.len());

    // The content widths are those of the block at no width and at any.
    let block_width = |options: LayoutOptions| {
        let block = layout_spans(&text, &base, &spans, &boxes, &options);
        block.unwrap().width
    };
    let max = paragraph.max_content_width().unwrap();
    // Unless something takes lines back: then a piece can be wider.
    let whole = block_width(options.clone());
    let positive = options.indent >= 0.0
        && boxes
            .iter()
            .all(|b| b.start.width() >= 0.0 && b.end.width() >= 0.0)
        && spans.iter().all(|s| match &s.kind {
            SpanKind::Text(s) => s.letter_spacing >= 0.0 && s.word_spacing >= 0.0,
            SpanKind::Atom(a) => a.width >= 0.0,
        });
    assert!(max == whole || (!positive && max > whole));
    {
        let min = paragraph.min_content_width().unwrap();
        // The breaks of `BreakWord` do not count in it.
        let counted = match options.overflow_wrap {
            OverflowWrap::BreakWord => OverflowWrap::Normal,
            other => other,
        };
        let mut narrowest = options.clone().width(0.0).overflow_wrap(counted);
        narrowest.ellipsis = None;
        let count = |mut style: Style<'static>| {
            if style.overflow_wrap == Some(OverflowWrap::BreakWord) {
                style.overflow_wrap = Some(OverflowWrap::Normal);
            }
            style
        };
        let mut counted = spans.clone();
        for span in &mut counted {
            if let SpanKind::Text(style) = &mut span.kind {
                *style = count(*style);
            }
        }
        let block = layout_spans(&text, &count(base), &counted, &boxes, &narrowest);
        let block = block.unwrap().width;
        assert!(min == block || (!positive && min > block - 0.002));
        assert!(min <= max || positive);
    }

    // In one width, from any thread or order, the lines of the whole block.
    let width = width_of(widths[0]);
    let block = layout_spans(&text, &base, &spans, &boxes, &options.clone().width(width)).unwrap();
    for line in block.lines.iter().rev().take(5) {
        let place = LineOptions::new(width).at(0.0, line.top);
        let laid = paragraph.line(line.range.start, &place).unwrap().unwrap();
        assert_eq!(&laid.line, line);
    }
    let widths = |p: &Paragraph<'_>| (p.min_content_width(), p.max_content_width());
    let borrowed = widths(&paragraph);
    let owned = paragraph.into_owned();
    assert_eq!(widths(&owned), borrowed);
    for line in block.lines.iter().take(5) {
        let place = LineOptions::new(width).at(0.0, line.top);
        let laid = owned.line(line.range.start, &place).unwrap().unwrap();
        assert_eq!(&laid.line, line, "not the same when owned");
    }
    // `Anywhere` and `BreakWord` break lines the same way.
    let other = match options.overflow_wrap {
        OverflowWrap::Normal => None,
        OverflowWrap::Anywhere => Some(OverflowWrap::BreakWord),
        OverflowWrap::BreakWord => Some(OverflowWrap::Anywhere),
    };
    if let Some(other) = other {
        let options = options.clone().width(width).overflow_wrap(other);
        let same = layout_spans(&text, &base, &spans, &boxes, &options).unwrap();
        assert_eq!(same, block);
    }

    used.sort_unstable();
    used.dedup();
    lines >= 3 && used.len() >= 2
}
