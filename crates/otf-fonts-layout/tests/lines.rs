//! Paragraphs prepared once and laid out one line at a time (D40).

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
// `missing` lists ranges; one is not meant as its numbers.
#![allow(clippy::single_range_in_vec_init)]

use std::sync::OnceLock;

use otf_fonts_core::{Font, GlyphId, Variations};
use otf_fonts_layout::{
    Align, Atom, BaselineShift, DecorationBreak, EdgeSide, Error, InlineBox, InlineEdge,
    LayoutOptions, Line, LineHeight, LineLayout, LineOptions, Paragraph, Span, Style, WordBreak,
    layout_spans,
};
use otf_fonts_shape::{Direction, Shaper};

/// Cantarell, then Tamil, Arabic and Hebrew as fallbacks.
fn stack() -> &'static [Shaper] {
    static STACK: OnceLock<Vec<Shaper>> = OnceLock::new();
    STACK.get_or_init(|| {
        [
            "Cantarell-VF.otf",
            "NotoSansTamil-Regular.ttf",
            "NotoSansArabic-Regular.ttf",
            "NotoSansHebrew-Regular.ttf",
        ]
        .iter()
        .map(|name| {
            let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
            let font = Font::from_bytes(std::fs::read(&path).unwrap().into(), 0).unwrap();
            Shaper::new(&font, &Variations::new()).unwrap()
        })
        .collect()
    })
}

fn base() -> Style<'static> {
    Style::new(stack(), 16.0)
}

/// `text` in the base style, with `boxes`.
fn paragraph<'a>(text: &'a str, boxes: &[InlineBox], options: &LayoutOptions) -> Paragraph<'a> {
    let spans = [Span::text(0..text.len(), base())];
    Paragraph::new(text, &base(), &spans, boxes, options).unwrap()
}

fn line(p: &Paragraph<'_>, at: usize, width: f32) -> LineLayout {
    p.line(at, &LineOptions::new(width)).unwrap().unwrap()
}

/// Every line, each in the next of `widths`, over and over.
fn lines(p: &Paragraph<'_>, widths: &[f32]) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let (mut at, mut top) = (0, 0.0);
    for &width in widths.iter().cycle() {
        let options = LineOptions::new(width).at(0.0, top);
        let Some(laid) = p.line(at, &options).unwrap() else {
            break;
        };
        assert_eq!(laid.line.range, at..laid.next, "lines tile the text");
        at = laid.next;
        top += laid.line.height;
        out.push(laid.line);
    }
    assert_eq!(at, p.text().len());
    out
}

fn contents<'t>(text: &'t str, lines: &[Line]) -> Vec<&'t str> {
    lines.iter().map(|l| &text[l.content.clone()]).collect()
}

fn ids(line: &Line) -> Vec<GlyphId> {
    let glyphs = line.runs.iter().flat_map(|r| &r.glyphs);
    glyphs.map(|g| g.id).collect()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-2
}

const LATIN: &str = "The office staff waffled over five different fjords before breakfast.";
const MIXED: &str =
    "Invoice 1042 for שלום עולם (12.50) and مرحبا بالعالم, paid in full\nשורה 2: total 42 שח.";

#[test]
fn equal_widths_match_layout() {
    // Styles, shifts, an object and nested boxes, over several lines.
    let text = format!("{MIXED} \u{fffc} {LATIN}");
    let object = text.find('\u{fffc}').unwrap();
    let small = Style::new(stack(), 11.0)
        .baseline_shift(BaselineShift::Super)
        .line_height(LineHeight::Relative(1.5));
    let spans = [
        Span::text(0..8, base()),
        Span::text(8..30, small),
        Span::text(30..object, base()),
        Span::atom(object..object + 3, Atom::new(30.0, 25.0, 4.0)),
        Span::text(object + 3..text.len(), base().letter_spacing(0.5)),
    ];
    let side = InlineEdge::new(1.0, 1.0, 3.0);
    let boxes = [
        InlineBox::new(4..text.len() - 2)
            .edges(side, side)
            .decoration_break(DecorationBreak::Clone),
        InlineBox::new(object - 9..object + 20).edges(side, side),
    ];
    for align in [
        Align::Start,
        Align::End,
        Align::Center,
        Align::Justify,
        Align::Right,
    ] {
        for (width, indent) in [(60.0, 0.0), (150.0, 24.0), (333.0, -10.0)] {
            let options = LayoutOptions::new(16.0).align(align).indent(indent);
            let p = Paragraph::new(&text, &base(), &spans, &boxes, &options).unwrap();
            let options = options.width(width);
            let block = layout_spans(&text, &base(), &spans, &boxes, &options).unwrap();
            assert!(block.lines.len() > 2);
            assert_eq!(lines(&p, &[width]), block.lines, "{align:?} {width}");
        }
    }
}

