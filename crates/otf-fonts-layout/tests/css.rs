//! Paragraphs as a browser lays them out: each test names the section of CSS
//! it follows (CSS Text 3 is the Candidate Recommendation Draft of 14 August
//! 2026) and shows the HTML. Positions marked "Chrome" are what Chrome 159
//! gives for that HTML in the same fonts, to a hundredth.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::single_range_in_vec_init
)]

use std::sync::OnceLock;

use otf_fonts_core::{Font, Variations};
use otf_fonts_layout::{
    Align, Atom, DecorationBreak, EdgeSide, InlineBox, InlineEdge, Layout, LayoutOptions, Line,
    LineHeight, LineOptions, OverflowWrap, Paragraph, Span, Style, WhiteSpace, WholePixelMetrics,
    WordBreak, layout, layout_spans,
};
use otf_fonts_shape::{Direction, Shaper};

fn shaper(path: &str) -> Shaper {
    let path = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
    let font = Font::from_bytes(std::fs::read(&path).unwrap().into(), 0).unwrap();
    Shaper::new(&font, &Variations::new()).unwrap()
}

/// `font: 20px T, C, H`: a font with round advances (`a` 10, `b` 8, `x` 9,
/// `y` 11 and the space 6 pixels), then Cantarell and Noto Sans Hebrew.
fn stack() -> &'static [Shaper] {
    static STACK: OnceLock<Vec<Shaper>> = OnceLock::new();
    STACK.get_or_init(|| {
        [
            "corpus/fonts/LongContext-Test.ttf",
            "corpus/fonts/Cantarell-VF.otf",
            "corpus/fonts/NotoSansHebrew-Regular.ttf",
        ]
        .map(shaper)
        .into()
    })
}

fn noto() -> &'static [Shaper] {
    static STACK: OnceLock<Vec<Shaper>> = OnceLock::new();
    STACK.get_or_init(|| {
        vec![shaper(
            "crates/otf-fonts-bundled/fonts/NotoSans-Regular.ttf",
        )]
    })
}

/// Within a fiftieth of a pixel: Chrome rounds to 1/64.
fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.03
}

fn contents<'t>(text: &'t str, block: &Layout) -> Vec<&'t str> {
    let of = |line: &Line| &text[line.content.clone()];
    block.lines.iter().map(of).collect()
}

/// `padding: 0 5px` around `range`.
fn padded(range: core::ops::Range<usize>) -> InlineBox {
    let side = InlineEdge::new(0.0, 0.0, 5.0);
    InlineBox::new(range).edges(side, side)
}

fn laid(text: &str, boxes: &[InlineBox], options: &LayoutOptions) -> Layout {
    let base = Style::new(stack(), 20.0);
    let all = 0..text.len();
    let spans = [Span::text(all.clone(), base)];
    let spans = if all.is_empty() { &[] } else { &spans[..] };
    layout_spans(text, &base, spans, boxes, options).unwrap()
}

/// The pieces of the boxes on each line, as `getClientRects` gives them: the
/// box, its left and its right end, with `[` and `]` for an edge there.
fn rects(block: &Layout) -> Vec<Vec<String>> {
    let rect = |b: &otf_fonts_layout::BoxFragment| {
        let (left, right) = (b.left.is_some(), b.right.is_some());
        // To the pixel, as all the widths are whole but Hebrew's.
        let ends = b.margin_box();
        format!(
            "{}{}{}..{}{}",
            b.index,
            if left { "[" } else { " " },
            ends.start.round(),
            ends.end.round(),
            if right { "]" } else { "" }
        )
    };
    let line = |line: &Line| line.boxes.iter().map(rect).collect();
    block.lines.iter().map(line).collect()
}

// ----- Overflow of broken words: CSS Text 3 §5 and §5.4 -----

/// `<div style="font: 17px Noto Sans; width: 17px; overflow-wrap:
/// break-word">word</div>`
///
/// §5: "the UA must minimize the amount of content overflowing a line by
/// wrapping the line at a soft wrap opportunity, if one exists". `r` loses
/// its kerning with `d` when the line ends between them.
#[test]
fn every_piece_of_a_broken_word_fits() {
    let lines = |text: &str, width: f32| {
        let options = LayoutOptions::new(17.0).overflow_wrap(OverflowWrap::BreakWord);
        let block = layout(noto(), text, &options.width(width)).unwrap();
        for line in &block.lines {
            let one = text[line.content.clone()].chars().count() == 1;
            assert!(line.width <= width + 0.001 || one, "{width}: {line:?}");
        }
        contents(text, &block).join("|")
    };
    let or = layout(noto(), "or", &LayoutOptions::new(17.0))
        .unwrap()
        .width;
    assert!(close(or, 17.306), "{or}");
    assert_eq!(lines("word", 17.0), "w|o|r|d");
    assert_eq!(lines("word", 16.9), "w|o|r|d");
    // Exactly as wide as the piece, and just under.
    assert_eq!(lines("word", or), "w|or|d");
    assert_eq!(lines("word", or - 0.01), "w|o|rd");
    // The width of the whole word holds it, and just under does not.
    let word = layout(noto(), "word", &LayoutOptions::new(17.0)).unwrap();
    assert_eq!(lines("word", word.width), "word");
    assert_eq!(lines("word", word.width - 0.01), "wor|d");
    // At any width, for words that kern, join and form ligatures.
    for step in 0..400 {
        let width = 9.0 + step as f32 * 0.13;
        lines("word AVATAR Toffee, LTAY", width);
    }
}

/// The same at a break after a space or a hyphen, where the line has other
/// text to give up, and for the text before an ellipsis.
#[test]
fn no_line_is_wider_than_measured() {
    let text = "To AV, LT. Wa-ve Ty; r. fjord-Yo";
    for step in 0..500 {
        let width = 30.0 + step as f32 * 0.21;
        let mut options = LayoutOptions::new(17.0).width(width);
        let fits = |block: &Layout| {
            for line in &block.lines {
                assert!(line.width <= width + 0.001, "{width}: {line:?}");
            }
        };
        fits(&layout(noto(), text, &options).unwrap());
        options = options.max_lines(1, "…");
        fits(&layout(noto(), text, &options).unwrap());
        fits(&layout(noto(), text, &options.no_wrap("…")).unwrap());
    }
}

// ----- Overflowing lines are start-aligned: CSS Text 3 §6.1 -----

/// `<div style="width: 30px; text-align: …" dir="…">`
///
/// "If … the inline contents of a line box are too long to fit within it,
/// then the contents are start-aligned: any content that doesn't fit
/// overflows the line box's end edge."
#[test]
fn text_too_wide_starts_at_the_start_and_overflows_the_end() {
    let hebrew = [stack()[2].clone()];
    for align in [
        Align::Start,
        Align::End,
        Align::Left,
        Align::Right,
        Align::Center,
        Align::Justify,
    ] {
        let options = LayoutOptions::new(20.0).width(30.0).align(align);
        let options = options.overflow_wrap(OverflowWrap::Normal);
        let line = |stack, text, options: &LayoutOptions| {
            let block = layout(stack, text, options).unwrap();
            assert_eq!(block.lines.len(), 1);
            block.lines[0].clone()
        };
        let first = |line: &Line| line.runs[0].glyphs[0].x;

        let ltr = line(stack(), "aaaaaa", &options);
        assert_eq!((ltr.x, first(&ltr), ltr.width), (0.0, 0.0, 60.0));

        // Chrome: the last letter, on the left, from -30.56.
        let rtl = line(&hebrew, "אבגדהו", &options);
        assert!(close(rtl.x, -30.56), "{align:?}: {}", rtl.x);
        assert!(close(rtl.x + rtl.width, 30.0));
        assert_eq!(first(&rtl), rtl.x);
        // `text-indent: 10px` takes from the right. Chrome: -40.56.
        let indented = line(&hebrew, "אבגדהו", &options.clone().indent(10.0));
        assert!(close(indented.x, -40.56), "{align:?}: {}", indented.x);

        // Text that fits is aligned as before.
        let x = match align {
            Align::Left => 0.0,
            Align::End => 0.0,
            Align::Center => 2.0,
            _ => 4.0,
        };
        let fits = line(&hebrew, "אב", &options.clone().width(28.1));
        assert!(close(fits.x, x), "{align:?}: {}", fits.x);
    }
}

/// `<div dir=rtl style="width: 30px"><span style="padding: 0 5px">`: boxes
/// move with the text.
#[test]
fn boxes_overflow_with_their_text() {
    let text = "אבגדהו";
    let base = Style::new(stack(), 20.0);
    let side = InlineEdge::new(0.0, 0.0, 5.0);
    let boxes = [InlineBox::new(0..text.len()).edges(side, side)];
    let options = LayoutOptions::new(20.0).width(30.0).align(Align::Left);
    let options = options.overflow_wrap(OverflowWrap::Normal);
    let spans = [Span::text(0..text.len(), base)];
    let block = layout_spans(text, &base, &spans, &boxes, &options).unwrap();
    let margin_box = block.lines[0].boxes[0].margin_box();
    assert!(close(margin_box.end, 30.0) && close(margin_box.start, -40.56));
}

// ----- Boxes and line breaks: CSS 2.1 §9.4.2 and §9.2.2, Text 3 §4.1.3 -----

/// `<pre>x<span style="padding: 0 5px">⏎ab</span></pre>` and others: a
/// preserved line feed is content of the box it is in, so the box is on the
/// line that it ends. Positions as in Chrome.
#[test]
fn a_line_break_is_in_the_box_it_is_in() {
    let options = LayoutOptions::new(20.0);
    let of = |text: &str, range| rects(&laid(text, &[padded(range)], &options));
    // `<span>⏎ab</span>x`: the start edge is on the first line.
    assert_eq!(of("\nabx", 0..3), [["0[0..5"], ["0 0..23]"]]);
    assert_eq!(of("x\nab", 1..4), [["0[9..14"], ["0 0..23]"]]);
    // `x<span>⏎</span>y`: only a break, both edges.
    assert_eq!(of("x\ny", 1..2), [vec!["0[9..19]"], vec![]]);
    assert_eq!(of("\ny", 0..1), [vec!["0[0..10]"], vec![]]);
    // `<span>ab⏎</span>x`: the end edge is before the break.
    assert_eq!(of("ab\nx", 0..3), [vec!["0[0..28]"], vec![]]);
    // `<span>a⏎⏎b</span>`: a piece on the empty line.
    assert_eq!(of("a\n\nb", 0..4), [["0[0..15"], ["0 0..0"], ["0 0..13]"]]);
    // `<span>a⏎⏎</span>b`
    assert_eq!(
        of("a\n\nb", 0..3),
        [vec!["0[0..15"], vec!["0 0..5]"], vec![]]
    );
    // `box-decoration-break: clone`: both edges on the empty line too.
    let clone = padded(0..4).decoration_break(DecorationBreak::Clone);
    assert_eq!(
        rects(&laid("a\n\nb", &[clone], &options)),
        [["0[0..20]"], ["0[0..10]"], ["0[0..18]"]]
    );
    // A box in a box, both starting with the break.
    let nested = [padded(1..4), padded(1..3)];
    assert_eq!(
        rects(&laid("x\nab", &nested, &options)),
        [["0[9..19", "1[14..19"], ["0 0..28]", "1 0..15]"]]
    );
}

/// `<pre dir=rtl style="width: 100px"><span style="padding: 0 5px">⏎אב</span>ג`
#[test]
fn a_line_break_in_a_box_right_to_left() {
    let text = "\nאבג";
    let options = LayoutOptions::new(20.0).width(100.0);
    let mut options = options.align(Align::Start);
    options.shape.direction = Some(otf_fonts_shape::Direction::RightToLeft);
    let block = laid(text, &[padded(0..5)], &options);
    // Chrome: 95..100, then 70.91..100.
    assert_eq!(rects(&block), [["0 95..100]"], ["0[71..100"]]);
}

/// The edges on a line with a break take room there: `<span>` moves down
/// with its neighbour if its start edge does not fit (CSS Text 3 §5).
#[test]
fn an_edge_before_a_line_break_takes_room() {
    // `bb x<span style="padding-left: 5px">⏎a</span>` in 33 and 36 pixels:
    // "bb x" is 31 wide.
    let text = "bb x\na";
    let of = |width: f32| {
        let boxes = [padded(4..6)];
        let block = laid(text, &boxes, &LayoutOptions::new(20.0).width(width));
        contents(text, &block).join("|")
    };
    assert_eq!(of(36.0), "bb x|a");
    assert_eq!(of(33.0), "bb|x|a");
}

// ----- Empty inline boxes: CSS 2.1 §9.4.2, Text 3 §5.1 -----

/// `<i style="padding: 0 5px"></i>` at `at`.
fn empty(at: usize) -> InlineBox {
    padded(at..at)
}

fn glyphs_at(line: &Line) -> Vec<i32> {
    let glyphs = line.runs.iter().flat_map(|r| &r.glyphs);
    let mut at: Vec<i32> = glyphs.map(|g| g.x.round() as i32).collect();
    at.sort_unstable();
    at
}

/// An empty `<i style="padding: 0 5px"></i>` takes the room of its edges
/// between its neighbours. Positions as in Chrome.
#[test]
fn an_empty_box_takes_the_room_of_its_edges() {
    let options = LayoutOptions::new(20.0);
    let of = |text: &str, at| laid(text, &[empty(at)], &options);
    // `ab<i></i>b`
    let block = of("abb", 2);
    assert_eq!(rects(&block), [["0[18..28]"]]);
    assert_eq!(glyphs_at(&block.lines[0]), [0, 10, 28]);
    assert!(close(block.width, 36.0));
    // `x<i></i>a`: `xa` does not join across the edges.
    assert_eq!(glyphs_at(&of("xa", 1).lines[0]), [0, 19]);
    // `ab <i></i>`: the space before it still goes.
    assert_eq!(rects(&of("ab ", 3)), [["0[18..28]"]]);
    // `<b>ab<i></i></b>b`: inside the box at its end.
    let boxes = [padded(0..2), empty(2).inside(0)];
    let block = laid("abb", &boxes, &options);
    assert_eq!(rects(&block), [["0[0..38]", "1[23..33]"]]);
    // `<b>ab</b><i></i>b`: the same ranges, outside.
    let boxes = [padded(0..2), empty(2)];
    let block = laid("abb", &boxes, &options);
    assert_eq!(rects(&block), [["0[0..28]", "1[28..38]"]]);
    // `<b><i></i>ab</b>`
    let boxes = [padded(0..2), empty(0).inside(0)];
    let block = laid("ab", &boxes, &options);
    assert_eq!(rects(&block), [["0[0..38]", "1[5..15]"]]);
}

