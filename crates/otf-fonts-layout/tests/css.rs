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
    Align, InlineBox, InlineEdge, Layout, LayoutOptions, Line, OverflowWrap, Span, Style, layout,
    layout_spans,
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