#[test]
fn every_line_can_have_its_own_width() {
    for (text, justify) in [(LATIN, false), (LATIN, true), (MIXED, false), (MIXED, true)] {
        let mut options = LayoutOptions::new(16.0);
        if justify {
            options = options.align(Align::Justify);
        }
        let p = paragraph(text, &[], &options);
        let widths = [120.0, 300.0, 77.0, 210.0];
        let got = lines(&p, &widths);
        assert!(got.len() > 2);
        for (l, width) in got.iter().zip(widths.iter().cycle()) {
            assert!(l.width <= width + 0.01);
            // The same as this line of a paragraph all in this width.
            let alone = line(&p, l.range.start, *width).line;
            assert_eq!(alone.range, l.range);
            assert_eq!(alone.runs.len(), l.runs.len());
            assert_eq!(alone.x, l.x);
            // The next word did not fit.
            if !text[l.range.clone()].ends_with('\n') && l.range.end < text.len() {
                let word = text[l.range.end..].split_whitespace().next().unwrap();
                let end = l.range.end + word.len();
                let more = paragraph(&text[l.range.start..end], &[], &LayoutOptions::new(16.0));
                let more = more.line(0, &LineOptions::default()).unwrap().unwrap();
                assert!(more.line.width > *width);
            }
            let last = l.range.end == text.len() || text[..l.range.end].ends_with('\n');
            if justify && !last && text[l.content.clone()].contains(' ') {
                assert!(close(l.width, *width), "justified in its own width");
            }
        }
    }
}

#[test]
fn a_line_can_be_tried_again_narrower() {
    // As beside a float: the first try is tall and reaches where there is
    // less room.
    let text = "small words and then one BIG word to end it";
    let big = text.find("BIG").unwrap();
    let spans = [
        Span::text(0..big, base()),
        Span::text(big..big + 3, Style::new(stack(), 48.0)),
        Span::text(big + 3..text.len(), base()),
    ];
    let options = LayoutOptions::new(16.0).align(Align::End);
    let p = Paragraph::new(text, &base(), &spans, &[], &options).unwrap();
    let wide = line(&p, 0, 280.0);
    let narrow = line(&p, 0, 150.0);
    assert!(wide.next > big && narrow.next < big);
    // Each is as tall as what is on it.
    assert!(wide.line.height > 2.0 * narrow.line.height);
    assert!(close(narrow.line.x + narrow.line.width, 150.0));
    // Trying changed nothing.
    assert_eq!(line(&p, 0, 280.0), wide);
    assert_eq!(line(&p, 0, 150.0), narrow);
    // The next line goes on from the one that was kept.
    assert_eq!(line(&p, narrow.next, 280.0).line.range.start, narrow.next);
}

#[test]
fn lines_are_placed_where_asked() {
    let p = paragraph(LATIN, &[], &LayoutOptions::new(16.0));
    let at = |x, top| {
        let options = LineOptions::new(200.0).at(x, top);
        p.line(0, &options).unwrap().unwrap().line
    };
    let (origin, moved) = (at(0.0, 0.0), at(50.0, 30.0));
    assert_eq!(moved.x, 50.0);
    assert_eq!(moved.top, 30.0);
    assert!(close(moved.baseline, origin.baseline + 30.0));
    for (a, b) in origin.runs[0].glyphs.iter().zip(&moved.runs[0].glyphs) {
        assert!(close(a.x + 50.0, b.x) && close(a.y + 30.0, b.y));
    }
    // Tab stops are the block's, not the line's.
    let p = paragraph("a\tb", &[], &LayoutOptions::new(16.0));
    let b_at = |x| {
        let options = LineOptions::new(500.0).at(x, 0.0);
        p.line(0, &options).unwrap().unwrap().line.runs[0].glyphs[2].x
    };
    assert!(close(b_at(0.0), b_at(9.0)));
}