/// Without edges it has a place, and the text is shaped as without it.
#[test]
fn an_empty_box_without_edges_has_a_place() {
    let options = LayoutOptions::new(20.0);
    // `x<i></i>a`
    let block = laid("xa", &[InlineBox::new(1..1)], &options);
    let plain = laid("xa", &[], &options);
    let ids = |b: &Layout| -> Vec<_> {
        let runs = b.lines[0].runs.iter();
        runs.flat_map(|r| &r.glyphs).map(|g| g.id).collect()
    };
    assert_eq!(ids(&block), ids(&plain));
    assert_eq!(block.lines[0].boxes.len(), 1);
    assert!(close(block.lines[0].boxes[0].width, 0.0));
    assert!(close(block.width, plain.width));
    // `ab<br><i></i>`, and `<i></i>` alone: it makes no line (CSS 2.1
    // §9.4.2).
    let one = laid("ab\n", &[InlineBox::new(3..3)], &options);
    assert_eq!(one.lines.len(), 1);
    assert!(one.lines[0].boxes.is_empty());
    assert!(laid("", &[InlineBox::new(0..0)], &options).lines.is_empty());
}

/// No line breaks between an empty box and its neighbours: the boundary of a
/// box is no break opportunity (CSS Text 3 §5.1). Lines as in Chrome.
#[test]
fn an_empty_box_stays_with_its_neighbours() {
    let of = |text: &str, at: usize, width: f32, wrap: OverflowWrap| {
        let options = LayoutOptions::new(20.0).width(width).overflow_wrap(wrap);
        let block = laid(text, &[empty(at)], &options);
        (contents(text, &block).join("|"), rects(&block))
    };
    let none: Vec<String> = vec![];
    let first = |rect: &str| vec![vec![rect.to_owned()], none.clone()];
    let normal = OverflowWrap::Normal;
    // `ab <i></i>bb` in 30 and 36 pixels: the break is after the box.
    for width in [30.0, 36.0] {
        let lines = ("ab |bb".to_owned(), first("0[18..28]"));
        let got = of("ab bb", 3, width, normal);
        assert_eq!((got.0.replace("ab|", "ab |"), got.1), lines);
    }
    // `ab<i></i> bb` in 30 and 24 pixels.
    for width in [30.0, 24.0] {
        assert_eq!(of("ab bb", 2, width, normal).1, first("0[18..28]"));
    }
    // `ab-<i></i>bb`
    assert_eq!(of("ab-bb", 3, 30.0, normal).1, first("0[26..36]"));
    // `ab<i></i>bb` with `overflow-wrap: anywhere`: the box moves down with
    // the letter before it.
    let (lines, boxes) = of("abbb", 2, 17.0, OverflowWrap::Anywhere);
    assert_eq!(lines, "a|b|bb");
    assert_eq!(
        boxes,
        [none.clone(), vec!["0[8..18]".to_owned()], none.clone()]
    );
    // `bb ab<i></i>` in 42 pixels: "bb ab" is 40 wide, and the box makes it
    // 50. The line must wrap at the space (§5); Chrome 159 lets it overflow.
    assert_eq!(of("bb ab", 5, 42.0, normal).0, "bb|ab");
}

/// `white-space: pre`: after a line feed, an empty box with edges has a line,
/// at the end of the text and alone in the block as well. As in Chrome.
#[test]
fn an_empty_box_after_a_line_break() {
    let options = LayoutOptions::new(20.0);
    let of = |text: &str, at| rects(&laid(text, &[empty(at)], &options));
    let none: Vec<String> = vec![];
    let own = vec!["0[0..10]".to_owned()];
    // `ab⏎<i></i>`, `ab⏎<i></i>b`, `ab⏎<i></i>⏎b` and `ab<i></i>⏎b`
    assert_eq!(of("ab\n", 3), [none.clone(), own.clone()]);
    assert_eq!(of("ab\nb", 3), [none.clone(), own.clone()]);
    assert_eq!(of("ab\n\nb", 3), [none.clone(), own.clone(), none.clone()]);
    assert_eq!(of("ab\nb", 2), [vec!["0[18..28]".to_owned()], none]);

    // `<i></i>` alone has the height of a line.
    let block = laid("", &[empty(0)], &options);
    assert_eq!(rects(&block), [own]);
    assert!(close(block.width, 10.0));
    let height = laid("a", &[], &options).height;
    assert!(close(block.height, height));

    // No room for that line: it is cut.
    let none_kept = options.clone().max_lines(0, "");
    assert!(laid("", &[empty(0)], &none_kept).truncated);
    assert!(!laid("", &[], &none_kept).truncated);

    // One line at a time: the next of the last is past the text.
    let base = Style::new(stack(), 20.0);
    let paragraph = Paragraph::new("", &base, &[], &[empty(0)], &options).unwrap();
    let line = paragraph.line(0, &LineOptions::new(5.0)).unwrap().unwrap();
    assert_eq!((line.line.range, line.next), (0..0, 1));
    assert!(paragraph.line(1, &LineOptions::new(5.0)).unwrap().is_none());
    assert!(paragraph.line(2, &LineOptions::new(5.0)).is_err());
    assert!(close(paragraph.min_content_width().unwrap(), 10.0));
    assert!(close(paragraph.max_content_width().unwrap(), 10.0));

    // `<b>ab⏎<i></i></b>`: the box around it goes on to its line.
    let boxes = [padded(0..3), empty(3).inside(0)];
    let block = laid("ab\n", &boxes, &options);
    assert_eq!(
        rects(&block),
        [vec!["0[0..23"], vec!["0 0..15]", "1[0..10]"]]
    );
}

/// An empty box is at the bidi level of the text after it. As in Chrome.
#[test]
fn an_empty_box_among_right_to_left_text() {
    let of = |text: &str, at: usize, rtl: bool| {
        let mut options = LayoutOptions::new(20.0);
        let direction = match rtl {
            true => otf_fonts_shape::Direction::RightToLeft,
            false => otf_fonts_shape::Direction::LeftToRight,
        };
        options.shape.direction = Some(direction);
        let block = laid(text, &[empty(at)], &options.width(100.0));
        let ends = block.lines[0].boxes[0].margin_box();
        (ends.start, ends.end)
    };
    for (text, at, rtl, from, to) in [
        ("אב", 4, false, 24.09, 34.09),
        ("אב", 0, false, 24.09, 34.09),
        ("אבג", 4, false, 7.48, 17.48),
        ("אבab", 4, false, 24.09, 34.09),
        ("abאב", 2, false, 42.09, 52.09),
        ("אבג", 4, true, 65.91, 75.91),
        ("ab", 2, true, 72.0, 82.0),
    ] {
        let got = of(text, at, rtl);
        assert!(close(got.0, from) && close(got.1, to), "{text}: {got:?}");
    }
}

// ----- Spaces at the end of a line: Text 3 §3, §4.1.3 and §8.2 -----

const ALL_WHITE_SPACE: [WhiteSpace; 6] = [
    WhiteSpace::Normal,
    WhiteSpace::PreLine,
    WhiteSpace::NoWrap,
    WhiteSpace::Pre,
    WhiteSpace::PreWrap,
    WhiteSpace::BreakSpaces,
];

/// `text` in 20 pixels with `white-space` and, for a width, `text-align:
/// right`.
fn spaced(text: &str, white_space: WhiteSpace, width: Option<f32>) -> Layout {
    let mut options = LayoutOptions::new(20.0)
        .white_space(white_space)
        .overflow_wrap(OverflowWrap::Normal)
        .align(Align::Right);
    options.width = width;
    laid(text, &[], &options)
}

/// Where the glyphs of each line are, to the pixel.
fn glyphs(block: &Layout) -> Vec<Vec<i32>> {
    block.lines.iter().map(glyphs_at).collect()
}

/// `<div style="width: max-content">ab  </div>` and `min-content`: spaces at
/// the end count in the first unless `white-space` removes them, and in the
/// second also unless they can hang (§8.2). Widths as in Chrome.
#[test]
fn spaces_at_the_end_count_in_content_widths() {
    let of = |text: &str, white_space| {
        let base = Style::new(stack(), 20.0);
        let spans = [Span::text(0..text.len(), base)];
        let options = LayoutOptions::new(20.0)
            .white_space(white_space)
            .overflow_wrap(OverflowWrap::Normal);
        let p = Paragraph::new(text, &base, &spans, &[], &options).unwrap();
        let widths = [p.min_content_width(), p.max_content_width()];
        widths.map(|w| w.unwrap().round() as i32)
    };
    for (white_space, max, min) in [
        (WhiteSpace::Normal, 18, 24),
        (WhiteSpace::PreLine, 18, 24),
        (WhiteSpace::Pre, 30, 60),
        (WhiteSpace::PreWrap, 30, 24),
        (WhiteSpace::BreakSpaces, 30, 30),
    ] {
        assert_eq!(of("ab  ", white_space)[1], max, "{white_space:?}");
        assert_eq!(of("ab  bbb ", white_space)[0], min, "{white_space:?}");
    }
    // Collapsed, as CSS has it for `nowrap`.
    assert_eq!(of("ab bbb ", WhiteSpace::NoWrap), [48, 48]);
}

/// `<div style="width: 50px; text-align: right">ab  </div>`: spaces that are
/// kept push the text away from the edge. Positions as in Chrome.
#[test]
fn kept_spaces_take_room_when_aligned() {
    use WhiteSpace::{BreakSpaces, NoWrap, Normal, Pre, PreLine, PreWrap};
    for white_space in [Normal, PreLine, NoWrap] {
        let block = spaced("ab  ", white_space, Some(50.0));
        assert_eq!(glyphs(&block), [[32, 42]], "{white_space:?}");
    }
    for white_space in [Pre, PreWrap, BreakSpaces] {
        let block = spaced("ab  ", white_space, Some(50.0));
        assert_eq!(glyphs(&block), [[20, 30, 38, 44]], "{white_space:?}");
        assert!(close(block.lines[0].width, 30.0));
        assert_eq!(block.lines[0].content, 0..4);
    }

    // `ab  bbbb ab  `: only under `pre-wrap` do they hang where a line wraps.
    let text = "ab  bbbb ab  ";
    let block = spaced(text, PreWrap, Some(50.0));
    assert_eq!(
        glyphs(&block),
        // There they start at the edge, and stick out.
        [
            vec![32, 42, 50, 56],
            vec![18, 26, 34, 42, 50],
            vec![20, 30, 38, 44]
        ]
    );
    let block = spaced(text, BreakSpaces, Some(50.0));
    assert_eq!(
        glyphs(&block),
        [
            vec![20, 30, 38, 44],
            vec![12, 20, 28, 36, 44],
            vec![20, 30, 38, 44]
        ]
    );
    // `pre` does not wrap, and starts at the left as it is too wide.
    let block = spaced(text, Pre, Some(50.0));
    assert_eq!(block.lines.len(), 1);
    assert_eq!(glyphs(&block)[0][..5], [0, 10, 18, 24, 30]);
    assert!(close(block.lines[0].width, 98.0));
}

/// `ab  ⏎b` in 26 pixels, room for one and a third of the spaces. Before a
/// forced break spaces hang under `pre-wrap` only by what does not fit, so the
/// line is full and not too wide. Positions as in Chrome.
#[test]
fn spaces_before_a_forced_break_hang_if_they_must() {
    let of = |white_space, width| spaced("ab  \nb", white_space, Some(width));
    let block = of(WhiteSpace::PreWrap, 26.0);
    assert_eq!(glyphs(&block), [vec![0, 10, 18, 24], vec![18]]);
    assert!(close(block.lines[0].width, 26.0));
    assert!(close(block.width, 26.0));
    let block = of(WhiteSpace::Pre, 26.0);
    assert_eq!(glyphs(&block), [vec![0, 10, 18, 24], vec![18]]);
    assert!(close(block.lines[0].width, 30.0));
    // In 10 pixels, none of them has room, and the text does not either.
    let block = of(WhiteSpace::PreWrap, 10.0);
    assert!(close(block.lines[0].width, 18.0));
    // With room for all, none hangs.
    let block = of(WhiteSpace::PreWrap, 40.0);
    assert_eq!(glyphs(&block)[0], [10, 20, 28, 34]);
}

/// `break-spaces`: a line can break after every space, also between two, but
/// not before a line feed. Lines as in Chrome.
#[test]
fn break_spaces_wraps_spaces() {
    let of = |text: &str, width, wrap| {
        let options = LayoutOptions::new(20.0)
            .white_space(WhiteSpace::BreakSpaces)
            .overflow_wrap(wrap)
            .width(width);
        contents(text, &laid(text, &[], &options)).join("|")
    };
    let (normal, anywhere) = (OverflowWrap::Normal, OverflowWrap::Anywhere);
    // The first space is not broken from the word, so it overflows.
    assert_eq!(of("ab  b", 18.0, normal), "ab | b");
    assert_eq!(of("ab  b", 18.0, anywhere), "ab|  |b");
    assert_eq!(of("ab  \nb", 24.0, normal), "ab | |b");
    assert_eq!(of("ab  \nb", 30.0, normal), "ab  |b");
    // After other space separators, not after a no-break space.
    assert_eq!(
        of("a\u{2003}\u{2003}a", 0.0, normal),
        "a\u{2003}|\u{2003}|a"
    );
    assert_eq!(of("a\u{a0}\u{a0}a", 0.0, normal), "a\u{a0}\u{a0}a");
}

/// `<pre dir=rtl style="width: 100px">אב  </pre>`: the spaces are at the left
/// of the text.
#[test]
fn kept_spaces_right_to_left() {
    let text = "אב  ";
    let of = |white_space, width| {
        let mut options = LayoutOptions::new(20.0).white_space(white_space);
        options.shape.direction = Some(otf_fonts_shape::Direction::RightToLeft);
        laid(text, &[], &options.width(width))
    };
    let x = |line: &Line, cluster: u32| {
        let mut glyphs = line.runs.iter().flat_map(|r| &r.glyphs);
        glyphs.find(|g| g.cluster == cluster).unwrap().x
    };
    let line = &of(WhiteSpace::Pre, 100.0).lines[0];
    assert!(close(x(line, 0), 87.34));
    assert!(x(line, 5) < x(line, 4) && x(line, 4) < x(line, 2));
    assert!(close(x(line, 5), line.x));
    // Hanging, they stick out at the left, and the text stays.
    let line = &of(WhiteSpace::PreWrap, 26.0).lines[0];
    assert!(close(x(line, 0), 26.0 - 12.66));
    assert!(close(line.x, 0.0) && close(line.width, 26.0));
    assert!(x(line, 5) < -1.0);
}

