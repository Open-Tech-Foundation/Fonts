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
    Align, DecorationBreak, InlineBox, InlineEdge, Layout, LayoutOptions, Line, LineOptions,
    OverflowWrap, Paragraph, Span, Style, layout, layout_spans,
};
use otf_fonts_shape::Shaper;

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