#[test]
fn right_to_left_lines_start_on_the_right_of_their_own_width() {
    let text = "שלום עולם זה טקסט ארוך עם מספר 42 בפנים";
    let p = paragraph(text, &[], &LayoutOptions::new(16.0));
    let widths = [100.0, 70.0, 130.0];
    let got = lines(&p, &widths);
    assert!(got.len() > 2);
    for (l, width) in got.iter().zip(widths.iter().cycle()) {
        assert_eq!(l.direction, Direction::RightToLeft);
        assert!(close(l.x + l.width, *width));
        // The first letter is the rightmost glyph.
        let glyphs = || l.runs.iter().flat_map(|r| &r.glyphs);
        let first = glyphs()
            .find(|g| g.cluster as usize == l.range.start)
            .unwrap();
        assert!(glyphs().all(|g| g.x <= first.x));
    }
}

#[test]
fn mixed_bidi_reorders_on_each_line() {
    // One embedded Hebrew phrase, broken inside: each part is reordered on
    // its own line, the first words first.
    let text = "abc שלום עולם def";
    let p = paragraph(text, &[], &LayoutOptions::new(16.0));
    let whole = line(&p, 0, 1000.0).line;
    let break_at = text.find("עולם").unwrap();
    let width = whole.width - 60.0;
    let got = lines(&p, &[width, 1000.0]);
    assert_eq!(contents(text, &got), ["abc שלום", "עולם def"]);
    let levels = |l: &Line| l.runs.iter().map(|r| r.level).collect::<Vec<_>>();
    // On one line the phrase is one run; the space at the break goes back to
    // the paragraph's level.
    assert_eq!(levels(&whole), [0, 1, 0]);
    assert_eq!(levels(&got[0]), [0, 1]);
    assert_eq!(levels(&got[1]), [1, 0]);
    assert_eq!(got[1].runs[0].range.start, break_at);
    assert_eq!(got[1].runs[0].glyphs[0].x, 0.0);
}

#[test]
fn arabic_stays_joined_across_a_break() {
    // Narrower than the word: it breaks between letters, which keep their
    // joined forms, as in CSS.
    let text = "مستشفيات";
    let p = paragraph(text, &[], &LayoutOptions::new(16.0));
    let whole = line(&p, 0, 1000.0).line;
    let got = lines(&p, &[whole.width * 0.6, whole.width * 0.3]);
    assert!(got.len() > 2);
    let mut apart: Vec<GlyphId> = Vec::new();
    for l in got.iter().rev() {
        apart.extend(ids(l));
    }
    assert_eq!(apart, ids(&whole));
}

#[test]
fn a_ligature_at_a_break_comes_apart() {
    let text = "xxfixx";
    let options = LayoutOptions::new(16.0).word_break(WordBreak::BreakAll);
    let p = paragraph(text, &[], &options);
    let whole = line(&p, 0, 1000.0).line;
    assert_eq!(ids(&whole).len(), 5, "`fi` is one glyph");
    let one = |text| ids(&line(&paragraph(text, &[], &options), 0, 1000.0).line);
    // Room for `xx`, then for nothing: the line takes one letter.
    let xx = line(&paragraph("xx", &[], &options), 0, 1000.0).line.width;
    let got = lines(&p, &[xx + 0.5, 0.0, 1000.0]);
    assert_eq!(contents(text, &got), ["xx", "f", "ixx"]);
    assert_eq!(ids(&got[1]), one("f"));
    assert_eq!(ids(&got[2]), one("ixx"));
    // In another width it is whole again.
    assert_eq!(line(&p, 0, 1000.0).line, whole);
    assert_eq!(ids(&line(&p, 2, 1000.0).line), one("fixx"));
}