/// `white-space: pre-wrap; tab-size: 2`: a tab at the end is as wide as it is
/// there. Positions as in Chrome.
#[test]
fn a_kept_tab_is_as_wide_as_where_it_is() {
    let of = |white_space, width| {
        let mut options = LayoutOptions::new(20.0).white_space(white_space);
        options.tab_size = 2.0;
        options.width = width;
        laid("ab\t", &[], &options.align(Align::Right))
    };
    assert!(close(of(WhiteSpace::Pre, None).width, 24.0));
    for white_space in [WhiteSpace::Pre, WhiteSpace::PreWrap] {
        let block = of(white_space, Some(60.0));
        assert_eq!(glyphs(&block), [[36, 46, 54]]);
    }
    assert!(close(of(WhiteSpace::Normal, None).width, 18.0));
}

/// `<span style="padding-right: 5px">ab  </span>bbbb` under `pre-wrap`: the
/// padding is between the spaces and the edge of the line, so they do not
/// hang (§8.2), and without it they do.
#[test]
fn padding_after_spaces_keeps_them_from_hanging() {
    let text = "ab  bbbb";
    let of = |boxes: &[InlineBox]| {
        let options = LayoutOptions::new(20.0)
            .white_space(WhiteSpace::PreWrap)
            .overflow_wrap(OverflowWrap::Normal);
        laid(text, boxes, &options.width(35.0))
    };
    let edge = |margin, padding| InlineEdge::new(margin, 0.0, padding);
    let none = InlineEdge::default();
    let boxed = |end| [InlineBox::new(0..4).edges(none, end)];
    assert!(close(of(&boxed(none)).lines[0].width, 18.0));
    // A margin is not between them, as the line has no paint there.
    assert!(close(of(&boxed(edge(5.0, 0.0))).lines[0].width, 23.0));
    let kept = of(&boxed(edge(0.0, 5.0)));
    assert_eq!(kept.lines[0].content, 0..4);
    assert!(close(kept.lines[0].width, 35.0));
    // The same for a cloned box that goes on, and for one in the middle.
    let clone = InlineBox::new(0..8).edges(none, edge(0.0, 5.0));
    let clone = clone.decoration_break(DecorationBreak::Clone);
    assert_eq!(of(&[clone]).lines[0].content, 0..4);
    let empty = InlineBox::new(4..4).edges(none, edge(0.0, 5.0));
    assert_eq!(of(&[empty]).lines[0].content, 0..4);
}

/// `bb <b style="padding-right: 5px">ab </b>bb`: 40 pixels to the end of `ab`
/// and 45 to that of the padding. If only the padding does not fit, `ab` goes
/// to the next line: there is a soft wrap opportunity before it, which must be
/// used (§5), the padding is on the line, as a line ends at the box's margin
/// edge (§5.1), and nothing hangs that has padding after it (§8.2).
///
/// Chrome differs in the first case and lets the padding overflow. With the
/// space after the box, or the box at the end, it has these lines too.
#[test]
fn padding_that_does_not_fit_takes_its_word_along() {
    let pad = InlineEdge::new(0.0, 0.0, 5.0);
    let lines = |text: &str, end: usize, width: f32| {
        let of_box = InlineBox::new(3..end).edges(InlineEdge::default(), pad);
        let block = laid(text, &[of_box], &options_at(width));
        contents(text, &block).join("|")
    };
    for (text, end, narrow, wide) in [
        ("bb ab bb", 6, "bb|ab|bb", "bb ab|bb"),
        ("bb ab bb", 5, "bb|ab|bb", "bb ab|bb"),
        ("bb ab", 5, "bb|ab", "bb ab"),
    ] {
        for width in [40.0, 42.0, 44.9] {
            assert_eq!(lines(text, end, width), narrow, "{text:?} {end} {width}");
        }
        assert_eq!(lines(text, end, 45.0), wide, "{text:?} {end}");
    }
    // Without an earlier place to wrap, the padding does overflow.
    let of_box = InlineBox::new(0..3).edges(InlineEdge::default(), pad);
    let block = laid("ab bb", &[of_box], &options_at(20.0));
    assert_eq!(contents("ab bb", &block), ["ab", "bb"]);
    assert!(close(block.lines[0].width, 23.0), "{:?}", block.lines[0]);
}

/// A box around spaces that are kept has its edges at them:
/// `<span style="padding: 0 5px">ab  </span>b` with `break-spaces`.
#[test]
fn a_box_ends_after_its_kept_spaces() {
    let options = LayoutOptions::new(20.0)
        .white_space(WhiteSpace::BreakSpaces)
        .overflow_wrap(OverflowWrap::Normal);
    let block = laid("ab  b", &[padded(0..4)], &options.width(29.0));
    assert_eq!(contents("ab  b", &block), ["ab ", " b"]);
    assert_eq!(rects(&block), [["0[0..29"], ["0 0..11]"]]);
}

/// A line that is cut has its ellipsis after the text, without the spaces
/// before it, whatever `white-space` does with those at the end.
#[test]
fn an_ellipsis_replaces_spaces_at_the_end() {
    let text = "ab  bbbb";
    for white_space in ALL_WHITE_SPACE {
        let mut options = LayoutOptions::new(20.0)
            .white_space(white_space)
            .max_lines(1, "x")
            .width(45.0);
        options.overflow_wrap = OverflowWrap::Normal;
        let block = laid(text, &[], &options);
        assert!(block.truncated && block.lines[0].ellipsis);
        assert!(block.lines[0].width <= 45.0, "{white_space:?}");
        let cut = &text[block.lines[0].content.clone()];
        assert!(!cut.ends_with(' '), "{white_space:?}: {cut:?}");
        // Without one, the spaces are as on any line.
        options.ellipsis = None;
        options.width = Some(30.0);
        let block = laid(text, &[], &options);
        assert!(block.truncated && !block.lines[0].ellipsis);
    }
}

// ----- Settings that differ inside a paragraph: Text 3 §3, §5 and §7.1 -----