#[test]
fn cloned_boxes_take_room_on_every_line() {
    let side = InlineEdge::new(2.0, 1.0, 5.0);
    let boxes = [
        InlineBox::new(4..60)
            .edges(side, side)
            .decoration_break(DecorationBreak::Clone),
        InlineBox::new(11..40).edges(side, side),
    ];
    let p = paragraph(LATIN, &boxes, &LayoutOptions::new(16.0));
    let widths = [150.0, 90.0, 220.0];
    let got = lines(&p, &widths);
    assert!(got.len() > 3);
    let mut sliced = Vec::new();
    for (l, width) in got.iter().zip(widths.iter().cycle()) {
        assert!(l.width <= width + 0.01);
        for f in &l.boxes {
            let sides: Vec<EdgeSide> = f.edges().map(|e| e.side).collect();
            if f.index == 0 {
                assert_eq!(sides, [EdgeSide::Start, EdgeSide::End]);
            } else {
                sliced.extend(sides);
            }
        }
        let shown =
            |b: &InlineBox| b.range.start.max(l.content.start) < b.range.end.min(l.content.end);
        let want: Vec<usize> = (0..2).filter(|&i| shown(&boxes[i])).collect();
        let on: Vec<usize> = l.boxes.iter().map(|f| f.index).collect();
        assert_eq!(on, want, "outer before inner");
    }
    assert_eq!(sliced, [EdgeSide::Start, EdgeSide::End]);
}

#[test]
fn boxes_are_found_from_any_line() {
    // Lines taken backwards have the same boxes.
    let boxes = [0..69, 4..40, 4..10, 11..16, 30..40, 41..50].map(InlineBox::new);
    let p = paragraph(LATIN, &boxes, &LayoutOptions::new(16.0));
    let forwards = lines(&p, &[100.0]);
    for l in forwards.iter().rev() {
        assert_eq!(line(&p, l.range.start, 100.0).line.boxes, l.boxes);
    }
}

#[test]
fn the_caller_picks_the_line_with_the_ellipsis() {
    let mut options = LayoutOptions::new(16.0);
    options.ellipsis = Some("…".to_owned());
    let p = paragraph(LATIN, &[], &options);
    let first = line(&p, 0, 150.0);
    let last = LineOptions::new(150.0).last(true);
    let cut = p.line(first.next, &last).unwrap().unwrap();
    assert!(cut.truncated && cut.line.ellipsis && !first.truncated);
    assert!(cut.line.runs.last().unwrap().ellipsis);
    assert!(cut.line.width <= 150.01);
    // It covers the same text as the line without, and draws less of it.
    let full = line(&p, first.next, 150.0);
    assert_eq!(cut.line.range, full.line.range);
    assert!(cut.line.content.end <= full.line.content.end);

    // As `max_lines` does it.
    let two = layout_spans(
        LATIN,
        &base(),
        &[Span::text(0..LATIN.len(), base())],
        &[],
        &options.clone().width(150.0).max_lines(2, "…"),
    )
    .unwrap();
    assert_eq!(
        two.lines[1].runs[0].glyphs.len(),
        cut.line.runs[0].glyphs.len()
    );
    assert_eq!(two.lines[1].content, cut.line.content);

    // Nothing follows: nothing is cut.
    let end = p.line(0, &LineOptions::new(5000.0).last(true)).unwrap();
    assert!(!end.as_ref().unwrap().truncated && !end.unwrap().line.ellipsis);
    // Without an ellipsis the text is cut and unmarked.
    let plain = paragraph(LATIN, &[], &LayoutOptions::new(16.0));
    let cut = plain.line(0, &last).unwrap().unwrap();
    assert!(cut.truncated && !cut.line.ellipsis);
    assert_eq!(cut.line.content, first.line.content);
}

#[test]
fn without_wrapping_each_line_is_cut_in_its_own_width() {
    let text = "one two three four\nfive six seven";
    let p = paragraph(text, &[], &LayoutOptions::new(16.0).no_wrap("…"));
    let cut = line(&p, 0, 70.0);
    assert!(cut.truncated && cut.line.ellipsis);
    assert_eq!(cut.next, 19);
    assert!(!line(&p, 0, 700.0).truncated);
    assert!(!line(&p, cut.next, 700.0).truncated);
}

#[test]
fn a_width_too_narrow_for_any_break() {
    // Between grapheme clusters, at least one a line.
    let text = "e\u{301}fi ab";
    let p = paragraph(text, &[], &LayoutOptions::new(16.0));
    let got = lines(&p, &[0.0]);
    assert_eq!(contents(text, &got), ["e\u{301}", "f", "i", "a", "b"]);
    // Or not inside words at all.
    let mut options = LayoutOptions::new(16.0);
    options.overflow_wrap = false;
    let p = paragraph(text, &[], &options);
    assert_eq!(contents(text, &lines(&p, &[0.0])), ["e\u{301}fi", "ab"]);
    assert!(line(&p, 0, 0.0).line.width > 0.0, "it overflows");
}