/// `text` with `style` on the text in `range`, in `overflow-wrap: normal`
/// unless `options` or the style say otherwise.
fn with_span(
    text: &str,
    range: core::ops::Range<usize>,
    style: impl Fn(Style<'static>) -> Style<'static>,
    boxes: &[InlineBox],
    options: &LayoutOptions,
) -> Layout {
    let base = Style::new(stack(), 20.0);
    let mut spans = vec![
        Span::text(0..range.start, base),
        Span::text(range.clone(), style(base)),
        Span::text(range.end..text.len(), base),
    ];
    spans.retain(|s| !s.range.is_empty());
    layout_spans(text, &base, &spans, boxes, options).unwrap()
}

fn options_at(width: f32) -> LayoutOptions {
    LayoutOptions::new(20.0)
        .overflow_wrap(OverflowWrap::Normal)
        .width(width)
}

/// `<span style="white-space: nowrap">` in a paragraph that wraps, and
/// `normal` in one that does not. After a space, that of the space decides
/// (§5.1). Lines as in Chrome.
#[test]
fn a_space_wraps_by_the_span_it_is_in() {
    use WhiteSpace::{NoWrap, Normal};
    let of = |text: &str, range, inner, outer, width| {
        let options = options_at(width).white_space(outer);
        let block = with_span(text, range, |s| s.white_space(inner), &[], &options);
        contents(text, &block).join("|")
    };
    // `<b>ab ab</b> ab`
    assert_eq!(of("ab ab ab", 0..5, NoWrap, Normal, 40.0), "ab ab|ab");
    // `<b>ab </b>ab ab`: the first space is inside.
    assert_eq!(of("ab ab ab", 0..3, NoWrap, Normal, 40.0), "ab ab|ab");
    assert_eq!(of("ab ab", 0..3, NoWrap, Normal, 20.0), "ab ab");
    // `<b>ab</b> ab`: outside.
    assert_eq!(of("ab ab", 0..2, NoWrap, Normal, 20.0), "ab|ab");
    // `ab<b> ab</b>` and `<b>ab </b>ab` in a paragraph that does not wrap.
    assert_eq!(of("ab ab", 2..5, Normal, NoWrap, 20.0), "ab|ab");
    assert_eq!(of("ab ab", 0..3, Normal, NoWrap, 20.0), "ab|ab");
}

/// `ab-` and `ab` in different elements, in 30 pixels: the `white-space` of
/// the nearest element that holds both decides (§5.1).
#[test]
fn between_spans_the_element_around_both_decides() {
    use WhiteSpace::{NoWrap, Normal};
    let text = "ab-ab";
    let lines = |ws: [WhiteSpace; 2], boxes: &[InlineBox], outer| {
        let base = Style::new(stack(), 20.0);
        let spans = [
            Span::text(0..3, base.white_space(ws[0])),
            Span::text(3..5, base.white_space(ws[1])),
        ];
        let options = options_at(30.0).white_space(outer);
        let block = layout_spans(text, &base, &spans, boxes, &options);
        block.unwrap().lines.len()
    };
    let boxed = |range, white_space| InlineBox::new(range).white_space(white_space);
    // `<b nowrap>ab-</b>ab` and `ab-<b nowrap>ab</b>`: the paragraph wraps, as
    // in Chrome.
    assert_eq!(lines([NoWrap, Normal], &[], Normal), 2);
    assert_eq!(lines([Normal, NoWrap], &[], Normal), 2);
    // `<b nowrap>ab-ab</b>`, in two spans for another reason.
    assert_eq!(lines([NoWrap, NoWrap], &[], Normal), 1);
    // `<b nowrap>ab-</b><b nowrap>ab</b>`: two elements, as in Chrome.
    let siblings = [boxed(0..3, NoWrap), boxed(3..5, NoWrap)];
    assert_eq!(lines([NoWrap, NoWrap], &siblings, Normal), 2);
    assert_eq!(lines([NoWrap, NoWrap], &siblings[..1], Normal), 2);
    // `<a nowrap>ab-<b normal>ab</b></a>`: `a` holds both.
    let nested = [boxed(0..5, NoWrap), boxed(3..5, Normal)];
    assert_eq!(lines([NoWrap, Normal], &nested, Normal), 1);
    assert_eq!(lines([NoWrap, Normal], &nested[..1], Normal), 1);
    // `<b normal>ab-</b>ab` where the paragraph does not wrap. Chrome 159
    // wraps here, against §5.1.
    assert_eq!(lines([Normal, NoWrap], &[], NoWrap), 1);
    let one = [boxed(0..3, Normal)];
    assert_eq!(lines([Normal, NoWrap], &one, NoWrap), 1);
}

/// A box that says its `white-space` decides beside an inline object, whose
/// own is the paragraph's: `<b nowrap>ab<img></b>`.
#[test]
fn a_box_decides_beside_an_object() {
    let text = "ab\u{fffc}";
    let of = |boxes: &[InlineBox]| {
        let base = Style::new(stack(), 20.0);
        let spans = [
            Span::text(0..2, base.white_space(WhiteSpace::NoWrap)),
            Span::atom(2..5, otf_fonts_layout::Atom::new(20.0, 10.0, 0.0)),
        ];
        let block = layout_spans(text, &base, &spans, boxes, &options_at(30.0));
        block.unwrap().lines.len()
    };
    assert_eq!(of(&[]), 2);
    let around = InlineBox::new(0..5).white_space(WhiteSpace::NoWrap);
    assert_eq!(of(&[around]), 1);
}

/// `bb <span>ab  </span>` in 60 pixels, right-aligned: the spaces at the end
/// go by the span they are in. Positions as in Chrome.
#[test]
fn spaces_at_the_end_go_by_their_span() {
    use WhiteSpace::{BreakSpaces, NoWrap, Normal, Pre, PreWrap};
    for white_space in [Normal, NoWrap, Pre, PreWrap, BreakSpaces] {
        let options = options_at(60.0).align(Align::Right);
        let style = |s: Style<'static>| s.white_space(white_space);
        let block = with_span("bb ab  ", 3..7, style, &[], &options);
        let want = match white_space {
            Normal | NoWrap => vec![20, 28, 36, 42, 52],
            _ => vec![8, 16, 24, 30, 40, 48, 54],
        };
        assert_eq!(glyphs(&block), [want], "{white_space:?}");
    }
}

/// `word-break` and `overflow-wrap` of a span. CSS leaves open which side
/// decides at its ends (§5.1); in Chrome it is the text before, as here.
/// Lines as in Chrome.
#[test]
fn words_break_by_the_span_they_are_in() {
    let lines = |text: &str, block: Layout| contents(text, &block).join("|");
    let all = |s: Style<'static>| s.word_break(WordBreak::BreakAll);
    let of = |range, width| {
        let block = with_span("aaaa", range, all, &[], &options_at(width));
        lines("aaaa", block)
    };
    // `<b style="word-break: break-all">aa</b>aa`, `aa<b>aa</b>`
    assert_eq!(of(0..2, 19.0), "a|a|aa");
    assert_eq!(of(2..4, 19.0), "aaa|a");
    assert_eq!(of(0..4, 19.0), "a|a|a|a");
    // The other way around: `normal` in a paragraph of `break-all`.
    let normal = |s: Style<'static>| s.word_break(WordBreak::Normal);
    let options = options_at(21.0).word_break(WordBreak::BreakAll);
    let block = with_span("aaaa", 0..4, normal, &[], &options);
    assert_eq!(lines("aaaa", block), "aaaa");

    for wrap in [OverflowWrap::Anywhere, OverflowWrap::BreakWord] {
        let of = |text: &str, range, width| {
            let style = |s: Style<'static>| s.overflow_wrap(wrap);
            lines(text, with_span(text, range, style, &[], &options_at(width)))
        };
        assert_eq!(of("aaaa", 0..2, 21.0), "aa|aa");
        assert_eq!(of("aaaa", 2..4, 21.0), "aaa|a");
        assert_eq!(of("aaaaaaaa", 4..8, 31.0), "aaaaa|aaa");
        assert_eq!(of("aaaaaaaa", 0..4, 31.0), "aaa|a|aaaa");
        // Not where the text does not wrap.
        let style = |s: Style<'static>| s.overflow_wrap(wrap).white_space(WhiteSpace::NoWrap);
        let block = with_span("aaaa", 0..4, style, &[], &options_at(21.0));
        assert_eq!(block.lines.len(), 1);
    }
    let normal = |s: Style<'static>| s.overflow_wrap(OverflowWrap::Normal);
    let options = options_at(21.0).overflow_wrap(OverflowWrap::Anywhere);
    let block = with_span("aaaa", 0..4, normal, &[], &options);
    assert_eq!(lines("aaaa", block), "aaaa");
}

/// `<div style="width: min-content">aa<b style="overflow-wrap:
/// anywhere">aaa</b>aa</div>`: 30 pixels in Chrome, and 70 with
/// `break-word`, whose breaks do not count (§5.5).
#[test]
fn the_smallest_width_goes_by_each_span() {
    let of = |style: &dyn Fn(Style<'static>) -> Style<'static>, text: &str, range| {
        let base = Style::new(stack(), 20.0);
        let core::ops::Range { start, end } = range;
        let mut spans = vec![
            Span::text(0..start, base),
            Span::text(start..end, style(base)),
            Span::text(end..text.len(), base),
        ];
        spans.retain(|s| !s.range.is_empty());
        let options = LayoutOptions::new(20.0).overflow_wrap(OverflowWrap::Normal);
        let p = Paragraph::new(text, &base, &spans, &[], &options).unwrap();
        p.min_content_width().unwrap()
    };
    let wrap = |w| move |s: Style<'static>| s.overflow_wrap(w);
    assert!(close(
        of(&wrap(OverflowWrap::Anywhere), "aaaaaaa", 2..5),
        30.0
    ));
    assert!(close(
        of(&wrap(OverflowWrap::BreakWord), "aaaaaaa", 2..5),
        70.0
    ));
    // `ab <b style="white-space: nowrap">ab ab</b> ab`
    let nowrap = |s: Style<'static>| s.white_space(WhiteSpace::NoWrap);
    assert!(close(of(&nowrap, "ab ab ab ab", 3..8), 42.0));
}

/// `word-spacing: 10px` (§7.1): after spaces and no-break spaces, in a tab
/// stop's spaces (§4.2), and by the span. Widths as in Chrome.
#[test]
fn word_spacing_widens_word_separators() {
    let options = LayoutOptions::new(20.0);
    let base = Style::new(stack(), 20.0).word_spacing(10.0);
    let of = |text: &str, options: &LayoutOptions| {
        let spans = [Span::text(0..text.len(), base)];
        layout_spans(text, &base, &spans, &[], options).unwrap()
    };
    let block = of("ab ab\u{a0}ab", &options);
    // Chrome has 86, as it takes the first font's space for the no-break space
    // that font lacks. It is Cantarell's here, 4.4 wide instead of 6.
    assert!(close(block.width, 84.4));
    assert_eq!(glyphs(&block), [[0, 10, 18, 34, 44, 52, 66, 76]]);
    // `ab<b> </b>ab`
    let spaced = |s: Style<'static>| s.word_spacing(10.0);
    let block = with_span("ab ab", 2..3, spaced, &[], &options);
    assert_eq!(glyphs(&block), [[0, 10, 18, 34, 44]]);
    // A space that is kept at the end has it too.
    let pre = options.clone().white_space(WhiteSpace::Pre);
    assert!(close(of("ab ", &pre).width, 34.0));
    // `tab-size: 2`: stops every two spaces, each with the word spacing.
    let mut tabs = pre.clone();
    tabs.tab_size = 2.0;
    assert_eq!(glyphs(&of("a\tb", &tabs)), [[0, 10, 32]]);
    // Lines have less room: "ab ab" is 52 wide.
    let lines = |width| of("ab ab", &options.clone().width(width)).lines.len();
    assert_eq!((lines(52.0), lines(51.0)), (1, 2));
}

/// None of these settings keeps spans from shaping together: `x<b>a</b>` is
/// one ligature-like pair in this font.
#[test]
fn wrapping_does_not_change_shaping() {
    let options = LayoutOptions::new(20.0);
    let ids = |b: &Layout| -> Vec<_> {
        let runs = b.lines[0].runs.iter();
        runs.flat_map(|r| &r.glyphs).map(|g| g.id).collect()
    };
    let plain = ids(&laid("xa", &[], &options));
    let style = |s: Style<'static>| {
        s.word_spacing(3.0)
            .white_space(WhiteSpace::Pre)
            .word_break(WordBreak::KeepAll)
            .overflow_wrap(OverflowWrap::Normal)
    };
    assert_eq!(ids(&with_span("xa", 1..2, style, &[], &options)), plain);
}

/// The base style's settings are the paragraph's, before the options'.
#[test]
fn the_base_style_sets_the_paragraph() {
    let text = "ab ab";
    let base = Style::new(stack(), 20.0).white_space(WhiteSpace::NoWrap);
    let plain = Style::new(stack(), 20.0);
    let of = |style| {
        let spans = [Span::text(0..5, style)];
        let block = layout_spans(text, &base, &spans, &[], &options_at(20.0));
        block.unwrap().lines.len()
    };
    assert_eq!(of(plain), 1);
    assert_eq!(of(plain.white_space(WhiteSpace::Normal)), 2);
}

// ----- Boxes at the spaces that end a line -----

/// The pieces of the boxes on each line, by the ends of their border boxes,
/// for `<div style="font: 16px Noto Sans; width: 200px">`.
fn border_boxes(text: &str, boxes: &[InlineBox], options: &LayoutOptions) -> Vec<Vec<(f32, f32)>> {
    let base = Style::new(noto(), 16.0);
    let spans = [Span::text(0..text.len(), base)];
    let block = layout_spans(text, &base, &spans, boxes, options).unwrap();
    let ends = |b: &otf_fonts_layout::BoxFragment| (b.border_box().start, b.border_box().end);
    let lines = block.lines.iter();
    lines.map(|l| l.boxes.iter().map(ends).collect()).collect()
}

fn assert_boxes(got: &[Vec<(f32, f32)>], want: &[&[(f32, f32)]], what: &str) {
    let same = |g: &Vec<(f32, f32)>, w: &&[(f32, f32)]| {
        let mut ends = g.iter().zip(*w);
        g.len() == w.len() && ends.all(|(g, w)| close(g.0, w.0) && close(g.1, w.1))
    };
    let ok = got.len() == want.len() && got.iter().zip(want).all(|(g, w)| same(g, w));
    assert!(ok, "{what}: {got:?}, not {want:?}");
}

/// `<b>some words that are </b>longer words` under `pre-wrap`, 200 pixels
/// wide: the space the line wraps at hangs, which means that it does not count
/// when the line is fitted and aligned (CSS Text 3 §8.2). It is still in its
/// box, which is 158.7 pixels wide with it. Positions as in Chrome.
#[test]
fn hanging_spaces_are_in_their_box() {
    let text = "some words that are longer words";
    let options = LayoutOptions::new(16.0).width(200.0);
    let hang = options.clone().white_space(WhiteSpace::PreWrap);
    let bold = InlineBox::new(0..20);
    for (align, ends) in [
        (Align::Left, (0.0, 158.734)),
        (Align::Right, (45.422, 204.156)),
        (Align::Center, (22.703, 181.438)),
        // The space is not widened, and the others fill the line without it.
        (Align::Justify, (0.0, 204.156)),
    ] {
        let got = border_boxes(
            text,
            std::slice::from_ref(&bold),
            &hang.clone().align(align),
        );
        assert_boxes(&got, &[&[ends], &[]], &format!("{align:?}"));
    }
    // Spaces that are removed are in no box.
    let right = |o: &LayoutOptions| o.clone().align(Align::Right);
    let got = border_boxes(text, std::slice::from_ref(&bold), &right(&options));
    assert_boxes(&got, &[&[(45.438, 200.0)], &[]], "normal");

    // `<b>some <i>that are </i></b>`: in both boxes.
    let nested = [bold.clone(), InlineBox::new(11..20)];
    let got = border_boxes(text, &nested, &right(&hang));
    let (outer, inner) = ((45.422, 204.156), (90.906 + 50.219, 204.156));
    assert!(close(got[0][0].0, outer.0) && close(got[0][0].1, outer.1));
    assert!(close(got[0][1].1, inner.1), "{got:?}");

    // A margin after the space is on the line, and the space still hangs.
    let margin = InlineEdge::new(5.0, 0.0, 0.0);
    let spaced = bold.clone().edges(InlineEdge::default(), margin);
    let got = border_boxes(text, &[spaced], &right(&hang));
    assert_boxes(&got, &[&[(40.422, 199.156)], &[]], "margin");

    // Three spaces.
    let more = "some words that are   longer words";
    let got = border_boxes(more, &[InlineBox::new(0..22)], &right(&hang));
    assert_boxes(&got, &[&[(45.422, 212.469)], &[]], "three");

    // `direction: rtl`: they hang on the left.
    let mut rtl = hang.clone();
    rtl.shape.direction = Some(otf_fonts_shape::Direction::RightToLeft);
    let got = border_boxes(text, &[bold], &rtl);
    assert_boxes(&got, &[&[(41.266, 200.0)], &[]], "right to left");
}

/// `some words that are<b style="padding: 0 5px"> longerwords</b>`: the box
/// starts with the space the line wraps at, so it starts on that line, with
/// its start edge there. A break is after the space (CSS Text 3 §5.1) and the
/// space is removed or hangs only then (§4.1.2), which suggests it. Positions
/// as in Chrome.
#[test]
fn a_box_starts_at_the_space_a_line_wraps_at() {
    let text = "some words that are longerwords";
    let options = LayoutOptions::new(16.0).width(200.0);
    let right = options.clone().align(Align::Right);
    let hang = right.clone().white_space(WhiteSpace::PreWrap);
    let mut rtl = options.clone();
    rtl.shape.direction = Some(otf_fonts_shape::Direction::RightToLeft);
    let center = options.clone().align(Align::Center);
    let side = InlineEdge::new(0.0, 0.0, 5.0);
    let bold = InlineBox::new(19..31).edges(side, side);
    let clone = bold.clone().decoration_break(DecorationBreak::Clone);
    for (what, of_box, options, first, second) in [
        ("left", &bold, &options, (154.563, 159.563), (0.0, 100.219)),
        ("right", &bold, &right, (195.0, 200.0), (99.781, 200.0)),
        (
            "center",
            &bold,
            &center,
            (174.781, 179.781),
            (49.891, 150.109),
        ),
        ("pre-wrap", &bold, &hang, (195.0, 204.172), (99.781, 200.0)),
        ("clone", &clone, &right, (190.0, 200.0), (94.781, 200.0)),
        ("rtl", &bold, &rtl, (40.438, 45.438), (99.781, 200.0)),
    ] {
        let got = border_boxes(text, std::slice::from_ref(of_box), options);
        assert_boxes(&got, &[&[first], &[second]], what);
    }
    // `<b><i> longer</i>words</b>`, both with the padding.
    let nested = [bold.clone(), InlineBox::new(19..26).edges(side, side)];
    let got = border_boxes(text, &nested, &right);
    let first = [(190.0, 200.0), (195.0, 200.0)];
    let second = [(94.766, 200.0), (94.766, 148.938)];
    assert_boxes(&got, &[&first, &second], "nested");
    // Without edges it is there too, without any width.
    let got = border_boxes(text, &[InlineBox::new(19..31)], &right);
    assert_boxes(&got, &[&[(200.0, 200.0)], &[(104.781, 200.0)]], "bare");

    // The edge takes room: without enough for it, `are` goes down as well.
    for width in [155.0, 158.0] {
        let got = border_boxes(
            text,
            std::slice::from_ref(&bold),
            &options.clone().width(width),
        );
        assert_boxes(&got, &[&[], &[(24.297, 133.688)]], "narrow");
    }
    let got = border_boxes(
        text,
        std::slice::from_ref(&bold),
        &options.clone().width(160.0),
    );
    assert_boxes(&got, &[&[(154.563, 159.563)], &[(0.0, 100.219)]], "wide");

    // Cut before the space, the box is not on the line.
    let cut = border_boxes(text, &[bold], &options.clone().max_lines(1, "…"));
    assert_boxes(&cut, &[&[]], "ellipsis");
}

/// `ab <span style="padding-left: 5px"> bbbb</span>` under `pre-wrap`: the
/// first space has padding between it and the edge of the line, so it does not
/// hang (§8.2). The second has none. Chrome lets both hang.
#[test]
fn padding_before_the_last_space_keeps_the_others() {
    let text = "ab  bbbb";
    let options = options_at(35.0).white_space(WhiteSpace::PreWrap);
    let left = InlineEdge::new(0.0, 0.0, 5.0);
    let of_box = InlineBox::new(3..8).edges(left, InlineEdge::default());
    let block = laid(text, &[of_box], &options);
    assert_eq!(contents(text, &block), ["ab  ", "bbbb"]);
    assert!(close(block.lines[0].width, 18.0 + 6.0 + 5.0));
    assert_eq!(rects(&block), [["0[24..35"], ["0 0..32]"]]);
    // If the line wraps before the box, nothing is after the space.
    let of_box = InlineBox::new(3..7).edges(left, InlineEdge::default());
    let block = laid("ab bbbb", &[of_box], &options);
    assert!(close(block.lines[0].width, 18.0));
}

/// `<b>word&nbsp;</b>`: a no-break space is not white space in CSS (CSS Text 3
/// §4), so it is neither removed nor hangs at the end of a line, whatever
/// `white-space` is (§4.1.3). 42.5 pixels as in Chrome, and not 38.4.
#[test]
fn a_no_break_space_at_the_end_keeps_its_width() {
    use WhiteSpace::{BreakSpaces, NoWrap, Normal, Pre, PreLine, PreWrap};
    let right = |white_space, width| {
        LayoutOptions::new(16.0)
            .width(width)
            .align(Align::Right)
            .white_space(white_space)
    };
    let boxed = |text: &str, options: &LayoutOptions| {
        border_boxes(text, &[InlineBox::new(0..text.len())], options)
    };
    let max = |text: &str, white_space| {
        let base = Style::new(noto(), 16.0);
        let spans = [Span::text(0..text.len(), base)];
        let options = LayoutOptions::new(16.0).white_space(white_space);
        let paragraph = Paragraph::new(text, &base, &spans, &[], &options).unwrap();
        paragraph.max_content_width().unwrap()
    };
    for white_space in [Normal, PreLine, NoWrap, Pre, PreWrap, BreakSpaces] {
        let options = right(white_space, 200.0);
        let what = format!("{white_space:?}");
        for (text, from, width) in [
            ("word\u{a0}", 157.453, 42.547),
            ("word\u{a0}\u{a0}", 153.281, 46.719),
            // The space before it is not at the end of the line.
            ("word \u{a0}", 153.281, 46.719),
        ] {
            assert_boxes(&boxed(text, &options), &[&[(from, 200.0)]], &what);
            assert!(close(max(text, white_space), width), "{what} {text:?}");
        }
        // Before a hard break.
        let got = border_boxes("word\u{a0}\nx", &[InlineBox::new(0..6)], &options);
        assert_boxes(&got, &[&[(157.453, 200.0)], &[]], &what);
    }
    // A space after it is as any other.
    let got = boxed("word\u{a0} ", &right(Normal, 200.0));
    assert_boxes(&got, &[&[(157.453, 200.0)]], "space after");
    let got = boxed("word\u{a0} word", &right(Normal, 50.0));
    assert_boxes(&got, &[&[(7.453, 50.0)], &[(11.609, 50.0)]], "wraps");
    let got = boxed("word\u{a0} word", &right(PreWrap, 50.0));
    assert_boxes(&got, &[&[(7.453, 54.172)], &[(11.609, 50.0)]], "hangs");
}

/// `<span style="padding-right: 27px">I word </span>x` in 60 pixels: the case
/// of `padding_that_does_not_fit_takes_its_word_along`, as browsers meet it.
/// `I word` is 48 pixels wide and does not fit with the padding after its
/// space, so `word` goes down (§5, §8.2): three lines, and two in Chrome. With
/// the space after the box Chrome has these three as well.
#[test]
fn padding_after_a_space_takes_the_word_along() {
    let text = "I word x";
    let end = InlineEdge::new(0.0, 0.0, 27.0);
    let options = LayoutOptions::new(16.0).overflow_wrap(OverflowWrap::Normal);
    for range in [0..7, 0..6] {
        let of_box = [InlineBox::new(range).edges(InlineEdge::default(), end)];
        let got = border_boxes(text, &of_box, &options.clone().width(60.0));
        assert_boxes(&got, &[&[(0.0, 5.438)], &[(0.0, 65.391)], &[]], "60");
        let got = border_boxes(text, &of_box, &options.clone().width(75.0));
        assert_boxes(&got, &[&[(0.0, 74.969)], &[]], "75");
    }
}

/// `AV. a<span> word I<br></span>` with `direction: rtl`: the break is at the
/// paragraph's level (UAX #9, L1; CSS Writing Modes §2.4), so it is at the left
/// end of the line, and the box has a piece there, with its end edge.
#[test]
fn a_break_in_a_box_is_at_the_end_of_a_right_to_left_line() {
    let rtl = |text: &str, boxes: &[InlineBox]| {
        let mut options = LayoutOptions::new(16.0).width(200.0);
        options.shape.direction = Some(Direction::RightToLeft);
        border_boxes(text, boxes, &options)
    };
    let edge = |padding| InlineEdge::new(0.0, 0.0, padding);
    let padded = |range, by| InlineBox::new(range).edges(edge(by), edge(by));

    let text = "AV. a word I\nx";
    let got = rtl(text, &[padded(5..13, 0.0)]);
    assert_boxes(&got, &[&[(112.05, 112.05), (147.86, 200.0)], &[]], "bare");
    let got = rtl(text, &[padded(5..13, 5.0)]);
    assert_boxes(&got, &[&[(102.05, 107.05), (142.86, 200.0)], &[]], "padded");
    // It goes on after the break.
    let got = rtl(text, &[padded(5..14, 0.0)]);
    let second = (191.53, 200.0);
    assert_boxes(
        &got,
        &[&[(112.05, 112.05), (147.86, 200.0)], &[second]],
        "on",
    );
    let clone = padded(5..14, 5.0).decoration_break(DecorationBreak::Clone);
    let got = rtl(text, &[clone]);
    let first = [(102.05, 107.05), (142.86, 200.0)];
    assert_boxes(&got, &[&first, &[(181.53, 200.0)]], "clone");
    // The break is not in the box.
    let got = rtl(text, &[padded(5..12, 0.0)]);
    assert_boxes(&got, &[&[(147.86, 200.0)], &[]], "before the break");
    // Text in the paragraph's direction ends where the break is.
    let hebrew = "\u{5d0}\u{5d1}\nx";
    let with = rtl(hebrew, &[padded(0..5, 5.0)]);
    assert_eq!(with, rtl(hebrew, &[padded(0..4, 5.0)]));
    assert_eq!(with[0].len(), 1);
    // And in a left-to-right paragraph it is at the right, by the padding.
    let mut options = LayoutOptions::new(16.0).width(200.0);
    options.shape.direction = Some(Direction::LeftToRight);
    let with = border_boxes(hebrew, &[padded(0..5, 5.0)], &options);
    let without = border_boxes(hebrew, &[padded(0..4, 5.0)], &options);
    assert_eq!((&with, with[0].len()), (&without, 1));
}

/// Of boxes in each other, all that hold the break are at the end of the line,
/// the inner one in the outer one.
#[test]
fn a_break_in_nested_boxes_of_a_right_to_left_line() {
    let edge = |padding| InlineEdge::new(0.0, 0.0, padding);
    let outer = InlineBox::new(0..6).edges(edge(5.0), edge(5.0));
    let inner = InlineBox::new(3..6).edges(edge(3.0), edge(3.0));
    let mut options = LayoutOptions::new(16.0).width(200.0);
    options.shape.direction = Some(Direction::RightToLeft);
    let boxes = [outer, inner];
    let base = Style::new(noto(), 16.0);
    let spans = [Span::text(0..7, base)];
    let block = layout_spans("ab cd\nx", &base, &spans, &boxes, &options).unwrap();
    let got: Vec<(usize, f32, f32)> = (block.lines[0].boxes.iter())
        .map(|b| (b.index, b.x, b.x + b.width))
        .collect();
    let want = [(0, 143.48, 200.0), (1, 148.48, 151.48), (1, 174.47, 195.0)];
    assert_eq!(got.len(), want.len(), "{got:?}");
    for (got, want) in got.iter().zip(want) {
        assert!(
            got.0 == want.0 && close(got.1, want.1) && close(got.2, want.2),
            "{got:?}"
        );
    }
}

/// `word<span style="padding-left: 19px"> word</span>`: where the edge has no
/// room after the word, the line ends before the box, and the box is on the
/// next line whole, without the space it starts with. CSS Text 3 §5.1 allows a
/// break there and at no better place, and Chrome has the same.
#[test]
fn a_box_whose_start_edge_does_not_fit_starts_on_the_next_line() {
    let edge = |width| InlineEdge::new(0.0, 0.0, width);
    let none = InlineEdge::default();
    let of_box = InlineBox::new(4..9).edges(edge(19.0), none);
    let normal = |width| {
        let options = LayoutOptions::new(16.0).width(width);
        options.overflow_wrap(OverflowWrap::Normal)
    };
    let lay = |b: &InlineBox, options: &LayoutOptions| {
        border_boxes("word word", std::slice::from_ref(b), options)
    };
    let moved: [&[(f32, f32)]; 2] = [&[], &[(0.0, 57.39)]];
    for width in [39.0, 50.0, 57.3] {
        assert_boxes(&lay(&of_box, &normal(width)), &moved, "moves");
        // Rather than break the word.
        let anywhere = LayoutOptions::new(16.0).width(width);
        let got = lay(&of_box, &anywhere);
        assert!(got[0].is_empty() && !got[1].is_empty(), "{got:?}");
    }
    // It fits, or the word does not fit without it either.
    for width in [58.0, 38.0] {
        let want: [&[(f32, f32)]; 2] = [&[(38.39, 57.39)], &[(0.0, 38.39)]];
        assert_boxes(&lay(&of_box, &normal(width)), &want, "stays");
    }
    let clone = of_box.clone().edges(edge(19.0), edge(19.0));
    let clone = clone.decoration_break(DecorationBreak::Clone);
    let got = lay(&clone, &normal(50.0));
    assert_boxes(&got, &[&[], &[(0.0, 76.39)]], "clone");
    // Kept spaces are on the first line.
    let got = lay(&of_box, &normal(50.0).white_space(WhiteSpace::PreWrap));
    assert!(!got[0].is_empty());
    // A box of only the space stays by the word.
    let only = InlineBox::new(4..5).edges(edge(19.0), none);
    let got = lay(&only, &normal(50.0));
    assert_boxes(&got, &[&[(38.39, 57.39)], &[]], "only a space");
    // Boxes in each other move together.
    let inner = InlineBox::new(4..9).edges(edge(10.0), none);
    let outer = InlineBox::new(4..9).edges(edge(9.0), none);
    let got = border_boxes("word word", &[outer, inner], &normal(50.0));
    assert_boxes(&got, &[&[], &[(0.0, 57.39), (9.0, 57.39)]], "nested");
    // An earlier place to wrap comes first.
    let later = InlineBox::new(6..11).edges(edge(19.0), none);
    let got = border_boxes("a word word", std::slice::from_ref(&later), &normal(63.0));
    let want: [&[(f32, f32)]; 3] = [&[], &[(38.39, 57.39)], &[(0.0, 38.39)]];
    assert_boxes(&got, &want, "earlier");
    let got = border_boxes("a word word", &[later], &normal(51.0));
    assert_boxes(&got, &[&[], &[], &[(0.0, 57.39)]], "earlier, narrow");
}

/// What the lines around such a box say of the text, one line at a time.
#[test]
fn the_line_of_a_moved_box_starts_after_its_space() {
    let text = "word word";
    let base = Style::new(noto(), 16.0);
    let spans = [Span::text(0..9, base)];
    let edge = InlineEdge::new(0.0, 0.0, 19.0);
    let boxes = [InlineBox::new(4..9).edges(edge, InlineEdge::default())];
    let options = LayoutOptions::new(16.0)
        .align(Align::Right)
        .overflow_wrap(OverflowWrap::Normal);
    let paragraph = Paragraph::new(text, &base, &spans, &boxes, &options).unwrap();
    let line = |at, width| {
        let laid = paragraph.line(at, &LineOptions::new(width)).unwrap();
        laid.unwrap()
    };
    let first = line(0, 50.0);
    assert_eq!((first.next, first.line.content.clone()), (4, 0..4));
    assert!(close(first.line.x, 11.61), "{}", first.line.x);
    let second = line(4, 60.0);
    assert_eq!((second.next, second.line.range.clone()), (9, 4..9));
    assert_eq!(second.line.content, 5..9);
    assert!(close(second.line.width, 57.39));
    // The same place at another width has more of the line before.
    assert_eq!(line(0, 60.0).next, 5);
    // The widest that cannot wrap has the word and the edge, as in Chrome.
    assert!(close(paragraph.min_content_width().unwrap(), 57.39));

    // Cut on the line of the box.
    let text = "word word word";
    let spans = [Span::text(0..14, base)];
    let mut options = options;
    options.ellipsis = Some("\u{2026}".to_owned());
    let paragraph = Paragraph::new(text, &base, &spans, &boxes, &options).unwrap();
    let options = LineOptions::new(50.0).last(true);
    let cut = paragraph.line(4, &options).unwrap().unwrap().line;
    assert!(cut.ellipsis && cut.width <= 50.0, "{}", cut.width);
    assert!(cut.content.start == 5 && cut.content.end > 5);
}

/// Where the glyphs of `text` are, in text order, with objects as wide as
/// `atoms`, and where the objects are.
fn with_objects(text: &str, atoms: &[f32], options: &LayoutOptions) -> Vec<(Vec<f32>, Vec<f32>)> {
    let base = Style::new(noto(), 16.0);
    let (mut spans, mut at) = (Vec::new(), 0);
    for (part, i) in text.split_inclusive('\u{fffc}').zip(0..) {
        let end = at + part.len();
        let letters = part.trim_end_matches('\u{fffc}').len();
        if letters > 0 {
            spans.push(Span::text(at..at + letters, base));
        }
        if letters < part.len() {
            spans.push(Span::atom(at + letters..end, Atom::new(atoms[i], 5.0, 0.0)));
        }
        at = end;
    }
    let block = layout_spans(text, &base, &spans, &[], options).unwrap();
    let on = |l: &Line| {
        let mut glyphs: Vec<(u32, f32)> = (l.runs.iter().flat_map(|r| &r.glyphs))
            .map(|g| (g.cluster, g.x))
            .collect();
        glyphs.sort_by_key(|g| g.0);
        let glyphs = glyphs.into_iter().map(|g| g.1).collect();
        (glyphs, l.atoms.iter().map(|a| a.x).collect())
    };
    block.lines.iter().map(on).collect()
}

fn assert_objects(got: &[(Vec<f32>, Vec<f32>)], want: &[(&[f32], &[f32])], what: &str) {
    let near =
        |a: &[f32], b: &[f32]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| close(*a, *b));
    let same = got.len() == want.len()
        && (got.iter().zip(want)).all(|(a, b)| near(&a.0, b.0) && near(&a.1, b.1));
    assert!(same, "{what}: {got:?}, not {want:?}");
}

/// `ab<img style="width: 10px; margin-left: -30px">cd`: margins can make an
/// object less wide than nothing (CSS 2.1 §8.3), and what follows goes over
/// what comes before. An object's `x` is that of its margin box.
#[test]
fn an_object_of_negative_width_pulls_what_follows_back() {
    let options = LayoutOptions::new(16.0);
    let text = "ab\u{fffc}cd";
    let line: (&[f32], &[f32]) = (&[0.0, 8.97, -1.17, 6.5], &[18.83]);
    for width in [50.0, 200.0] {
        let got = with_objects(text, &[-20.0], &options.clone().width(width));
        assert_objects(&got, &[line], "in text");
    }
    // As wide as the text less the object.
    let right = options.clone().width(200.0).align(Align::Right);
    let got = with_objects(text, &[-20.0], &right);
    let line: (&[f32], &[f32]) = (&[183.64, 192.61, 182.47, 190.14], &[202.47]);
    assert_objects(&got, &[line], "right");
    // First on the line, whose width is less than nothing.
    let got = with_objects("\u{fffc}cd", &[-20.0], &right);
    assert_objects(&got, &[(&[182.47, 190.14], &[202.47])], "first");
    // Justified, only the space grows.
    let justify = options.clone().width(80.0).align(Align::Justify);
    let justify = justify.overflow_wrap(OverflowWrap::Normal);
    let got = with_objects("word \u{fffc}word word word", &[-20.0], &justify);
    assert_eq!(got.len(), 3);
    assert!(close(got[0].1[0], 61.61), "{:?}", got[0]);
    // A block of only that is as wide as nothing.
    let base = Style::new(noto(), 16.0);
    let spans = [Span::atom(0..3, Atom::new(-20.0, 5.0, 0.0))];
    let block = layout_spans("\u{fffc}", &base, &spans, &[], &options).unwrap();
    assert_eq!((block.lines[0].width, block.width), (-20.0, 0.0));
}

/// `words <b style="margin-left: -30px">I</b>` in 30 pixels: `words` is too
/// wide, but the line with all of it is not, so there is nothing to wrap (CSS
/// Text 3 §5). Chrome has one line as well.
#[test]
fn a_negative_margin_after_a_wide_word_brings_the_line_back() {
    let pulled = |margin| {
        let start = InlineEdge::new(margin, 0.0, 0.0);
        [InlineBox::new(6..7).edges(start, InlineEdge::default())]
    };
    let normal = |width| {
        let options = LayoutOptions::new(16.0).width(width);
        options.overflow_wrap(OverflowWrap::Normal)
    };
    for width in [30.0, 40.0] {
        let got = border_boxes("words I", &pulled(-30.0), &normal(width));
        // The space is there now, unlike at the end of a line.
        assert_boxes(&got, &[&[(20.22, 25.66)]], "back");
    }
    let right = normal(30.0).align(Align::Right);
    let got = border_boxes("words I", &pulled(-30.0), &right);
    assert_boxes(&got, &[&[(24.56, 30.0)]], "right");
    // Not far enough, or not by a word that is as wide.
    let got = border_boxes("words I", &pulled(-10.0), &normal(30.0));
    assert_boxes(&got, &[&[], &[(-10.0, -4.56)]], "too wide");
    // It goes on after that as far as there is room.
    let got = border_boxes("words I I I", &pulled(-30.0), &normal(36.0));
    assert_eq!(got.len(), 2);
    let got = border_boxes("words I\nI", &pulled(-30.0), &normal(60.0));
    assert_eq!(got.len(), 2);
    // A word that may break does so first, as in Chrome.
    let anywhere = LayoutOptions::new(16.0).width(30.0);
    let got = border_boxes("words I", &pulled(-30.0), &anywhere);
    assert_boxes(&got, &[&[], &[(-8.33, -2.89)]], "anywhere");
}