#[test]
fn the_first_line_is_indented() {
    let first = |text: &'static str, align, indent: f32| {
        let options = LayoutOptions::new(16.0).align(align).indent(indent);
        let p = paragraph(text, &[], &options);
        let l = line(&p, 0, 200.0);
        let next = line(&p, l.next, 200.0);
        (l.line, next.line)
    };
    let (plain, _) = first(LATIN, Align::Start, 0.0);
    let (l, next) = first(LATIN, Align::Start, 40.0);
    assert_eq!((l.x, next.x), (40.0, 0.0));
    assert!(l.x + l.width <= 200.01 && l.content.end <= plain.content.end);
    let (l, _) = first(LATIN, Align::Start, -40.0);
    assert_eq!(l.x, -40.0);
    assert!(l.content.end >= plain.content.end);
    let (l, _) = first(LATIN, Align::Justify, 40.0);
    assert!(close(l.x, 40.0) && close(l.x + l.width, 200.0));
    let (l, _) = first(LATIN, Align::Center, 40.0);
    assert!(close(l.x - 40.0, 200.0 - l.x - l.width));
    // Right to left, on the right.
    let hebrew = "שלום עולם זה טקסט ארוך עם מספר בפנים ועוד";
    let (l, next) = first(hebrew, Align::Start, 40.0);
    assert!(close(l.x + l.width, 160.0) && close(next.x + next.width, 200.0));

    // The whole block: only the first line of the text, and as wide as it
    // with its indent.
    let text = "wide first line\nshort";
    let spans = [Span::text(0..text.len(), base())];
    let options = LayoutOptions::new(16.0).indent(30.0);
    let block = layout_spans(text, &base(), &spans, &[], &options).unwrap();
    assert_eq!(block.lines[0].x, 30.0);
    assert_eq!(block.lines[1].x, 0.0);
    assert!(close(block.width, block.lines[0].width + 30.0));
}

#[test]
fn hard_breaks_end_lines() {
    let p = paragraph("a\n\nb\n", &[], &LayoutOptions::new(16.0));
    let got = lines(&p, &[100.0]);
    let ranges: Vec<_> = got.iter().map(|l| l.range.clone()).collect();
    assert_eq!(ranges, [0..2, 2..3, 3..5]);
    assert!(p.line(5, &LineOptions::default()).unwrap().is_none());

    let empty = Paragraph::new("", &base(), &[], &[], &LayoutOptions::new(16.0)).unwrap();
    assert!(empty.line(0, &LineOptions::new(10.0)).unwrap().is_none());
}

#[test]
fn missing_text_is_reported_by_line() {
    let text = "aa ሀ bb ሀ";
    let p = paragraph(text, &[], &LayoutOptions::new(16.0));
    let first = line(&p, 0, 45.0);
    assert_eq!(first.missing, [3..6]);
    assert_eq!(line(&p, first.next, 100.0).missing, [10..13]);
}

#[test]
fn bad_places_and_widths_are_errors() {
    let p = paragraph("aéb", &[], &LayoutOptions::new(16.0));
    let fails = |at, options: LineOptions| p.line(at, &options).unwrap_err();
    assert_eq!(fails(2, LineOptions::new(9.0)), Error::InvalidPosition(2));
    assert_eq!(fails(5, LineOptions::new(9.0)), Error::InvalidPosition(5));
    assert_eq!(fails(0, LineOptions::new(-1.0)), Error::InvalidWidth(-1.0));
    let far = LineOptions::new(9.0).at(f32::INFINITY, 0.0);
    assert_eq!(fails(0, far), Error::InvalidSpacing(f32::INFINITY));
    let options = LayoutOptions::new(16.0).indent(f32::INFINITY);
    let spans = [Span::text(0..1, base())];
    assert_eq!(
        Paragraph::new("a", &base(), &spans, &[], &options).unwrap_err(),
        Error::InvalidSpacing(f32::INFINITY)
    );
}

#[test]
fn a_paragraph_is_shared_across_threads() {
    fn shared<T: Send + Sync>(_: &T) {}
    let p = paragraph(MIXED, &[], &LayoutOptions::new(16.0));
    shared(&p);
    let want = lines(&p, &[90.0, 140.0]);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| assert_eq!(lines(&p, &[90.0, 140.0]), want));
        }
    });
}