/// The same with objects: one of 50 pixels, and one of -20 by its margins.
#[test]
fn an_object_of_negative_width_brings_the_line_back() {
    let normal = |width| {
        let options = LayoutOptions::new(16.0).width(width);
        options.overflow_wrap(OverflowWrap::Normal)
    };
    let two = "\u{fffc}\u{fffc}";
    let three = "\u{fffc}\u{fffc}\u{fffc}";
    for width in [30.0, 40.0] {
        let got = with_objects(two, &[50.0, -20.0], &normal(width));
        assert_objects(&got, &[(&[], &[0.0, 50.0])], "two");
    }
    let sizes = [50.0, -20.0, 10.0];
    let got = with_objects(three, &sizes, &normal(40.0));
    assert_objects(&got, &[(&[], &[0.0, 50.0, 30.0])], "three");
    let got = with_objects(three, &sizes, &normal(30.0));
    assert_objects(&got, &[(&[], &[0.0, 50.0]), (&[], &[0.0])], "narrow");
    // Step by step.
    let got = with_objects(three, &[50.0, -10.0, -10.0], &normal(30.0));
    assert_eq!(got.len(), 1);
    // After text too, where Chrome wraps before the object.
    let got = with_objects("words\u{fffc}", &[-20.0], &normal(30.0));
    assert_eq!((got.len(), got[0].1.len()), (1, 1));
}

/// The content widths of objects of 50 and -60 are 50: laid out at width 0 they
/// reach that far, so in less they overflow (CSS Sizing 3 §5.1). The max-content
/// width is no less, also where the line without wrapping is. All of these are
/// Chrome's, except the last.
#[test]
fn the_content_widths_are_as_far_as_the_text_reaches() {
    use OverflowWrap::{Anywhere, BreakWord, Normal};
    let object = "\u{fffc}";
    let base = Style::new(noto(), 16.0);
    let widths = |parts: &[(&str, f32)], boxes: &[InlineBox], options: &LayoutOptions| {
        let (mut text, mut spans) = (String::new(), Vec::new());
        for (part, width) in parts {
            let range = text.len()..text.len() + part.len();
            text += part;
            spans.push(match *part == object {
                true => Span::atom(range, Atom::new(*width, 5.0, 0.0)),
                false => Span::text(range, base),
            });
        }
        let paragraph = Paragraph::new(&text, &base, &spans, boxes, options).unwrap();
        let min = paragraph.min_content_width().unwrap();
        (min, paragraph.max_content_width().unwrap())
    };
    let assert_widths = |got: (f32, f32), want: (f32, f32), what: &str| {
        let same = close(got.0, want.0) && close(got.1, want.1);
        assert!(same, "{what}: {got:?}, not {want:?}");
    };
    let normal = LayoutOptions::new(16.0).overflow_wrap(Normal);
    let objects = |widths_of: &[f32], options: &LayoutOptions| {
        let parts: Vec<(&str, f32)> = widths_of.iter().map(|w| (object, *w)).collect();
        widths(&parts, &[], options)
    };
    for (sizes, want) in [
        (&[50.0, -20.0][..], (50.0, 50.0)),
        (&[50.0, -20.0, 10.0], (50.0, 50.0)),
        (&[50.0, -20.0, 30.0], (50.0, 60.0)),
        (&[50.0, -20.0, -20.0, 60.0], (60.0, 70.0)),
        (&[50.0, -60.0], (50.0, 50.0)),
        (&[50.0, -60.0, 10.0], (50.0, 50.0)),
        (&[50.0, -60.0, 60.0], (60.0, 60.0)),
        (&[-20.0], (0.0, 0.0)),
        (&[-20.0, 10.0], (10.0, 10.0)),
        (&[-20.0, 10.0, 50.0], (50.0, 50.0)),
        (&[10.0, -30.0, 10.0, 50.0], (50.0, 50.0)),
    ] {
        for wrap in [Normal, Anywhere, BreakWord] {
            let got = objects(sizes, &normal.clone().overflow_wrap(wrap));
            assert_widths(got, want, &format!("{sizes:?} {wrap:?}"));
        }
    }
    // Without wrapping there is only the line.
    let no_wrap = normal.clone().white_space(WhiteSpace::NoWrap);
    assert_widths(objects(&[50.0, -20.0], &no_wrap), (30.0, 30.0), "nowrap");

    // Between text, and with margins.
    let parts = [("ab", 0.0), (object, -20.0), ("cd", 0.0)];
    assert_widths(widths(&parts, &[], &normal), (18.83, 18.83), "in text");
    let pulled = |margin| {
        let start = InlineEdge::new(margin, 0.0, 0.0);
        [InlineBox::new(6..7).edges(start, InlineEdge::default())]
    };
    for wrap in [Normal, BreakWord] {
        let options = normal.clone().overflow_wrap(wrap);
        let got = widths(&[("words I", 0.0)], &pulled(-30.0), &options);
        assert_widths(got, (46.06, 46.06), "margin");
    }
    let anywhere = normal.clone().overflow_wrap(Anywhere);
    let got = widths(&[("words I", 0.0)], &pulled(-30.0), &anywhere);
    assert!(close(got.1, 25.66), "{got:?}");
    let long = [("words I word", 0.0)];
    let got = widths(&long, &pulled(-30.0), &normal);
    assert_widths(got, (46.06, 68.2), "more text");
    let spaced = Style::new(noto(), 16.0).word_spacing(-30.0);
    let spans = [Span::text(0..7, spaced)];
    let paragraph = Paragraph::new("words I", &spaced, &spans, &[], &normal).unwrap();
    let max = paragraph.max_content_width().unwrap();
    assert_widths(
        (paragraph.min_content_width().unwrap(), max),
        (46.06, 46.06),
        "spaced",
    );

    // At width 0 `words I` is one line of less than nothing, but `words` reaches
    // over it. Chrome has 38.38, the width of `word`.
    let got = widths(&long, &pulled(-90.0), &normal);
    assert_widths(got, (46.06, 46.06), "a margin wider than the word");
}

/// A negative `text-indent` takes the first line back in the same way. One that
/// moves all text out leaves no width, as sites do to show an image instead.
#[test]
fn the_content_widths_with_a_negative_indent() {
    let base = Style::new(noto(), 16.0);
    let widths = |text: &str, sizes: &[f32], indent| {
        let mut options = LayoutOptions::new(16.0).overflow_wrap(OverflowWrap::Normal);
        options.indent = indent;
        let object = |(i, w): (usize, &f32)| Span::atom(3 * i..3 * i + 3, Atom::new(*w, 5.0, 0.0));
        let spans = match sizes.is_empty() {
            true => vec![Span::text(0..text.len(), base)],
            false => sizes.iter().enumerate().map(object).collect(),
        };
        let paragraph = Paragraph::new(text, &base, &spans, &[], &options).unwrap();
        let min = paragraph.min_content_width().unwrap();
        (min, paragraph.max_content_width().unwrap())
    };
    for (sizes, indent, want) in [
        (&[10.0, 10.0][..], -15.0, (10.0, 10.0)),
        (&[10.0, 10.0, 10.0], -15.0, (10.0, 15.0)),
        (&[50.0, -20.0], -15.0, (35.0, 35.0)),
        (&[50.0, -60.0], -15.0, (35.0, 35.0)),
        (&[50.0, -60.0, 60.0], -60.0, (60.0, 60.0)),
        (&[10.0, 10.0], -60.0, (10.0, 10.0)),
    ] {
        let got = widths(&"\u{fffc}".repeat(sizes.len()), sizes, indent);
        assert_eq!(got, want, "{sizes:?} {indent}");
    }
    for (text, indent, want) in [
        ("words I", -15.0, (31.06, 40.64)),
        ("I I", -16.0, (0.0, 0.0)),
        ("words I", -60.0, (0.0, 0.0)),
        ("The name of a site", -9999.0, (0.0, 0.0)),
    ] {
        let got = widths(text, &[], indent);
        let same = close(got.0, want.0) && close(got.1, want.1);
        assert!(same, "{text} {indent}: {got:?}, not {want:?}");
    }
}

// ----- Whole-pixel line metrics, as in Chrome -----

/// The font at `path` with other vertical metrics, in thousandths of an em.
fn with_metrics(path: &str, ascent: i16, descent: i16, gap: i16) -> Shaper {
    let path = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
    let mut data = std::fs::read(path).unwrap();
    // `hhea` and `OS/2` both have the three next to each other.
    for (tag, at) in [(b"hhea", 4), (b"OS/2", 68)] {
        let record = data[12..].chunks(16).find(|r| r.starts_with(tag)).unwrap();
        let offset = u32::from_be_bytes(record[8..12].try_into().unwrap()) as usize;
        let values = [ascent, -descent, gap].map(i16::to_be_bytes).concat();
        data[offset + at..][..6].copy_from_slice(&values);
    }
    let font = Font::from_bytes(data.into(), 0).unwrap();
    Shaper::new(&font, &Variations::new()).unwrap()
}

/// `<div style="font: 16px Noto Sans; line-height: …">a</div>`, by its height
/// and its baseline in Chrome: ascent and descent are whole pixels, each
/// rounded on its own, and so is the space above the text, rounded down. CSS
/// 2.1 §10.8.1 leaves how to get them from the font to the browser.
#[test]
fn line_metrics_in_whole_pixels() {
    use LineHeight::{Fixed, Normal, Relative};
    for (size, line_height, height, baseline) in [
        (16.0, Normal, 22.0, 17.0),
        (15.0, Normal, 20.0, 16.0),
        (17.0, Normal, 23.0, 18.0),
        (13.3, Normal, 18.0, 14.0),
        (16.0, Relative(1.0), 16.0, 14.0),
        (16.0, Relative(1.2), 19.2, 15.0),
        (16.0, Relative(1.5), 24.0, 18.0),
        (15.0, Relative(1.1), 16.5, 14.0),
        // 18 and 21 pixels, though not exactly in floating point.
        (15.0, Relative(1.2), 18.0, 15.0),
        (15.0, Relative(1.4), 21.0, 16.0),
        (13.3, Relative(1.5), 19.95, 14.0),
        // Half a pixel goes below, also where the text is taller.
        (16.0, Fixed(17.0), 17.0, 14.0),
        (16.0, Fixed(17.7), 17.7, 14.0),
        (16.0, Fixed(20.0), 20.0, 16.0),
        (16.0, Fixed(23.0), 23.0, 17.0),
        (17.0, Fixed(20.0), 20.0, 16.0),
        (16.0, Fixed(30.5), 30.5, 21.0),
    ] {
        let options = LayoutOptions::new(size).line_height(line_height);
        let block = layout(noto(), "a\na", &options.clone().whole_pixels(true)).unwrap();
        let line = &block.lines[0];
        let got = (line.height, line.baseline);
        let ok = close(got.0, height) && close(got.1, baseline);
        assert!(ok, "{size} {line_height:?}: {got:?}");
        assert!(close(block.lines[1].baseline, height + baseline));
        assert!(line.ascent.fract() == 0.0 && line.descent.fract() == 0.0);
        // It is an option: without it, nothing is rounded.
        let exact = &layout(noto(), "a", &options).unwrap().lines[0];
        assert!(close(exact.ascent, 1.069 * size), "{}", exact.ascent);
    }
}

/// What a caller gets for a font is what lines are laid out with: a line of
/// one font is its ascent and descent with the space for the line height, and
/// an inline box around its text goes from the ascent to the descent (CSS 2.1
/// §10.6.1 and §10.8.1).
#[test]
fn whole_pixel_metrics_are_those_of_lines() {
    use LineHeight::{Fixed, Normal, Relative};
    let metrics = WholePixelMetrics::new(noto()[0].font(), 16.0);
    let (ascent, descent, gap) = (metrics.ascent, metrics.descent, metrics.line_gap);
    assert_eq!((ascent, descent, gap), (17.0, 5.0, 0.0));
    assert_eq!(metrics.leading(Normal), (0.0, 0.0));
    assert_eq!(metrics.leading(Fixed(24.0)), (1.0, 1.0));
    assert_eq!(metrics.leading(Fixed(23.0)), (0.0, 1.0));
    // Rounded down, not towards zero.
    assert_eq!(metrics.leading(Fixed(17.0)), (-3.0, -2.0));
    assert_eq!(metrics.leading(Relative(1.5)), (1.0, 1.0));

    let with_gap = with_metrics("corpus/fonts/LongContext-Test.ttf", 900, 200, 330);
    let got = WholePixelMetrics::new(with_gap.font(), 16.0);
    assert_eq!((got.ascent, got.descent, got.line_gap), (14.0, 3.0, 5.0));
    assert_eq!(got.leading(Normal), (2.0, 3.0));

    for stack in [noto().to_vec(), vec![with_gap]] {
        for size in [9.0, 13.3, 15.0, 16.0, 17.0, 40.5] {
            let metrics = WholePixelMetrics::new(stack[0].font(), size);
            for line_height in [Normal, Relative(1.2), Relative(0.0), Fixed(20.0)] {
                let options = LayoutOptions::new(size).line_height(line_height);
                let block = layout(&stack, "a", &options.whole_pixels(true)).unwrap();
                let line = &block.lines[0];
                let (above, below) = metrics.leading(line_height);
                assert_eq!(
                    (line.ascent, line.descent),
                    (metrics.ascent, metrics.descent)
                );
                assert_eq!(line.baseline, metrics.ascent + above);
                let height = (metrics.ascent + above) + (metrics.descent + below);
                assert_eq!(line.height, height);
            }
        }
    }
}

/// The line gap is rounded too, and with `line-height: normal` every font on
/// the line has its own space above and below. Fonts with ascent, descent and
/// gap 0.9, 0.2, 0.33 and 0.83, 0.31, 0.12; heights and baselines as in Chrome.
#[test]
fn whole_pixels_with_line_gaps_and_fallback() {
    let fonts = [
        with_metrics("corpus/fonts/LongContext-Test.ttf", 900, 200, 330),
        with_metrics(
            "crates/otf-fonts-bundled/fonts/NotoSans-Regular.ttf",
            830,
            310,
            120,
        ),
    ];
    for (size, line_height, height, baseline) in [
        (16.0, LineHeight::Normal, 22.0, 16.0),
        (17.0, LineHeight::Normal, 24.0, 18.0),
        (13.3, LineHeight::Normal, 19.0, 14.0),
        (16.0, LineHeight::Fixed(23.0), 23.0, 17.0),
        (17.0, LineHeight::Fixed(23.0), 23.0, 17.0),
        (13.3, LineHeight::Fixed(23.0), 23.0, 16.0),
    ] {
        let options = LayoutOptions::new(size).line_height(line_height);
        // `z` is in the second font only.
        for text in ["a", "az"] {
            let block = layout(&fonts, text, &options.clone().whole_pixels(true)).unwrap();
            let fonts: Vec<usize> = block.lines[0].runs.iter().map(|r| r.font).collect();
            assert_eq!(fonts, (0..text.len()).collect::<Vec<_>>());
            let got = (block.height, block.lines[0].baseline);
            assert!(got == (height, baseline), "{size} {text}: {got:?}");
        }
    }
}

/// `a<span style="font-size: 11px; vertical-align: middle; line-height: …">b`:
/// the middle is that of the box with its space, which is not even above and
/// below. The span's baseline and the line's height as in Chrome.
#[test]
fn whole_pixels_in_the_middle() {
    let base = Style::new(noto(), 16.0);
    let small = Style::new(noto(), 11.0).baseline_shift(otf_fonts_layout::BaselineShift::Middle);
    for (line_height, height, baseline) in [
        (LineHeight::Normal, 22.0, 17.219),
        (LineHeight::Fixed(20.0), 22.719, 16.719),
        (LineHeight::Fixed(23.0), 24.219, 17.219),
        (LineHeight::Fixed(24.5), 24.969, 16.469),
    ] {
        let spans = [
            Span::text(0..1, base),
            Span::text(1..2, small.line_height(line_height)),
        ];
        let options = LayoutOptions::new(16.0).whole_pixels(true);
        let block = layout_spans("ab", &base, &spans, &[], &options).unwrap();
        let got = (block.height, block.lines[0].runs[1].baseline);
        let ok = close(got.0, height) && close(got.1, baseline);
        assert!(ok, "{line_height:?}: {got:?}");
    }
}

// ----- The last line, and lines before a forced break: CSS Text 3 §6.3 -----

const LEFT_TO_RIGHT: Option<Direction> = Some(Direction::LeftToRight);
const RIGHT_TO_LEFT: Option<Direction> = Some(Direction::RightToLeft);

/// Where the text of each line starts and ends, without spaces at its end.
fn ends(block: &Layout, text: &str) -> Vec<(f32, f32)> {
    let ends = |line: &Line| {
        let glyphs = line.runs.iter().flat_map(|r| &r.glyphs);
        let shown = glyphs.filter(|g| !text[g.cluster as usize..].starts_with(char::is_whitespace));
        shown.fold((f32::INFINITY, f32::NEG_INFINITY), |(from, to), g| {
            (from.min(g.x), to.max(g.x + g.advance))
        })
    };
    block.lines.iter().map(ends).collect()
}

fn assert_ends(got: &[(f32, f32)], want: &[(f32, f32)], what: &str) {
    let same = |(a, b): (&(f32, f32), &(f32, f32))| close(a.0, b.0) && close(a.1, b.1);
    assert!(
        got.len() == want.len() && got.iter().zip(want).all(same),
        "{what}: {got:?}, not {want:?}"
    );
}

/// `<div dir=… style="width: 100px; text-align: …; text-align-last: …">ab ab
/// ab ab ab<br>b b<br>a</div>`, for every pair of values in both directions.
/// Positions as in Chrome. All the right-to-left text is in one font, as Chrome
/// takes its spaces from the first.
#[test]
fn the_last_line_and_lines_before_a_break_have_their_own_alignment() {
    type Ends = [(f32, f32); 3];
    // The first line, and the others, aligned to each place.
    let ltr = (
        "ab ab ab ab ab\nb b\na",
        LEFT_TO_RIGHT,
        [(0.0, 90.0), (10.0, 100.0), (5.0, 95.0), (0.0, 100.0)],
        [
            [(0.0, 18.0), (0.0, 22.0), (0.0, 10.0)],
            [(82.0, 100.0), (78.0, 100.0), (90.0, 100.0)],
            [(41.0, 59.0), (39.0, 61.0), (45.0, 55.0)],
            [(0.0, 18.0), (0.0, 100.0), (0.0, 10.0)],
        ] as [Ends; 4],
    );
    let rtl = (
        "אב אב אב אב אב\nב ב\nא",
        RIGHT_TO_LEFT,
        [(16.95, 100.0), (0.0, 83.05), (8.47, 91.52), (0.0, 100.0)],
        [
            [(46.44, 100.0), (71.72, 100.0), (87.36, 100.0)],
            [(0.0, 53.56), (0.0, 28.28), (0.0, 12.64)],
            [(23.22, 76.78), (35.86, 64.14), (43.67, 56.31)],
            [(0.0, 100.0), (0.0, 100.0), (87.36, 100.0)],
        ] as [Ends; 4],
    );
    for (text, direction, first, others) in [ltr, rtl] {
        let is_rtl = direction == RIGHT_TO_LEFT;
        let place = |align| match align {
            Align::Start => 0,
            Align::End => 1,
            Align::Left => usize::from(is_rtl),
            Align::Right => usize::from(!is_rtl),
            Align::Center => 2,
            Align::Justify => 3,
        };
        let all = [
            Align::Start,
            Align::End,
            Align::Left,
            Align::Right,
            Align::Center,
            Align::Justify,
        ];
        for align in all {
            for last in [None].into_iter().chain(all.map(Some)) {
                let mut options = LayoutOptions::new(20.0).width(100.0).align(align);
                options.shape.direction = direction;
                if let Some(last) = last {
                    options = options.align_last(last);
                }
                let block = laid(text, &[], &options);
                let auto = match align {
                    Align::Justify => Align::Start,
                    _ => align,
                };
                let mut want = vec![first[place(align)]];
                want.extend(others[place(last.unwrap_or(auto))]);
                let what = format!("{direction:?} {align:?} {last:?}");
                assert_ends(&ends(&block, text), &want, &what);

                // The same line by line.
                let base = Style::new(stack(), 20.0);
                let spans = [Span::text(0..text.len(), base)];
                let p = Paragraph::new(text, &base, &spans, &[], &options).unwrap();
                for line in &block.lines {
                    let place = LineOptions::new(100.0).at(0.0, line.top);
                    let laid = p.line(line.range.start, &place).unwrap().unwrap();
                    assert_eq!(&laid.line, line, "{what}");
                }
            }
        }
    }
}

/// With an indent, too wide, with spaces that are kept, and lines that cannot
/// be justified. Positions as in Chrome.
#[test]
fn the_alignment_of_the_last_line_in_other_cases() {
    let of = |text: &str, direction, change: &dyn Fn(LayoutOptions) -> LayoutOptions| {
        let mut options = LayoutOptions::new(20.0).width(100.0);
        options.shape.direction = direction;
        let options = change(options.overflow_wrap(OverflowWrap::Normal));
        ends(&laid(text, &[], &options), text)
    };
    // `text-indent: 20px`
    let indented = |last| move |o: LayoutOptions| o.indent(20.0).align_last(last);
    let (justify, end) = (indented(Align::Justify), indented(Align::End));
    assert_ends(&of("b b", None, &justify), &[(20.0, 100.0)], "indent");
    assert_ends(&of("b b", None, &end), &[(78.0, 100.0)], "indent");
    assert_ends(&of("ב ב", None, &justify), &[(0.0, 80.0)], "indent");
    assert_ends(&of("ב ב", None, &end), &[(0.0, 28.28)], "indent");
    // `white-space: nowrap`, too wide.
    let nowrap = |o: LayoutOptions| o.white_space(WhiteSpace::NoWrap).align_last(Align::Center);
    let wide = of("aaaaaaaaaaaaa b", None, &nowrap);
    assert_ends(&wide, &[(0.0, 144.0)], "too wide");
    let wide = of("אבאבאבאבאבאבאב ב", None, &nowrap);
    assert_ends(&wide, &[(-85.41, 100.0)], "too wide");
    // `white-space: pre-wrap`: the spaces at the end stay and are not widened.
    let pre_wrap = |o: LayoutOptions| {
        o.white_space(WhiteSpace::PreWrap)
            .align_last(Align::Justify)
    };
    let spaces = of("b b  \na a ", None, &pre_wrap);
    assert_ends(&spaces, &[(0.0, 88.0), (0.0, 94.0)], "pre-wrap");
    let spaces = of("ב ב  \nא א ", None, &pre_wrap);
    assert_ends(&spaces, &[(10.78, 100.0), (5.39, 100.0)], "pre-wrap");
    // A line without spaces in a justified paragraph is at the start, whatever
    // the last line does. CSS Text 3 §6.4.3 has it as `text-align-last` says,
    // and centred for `justify`; no browser does that.
    for (last, want) in [
        (Align::Center, (3.0, 97.0)),
        (Align::End, (6.0, 100.0)),
        (Align::Justify, (0.0, 100.0)),
    ] {
        let justified = move |o: LayoutOptions| o.align(Align::Justify).align_last(last);
        let got = of("aaaaaaaa aaaaaaaa b", None, &justified);
        assert_ends(&got, &[(0.0, 80.0), want], "no spaces");
    }
}

/// Every hard break ends a last line, also those that end no bidi paragraph.
/// A line that is cut is not justified.
#[test]
fn what_makes_a_last_line() {
    let options = LayoutOptions::new(20.0).width(100.0).align(Align::Justify);
    for mark in [
        "\n", "\r\n", "\r", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}",
    ] {
        let text = format!("b b{mark}a a a a a a a a a");
        let want = [(0.0, 22.0), (0.0, 100.0), (0.0, 42.0)];
        assert_ends(&ends(&laid(&text, &[], &options), &text), &want, mark);
        let last = options.clone().align_last(Align::End);
        let want = [(78.0, 100.0), (0.0, 100.0), (58.0, 100.0)];
        assert_ends(&ends(&laid(&text, &[], &last), &text), &want, mark);
    }
    let text = "a a a a a a a a a a";
    let cut = options.max_lines(1, "b").align_last(Align::End);
    let block = laid(text, &[], &cut);
    assert!(block.truncated && close(block.lines[0].width, 98.0));
    assert_eq!(block.lines[0].x, 0.0);
}

// ----- Boxes with a direction of their own: CSS 2.1 §8.6 -----

/// The pieces of boxes: the box, its left and right end, and whether it has an
/// edge there.
type Piece = (usize, f32, f32, bool, bool);

fn pieces(block: &Layout) -> Vec<Vec<Piece>> {
    let piece = |b: &otf_fonts_layout::BoxFragment| {
        let ends = b.margin_box();
        let edges = (b.left.is_some(), b.right.is_some());
        (b.index, ends.start, ends.end, edges.0, edges.1)
    };
    let line = |line: &Line| line.boxes.iter().map(piece).collect();
    block.lines.iter().map(line).collect()
}

fn assert_pieces(got: &[Vec<Piece>], want: &[&[Piece]], what: &str) {
    let same = |(a, b): (&Piece, &Piece)| {
        (a.0, a.3, a.4) == (b.0, b.3, b.4) && close(a.1, b.1) && close(a.2, b.2)
    };
    let line = |(a, b): (&Vec<Piece>, &&[Piece])| a.len() == b.len() && a.iter().zip(*b).all(same);
    assert!(
        got.len() == want.len() && got.iter().zip(want).all(line),
        "{what}: {got:?}, not {want:?}"
    );
}

/// `padding-left: 3px; padding-right: 7px` on a box in a direction.
fn with_direction(range: core::ops::Range<usize>, direction: Direction) -> InlineBox {
    let side = |padding| InlineEdge::new(0.0, 0.0, padding);
    let (start, end) = match direction {
        Direction::LeftToRight => (side(3.0), side(7.0)),
        Direction::RightToLeft => (side(7.0), side(3.0)),
    };
    InlineBox::new(range).edges(start, end).direction(direction)
}

/// `<div dir=…>before<span dir=…>inside</span>after</div>`. Each part is in one
/// font, Hebrew's or the other. Gives the text and the block.
fn with_dir(
    parts: [&str; 3],
    paragraph: Direction,
    own: Direction,
    clone: bool,
    change: &dyn Fn(LayoutOptions) -> LayoutOptions,
) -> (String, Layout) {
    let isolate = match own {
        Direction::LeftToRight => '\u{2066}',
        Direction::RightToLeft => '\u{2067}',
    };
    let [before, inside, after] = parts;
    let text = format!("{before}{isolate}{inside}\u{2069}{after}");
    let from = before.len() + isolate.len_utf8();
    let to = from + inside.len();
    let font = |hebrew: bool| Style::new(&stack()[if hebrew { 2..3 } else { 0..1 }], 20.0);
    let outer = font(paragraph == Direction::RightToLeft);
    let hebrew = |c| ('\u{590}'..'\u{600}').contains(&c);
    let mut spans = vec![Span::text(0..from, outer)];
    if from < to {
        spans.push(Span::text(from..to, font(inside.contains(hebrew))));
    }
    spans.push(Span::text(to..text.len(), outer));
    let mut inline = with_direction(from..to, own);
    if clone {
        inline = inline.decoration_break(DecorationBreak::Clone);
    }
    let mut options = LayoutOptions::new(20.0).width(60.0);
    options.shape.direction = Some(paragraph);
    let boxes = [inline];
    let block = layout_spans(&text, &outer, &spans, &boxes, &change(options)).unwrap();
    (text, block)
}

/// On one line and on several, in both directions. Positions as in Chrome.
#[test]
fn a_box_with_its_own_direction_has_its_start_edge_on_that_side() {
    use Direction::{LeftToRight as Ltr, RightToLeft as Rtl};
    let same = |o: LayoutOptions| o;
    let wide = |o: LayoutOptions| o.width(400.0);
    let rtl = ["aa ", "אב גד הו", " bb"];
    let ltr = ["אא ", "ab ab ab", " בב"];

    let (_, block) = with_dir(["aa ", "אב גד", " bb"], Ltr, Rtl, false, &wide);
    let want: &[Piece] = &[(0, 26.0, 83.81, true, true)];
    assert_pieces(&pieces(&block), &[want], "one line");
    let edges = |block: &Layout, line: usize| {
        let piece = &block.lines[line].boxes[0];
        let side = |e: &Option<otf_fonts_layout::PositionedEdge>| {
            e.as_ref().map(|e| (e.side, e.edge.padding))
        };
        (side(&piece.left), side(&piece.right))
    };
    let (start, end) = (
        |padding| Some((EdgeSide::Start, padding)),
        |padding| Some((EdgeSide::End, padding)),
    );
    assert_eq!(edges(&block, 0), (end(3.0), start(7.0)));
    let (_, block) = with_dir(["אא ", "ab ab", " בב"], Rtl, Ltr, false, &wide);
    let want: &[Piece] = &[(0, 317.31, 369.31, true, true)];
    assert_pieces(&pieces(&block), &[want], "one line, mirrored");
    assert_eq!(edges(&block, 0), (start(3.0), end(7.0)));

    // The start edge is on the first line and the end edge on the last.
    let (_, block) = with_dir(rtl, Ltr, Rtl, false, &same);
    let want: [&[Piece]; 3] = [
        &[(0, 26.0, 57.09, false, true)],
        &[(0, 0.0, 45.28, true, false)],
        &[],
    ];
    assert_pieces(&pieces(&block), &want, "wrapped");
    assert_eq!(edges(&block, 0), (None, start(7.0)));
    assert_eq!(edges(&block, 1), (end(3.0), None));
    let (_, block) = with_dir(ltr, Rtl, Ltr, false, &same);
    let want: [&[Piece]; 3] = [
        &[(0, 8.31, 29.31, true, false)],
        &[(0, 11.0, 60.0, false, true)],
        &[],
    ];
    assert_pieces(&pieces(&block), &want, "wrapped, mirrored");
    assert_eq!(edges(&block, 0), (start(3.0), None));
    assert_eq!(edges(&block, 1), (None, end(7.0)));

    // `box-decoration-break: clone`, with room for both edges, which Chrome
    // does not look for.
    let a_bit_wider = |o: LayoutOptions| o.width(62.0);
    let (_, block) = with_dir(rtl, Ltr, Rtl, true, &a_bit_wider);
    let want: [&[Piece]; 3] = [
        &[(0, 26.0, 60.09, true, true)],
        &[(0, 0.0, 52.28, true, true)],
        &[],
    ];
    assert_pieces(&pieces(&block), &want, "cloned");
    let (_, block) = with_dir(ltr, Rtl, Ltr, true, &a_bit_wider);
    let want: [&[Piece]; 3] = [
        &[(0, 3.31, 31.31, true, true)],
        &[(0, 10.0, 62.0, true, true)],
        &[],
    ];
    assert_pieces(&pieces(&block), &want, "cloned, mirrored");

    // The box's direction decides, not that of its text.
    let (_, block) = with_dir(["aa ", "ab ab ab", " bb"], Ltr, Rtl, false, &same);
    let want: [&[Piece]; 3] = [
        &[(0, 26.0, 51.0, false, true)],
        &[(0, 0.0, 45.0, true, false)],
        &[],
    ];
    assert_pieces(&pieces(&block), &want, "Latin text");
    // Without text.
    let (_, block) = with_dir(["aa", "", "bb"], Ltr, Rtl, false, &same);
    let want: &[Piece] = &[(0, 20.0, 30.0, true, true)];
    assert_pieces(&pieces(&block), &[want], "empty");
    assert_eq!(edges(&block, 0), (end(3.0), start(7.0)));
}

/// The direction goes for the line's pieces as they are, in whichever order the
/// text is, and a box in another has its own.
#[test]
fn a_direction_in_a_box_and_without_a_change_of_the_text() {
    use Direction::{LeftToRight as Ltr, RightToLeft as Rtl};
    // `<span dir="rtl">אב <i dir="ltr">ab</i> גד</span>`
    let text = "aa \u{2067}אב \u{2066}ab\u{2069} גד\u{2069} bb";
    let at = |of: &str| text.find(of).unwrap();
    let (latin, hebrew) = (&stack()[..1], &stack()[2..]);
    let style = |stack| Style::new(stack, 20.0);
    let inner = at("ab")..at("ab") + 2;
    let spans = [
        Span::text(0..at("א"), style(latin)),
        Span::text(at("א")..inner.start, style(hebrew)),
        Span::text(inner.clone(), style(latin)),
        Span::text(inner.end..at("ד") + 2, style(hebrew)),
        Span::text(at("ד") + 2..text.len(), style(latin)),
    ];
    let boxes = [
        with_direction(at("א")..at("ד") + 2, Rtl),
        with_direction(inner, Ltr),
    ];
    let options = LayoutOptions::new(20.0).width(200.0);
    let block = layout_spans(text, &style(latin), &spans, &boxes, &options).unwrap();
    let want: &[Piece] = &[(0, 26.0, 117.22, true, true), (1, 52.73, 80.73, true, true)];
    assert_pieces(&pieces(&block), &[want], "nested");

    // `direction: rtl` alone moves only the edges: the glyphs are in the same
    // order.
    let text = "aa ab bb";
    let of = |direction| {
        let edges = with_direction(3..5, Rtl);
        let mut plain = InlineBox::new(3..5).edges(edges.start, edges.end);
        plain.direction = direction;
        laid(text, &[plain], &LayoutOptions::new(20.0))
    };
    let (without, with) = (of(None), of(Some(Rtl)));
    let left = |b: &Layout| b.lines[0].boxes[0].left.clone().unwrap();
    assert_eq!(left(&without).side, EdgeSide::Start);
    assert_eq!(left(&with).side, EdgeSide::End);
    assert_eq!(without.lines[0].width, with.lines[0].width);
    // The paragraph's own direction is as none.
    assert_eq!(of(Some(Ltr)), without);
}

/// Kept spaces and hard breaks are in the paragraph's direction, so they are
/// not next to the end edge of a box in the other. Positions as in Chrome.
#[test]
fn spaces_and_breaks_in_a_box_with_a_direction() {
    use Direction::{LeftToRight as Ltr, RightToLeft as Rtl};
    let pre_wrap = |o: LayoutOptions| o.white_space(WhiteSpace::PreWrap);
    let parts = ["aa ", "אב גד הו ", "bb"];
    let (_, block) = with_dir(parts, Ltr, Rtl, false, &pre_wrap);
    let want: [&[Piece]; 3] = [
        &[(0, 26.0, 62.5, false, true)],
        &[(0, 0.0, 50.69, true, false)],
        &[],
    ];
    assert_pieces(&pieces(&block), &want, "pre-wrap");
    let (_, block) = with_dir(parts, Ltr, Rtl, true, &|o| pre_wrap(o).width(62.0));
    let want: [&[Piece]; 3] = [
        &[(0, 26.0, 65.5, true, true)],
        &[(0, 0.0, 57.69, true, true)],
        &[],
    ];
    assert_pieces(&pieces(&block), &want, "pre-wrap, cloned");
    let mirrored = ["אא ", "ab ab ab ", "בב"];
    let (_, block) = with_dir(mirrored, Rtl, Ltr, false, &pre_wrap);
    let want: [&[Piece]; 3] = [
        &[(0, 2.31, 29.31, true, false)],
        &[(0, 5.0, 60.0, false, true)],
        &[],
    ];
    assert_pieces(&pieces(&block), &want, "pre-wrap, mirrored");

    let pre = |o: LayoutOptions| o.white_space(WhiteSpace::Pre);
    let (_, block) = with_dir(["aa ", "אב\nגד", " bb"], Ltr, Rtl, false, &pre);
    let want: [&[Piece]; 2] = [
        &[(0, 26.0, 57.09, false, true)],
        &[(0, 0.0, 21.33, true, false)],
    ];
    assert_pieces(&pieces(&block), &want, "a break");
    let (_, block) = with_dir(["aa ", "אב\n\nגד", " bb"], Ltr, Rtl, false, &pre);
    let want: [&[Piece]; 3] = [
        &[(0, 26.0, 57.09, false, true)],
        &[(0, 0.0, 0.0, false, false)],
        &[(0, 0.0, 21.33, true, false)],
    ];
    assert_pieces(&pieces(&block), &want, "an empty line");
}

// ----- Spaces before bidi controls: CSS Text 4 §4.3.1 -----

/// `text` in Noto Sans at 16 pixels, with each bidi control in it a span of its
/// own, that says whether CSS inserted it.
fn with_controls(text: &str, inserted: bool, options: &LayoutOptions) -> Layout {
    let base = Style::new(noto(), 16.0);
    let is_control = |c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let mut spans: Vec<Span> = Vec::new();
    let mut from = 0;
    for (i, control) in text.match_indices(is_control) {
        if from < i {
            spans.push(Span::text(from..i, base));
        }
        from = i + control.len();
        spans.push(Span::text(i..from, base).inserted_controls(inserted));
    }
    if from < text.len() {
        spans.push(Span::text(from..text.len(), base));
    }
    layout_spans(text, &base, &spans, &[], options).unwrap()
}

/// `<span dir="ltr">I </span>` and the controls it stands for, typed. Widths as
/// in Chrome.
#[test]
fn spaces_before_a_control_that_css_inserted_are_removed() {
    let width = |text: &str, inserted, white_space| {
        let options = LayoutOptions::new(16.0).white_space(white_space);
        with_controls(text, inserted, &options).lines[0].width
    };
    use WhiteSpace::{BreakSpaces, NoWrap, Normal, Pre, PreLine, PreWrap};
    let one = [
        "I \u{2069}",
        "\u{2066}I \u{2069}",
        "\u{202a}I \u{202c}",
        "\u{2066}\u{202a}I \u{202c}\u{2069}",
    ];
    for text in one {
        for white_space in [Normal, NoWrap, PreLine] {
            assert!(close(width(text, true, white_space), 5.44), "{text:?}");
            // In the text they are characters like others.
            assert!(close(width(text, false, white_space), 9.59), "{text:?}");
        }
        for white_space in [PreWrap, Pre, BreakSpaces] {
            for inserted in [true, false] {
                assert!(close(width(text, inserted, white_space), 9.59), "{text:?}");
            }
        }
    }
    // With a space after the element too.
    let two = "\u{2066}I \u{2069} ";
    assert!(close(width(two, true, Normal), 5.44));
    assert!(close(width(two, false, Normal), 9.59));
    assert!(close(width(two, true, PreWrap), 13.77));
    // No text before, and only controls.
    assert_eq!(width("\u{2066} \u{2069}", true, Normal), 0.0);
    assert_eq!(width("\u{2066}\u{2069}", true, Normal), 0.0);
    // The other characters of the span are as they were.
    let base = Style::new(noto(), 16.0);
    let spans = [Span::text(0..3, base).inserted_controls(true)];
    let options = LayoutOptions::new(16.0);
    let block = layout_spans("I I", &base, &spans, &[], &options).unwrap();
    assert!(close(block.lines[0].width, 15.02));
}

/// Where lines wrap, and before a forced break. Lines as in Chrome.
#[test]
fn an_inserted_control_after_spaces_has_no_line_of_its_own() {
    use WhiteSpace::{BreakSpaces, Normal, PreWrap};
    let lines = |text: &str, width, inserted, white_space| {
        let options = LayoutOptions::new(16.0)
            .width(width)
            .overflow_wrap(OverflowWrap::Normal)
            .white_space(white_space);
        let block = with_controls(text, inserted, &options);
        let of = |line: &Line| {
            text[line.range.clone()].replace(|c: char| c.is_control() || c > '\u{2000}', "")
        };
        block.lines.iter().map(of).collect::<Vec<_>>()
    };
    let break_after = "\u{2066}wide \u{2069}\nb";
    let space_after = "\u{2066}wide \u{2069} b";
    for white_space in [Normal, PreWrap, BreakSpaces] {
        let of = |text, inserted| lines(text, 20.0, inserted, white_space);
        assert_eq!(of("\u{2066}wide \u{2069}", true), ["wide "]);
        assert_eq!(of(break_after, true), ["wide ", "b"]);
        assert_eq!(of(break_after, false), ["wide ", "", "b"]);
        assert_eq!(of("\u{2066}wide \u{2069}b", true), ["wide ", "b"]);
        let nested = "\u{2066}a \u{2067}b \u{2069}\u{2069} c";
        match white_space {
            // Each space can end a line.
            BreakSpaces => {
                assert_eq!(of(space_after, true), ["wide ", " b"]);
                assert_eq!(of(nested, true), ["a ", "b  ", "c"]);
            }
            _ => {
                assert_eq!(of(space_after, true), ["wide  ", "b"]);
                assert_eq!(of(nested, true), ["a ", "b  ", "c"]);
            }
        }
    }
    // A word that is cut leaves no line with only the space and the control.
    let options = LayoutOptions::new(16.0).width(12.0);
    assert_eq!(
        with_controls("\u{2066}II \u{2069}", true, &options)
            .lines
            .len(),
        1
    );
}

/// The text is aligned without the spaces. Positions as in Chrome.
#[test]
fn text_is_aligned_without_the_spaces_before_an_inserted_control() {
    let of = |text: &str, inserted, white_space| {
        let options = LayoutOptions::new(16.0)
            .width(12.0)
            .align(Align::Right)
            .white_space(white_space);
        ends(&with_controls(text, inserted, &options), text)[0]
    };
    let same = |a: (f32, f32), b: (f32, f32)| close(a.0, b.0) && close(a.1, b.1);
    let text = "\u{2066}I \u{2069}I";
    for white_space in [WhiteSpace::Normal, WhiteSpace::PreWrap] {
        assert!(same(of(text, true, white_space), (6.56, 12.0)));
    }
    assert!(same(of(text, true, WhiteSpace::BreakSpaces), (2.41, 7.84)));
    // An ellipsis comes right after the text, too.
    let text = "\u{2066}II \u{2069} IIIIIIIII";
    let options = LayoutOptions::new(16.0).width(40.0).no_wrap("…");
    let cut = with_controls(text, true, &options.clone().width(29.0));
    assert!(cut.lines[0].ellipsis);
    assert_eq!(&text[cut.lines[0].content.clone()], "\u{2066}II");
}

/// The edge of a box around the element stays with the last visible character.
#[test]
fn a_box_over_an_inserted_control_ends_at_its_text() {
    let text = "\u{2067}I \u{2069} I";
    let base = Style::new(noto(), 16.0);
    let to = text.len() - 1;
    let of = |inserted: bool| {
        let spans = [Span::text(0..text.len(), base).inserted_controls(inserted)];
        let options = LayoutOptions::new(16.0).width(16.0);
        let block = layout_spans(text, &base, &spans, &[padded(0..to)], &options).unwrap();
        let line = &block.lines[0];
        (line.width, line.boxes[0].right.is_some(), block.lines.len())
    };
    let (width, ends, lines) = of(true);
    assert!(close(width, 15.44) && ends && lines == 2, "{width}");
    // In the text, the control is the last character that shows.
    assert!(!of(false).1);
}
