//! Paragraphs prepared once and laid out one line at a time (D40).

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
// `missing` lists ranges; one is not meant as its numbers.
#![allow(clippy::single_range_in_vec_init)]

use std::sync::OnceLock;

use otf_fonts_core::{Font, GlyphId, Tag, Variations};
use otf_fonts_layout::{
    Align, Atom, BaselineShift, DecorationBreak, EdgeSide, Error, InlineBox, InlineEdge,
    LayoutOptions, Line, LineHeight, LineLayout, LineOptions, OverflowWrap, Paragraph, Span, Style,
    WordBreak, layout_spans,
};
use otf_fonts_shape::{Direction, Feature, Shaper};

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
    options.overflow_wrap = OverflowWrap::Normal;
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

// ----- Content widths -----

/// The min- and max-content widths, checked against the block laid out at
/// width 0 (where the breaks of `BreakWord` do not count) and without a
/// width.
fn content_widths(
    text: &str,
    base: &Style<'_>,
    spans: &[Span<'_>],
    boxes: &[InlineBox],
    options: &LayoutOptions,
) -> (f32, f32) {
    let p = Paragraph::new(text, base, spans, boxes, options).unwrap();
    let (min, max) = (
        p.min_content_width().unwrap(),
        p.max_content_width().unwrap(),
    );
    let block = |options: &LayoutOptions| layout_spans(text, base, spans, boxes, options).unwrap();
    let mut counted = options.clone().width(0.0);
    if counted.overflow_wrap == OverflowWrap::BreakWord {
        counted.overflow_wrap = OverflowWrap::Normal;
    }
    assert_eq!(min, block(&counted).width, "{text:?}");
    let widest = block(options);
    // A negative indent can take the whole line back further than that.
    assert_eq!(max, widest.width.max(min), "{text:?}");
    // In them nothing overflows, and nothing wraps.
    let narrow = block(&options.clone().width(min));
    assert!(narrow.width <= min + 0.01, "{text:?}");
    let wide = block(&options.clone().width(max));
    assert_eq!(wide.lines.len(), widest.lines.len(), "{text:?}");
    assert!(min <= max, "{text:?}");
    (min, max)
}

/// [`content_widths`] of text in the base style.
fn plain_widths(text: &str, boxes: &[InlineBox], options: &LayoutOptions) -> (f32, f32) {
    let spans = [Span::text(0..text.len(), base())];
    content_widths(text, &base(), &spans, boxes, options)
}

/// The width of `text` alone on a line.
fn width_of(text: &str) -> f32 {
    let p = paragraph(text, &[], &LayoutOptions::new(16.0));
    let laid = p.line(0, &LineOptions::default()).unwrap();
    laid.unwrap().line.width
}

/// Breaks only where `word_break` says.
fn whole_words() -> LayoutOptions {
    let mut options = LayoutOptions::new(16.0);
    options.overflow_wrap = OverflowWrap::Normal;
    options
}

#[test]
fn content_widths_are_the_widest_word_and_line() {
    let text = "The office waffled\nover fjords, slowly ";
    let (min, max) = plain_widths(text, &[], &whole_words());
    assert!(close(min, width_of("waffled")));
    // The space at the end hangs.
    assert!(close(max, width_of("over fjords, slowly")));
    // Where a word may break anywhere, the widest letter is enough.
    let (min, _) = plain_widths(text, &[], &LayoutOptions::new(16.0));
    assert!(close(min, width_of("w")));
    for text in [LATIN, MIXED, "مستشفيات السلام", "שלום עולם", "a\u{a0}b c"] {
        plain_widths(text, &[], &whole_words());
        plain_widths(text, &[], &LayoutOptions::new(16.0));
    }
    let empty = Paragraph::new("", &base(), &[], &[], &LayoutOptions::new(16.0)).unwrap();
    assert_eq!(empty.min_content_width(), Ok(0.0));
    assert_eq!(empty.max_content_width(), Ok(0.0));
}

#[test]
fn content_widths_without_wrapping_are_the_same() {
    let text = "one two three";
    let p = paragraph(text, &[], &LayoutOptions::new(16.0).no_wrap("…"));
    assert!(close(p.min_content_width().unwrap(), width_of(text)));
    assert_eq!(p.min_content_width(), p.max_content_width());
    // The most lines are for `layout`.
    let options = whole_words().max_lines(1, "…");
    let p = paragraph("a waffled", &[], &options);
    assert!(close(p.min_content_width().unwrap(), width_of("waffled")));
}

#[test]
fn content_widths_follow_word_break() {
    let path = format!(
        "{}/../../corpus/fonts/NotoSansJP-Subset.otf",
        env!("CARGO_MANIFEST_DIR")
    );
    let font = Font::from_bytes(std::fs::read(path).unwrap().into(), 0).unwrap();
    let japanese = [Shaper::new(&font, &Variations::new()).unwrap()];
    let base = Style::new(&japanese, 20.0);
    // Every character is an em wide.
    let text = "日本語の漢字、かな";
    let spans = [Span::text(0..text.len(), base)];
    let em = |word_break, overflow_wrap| {
        let mut options = whole_words().word_break(word_break);
        options.overflow_wrap = overflow_wrap;
        let (min, max) = content_widths(text, &base, &spans, &[], &options);
        assert!(close(max, 9.0 * 20.0));
        min / 20.0
    };
    // Between any two, but not before the comma.
    assert!(close(em(WordBreak::Normal, OverflowWrap::Normal), 2.0));
    // Only after it.
    assert!(close(em(WordBreak::KeepAll, OverflowWrap::Normal), 7.0));
    assert!(close(em(WordBreak::KeepAll, OverflowWrap::BreakWord), 7.0));
    assert!(close(em(WordBreak::KeepAll, OverflowWrap::Anywhere), 1.0));

    let words = |b| plain_widths("waffled on", &[], &whole_words().word_break(b)).0;
    assert!(close(words(WordBreak::BreakAll), width_of("w")));
    assert!(close(words(WordBreak::KeepAll), width_of("waffled")));
    assert!(close(words(WordBreak::Normal), width_of("waffled")));
}

#[test]
fn content_widths_count_the_edges_on_each_line() {
    let text = "aa bbbb cc";
    let side = |padding| InlineEdge::new(0.0, 1.0, padding);
    let boxed = |mode| {
        let outer = InlineBox::new(0..text.len()).edges(side(4.0), side(9.0));
        let inner = InlineBox::new(3..10).edges(side(2.0), side(2.0));
        [outer.decoration_break(mode), inner]
    };
    let edges = 5.0 + 10.0;
    // Both edges of the clone on every line, with the inner box's first.
    let (min, max) = plain_widths(text, &boxed(DecorationBreak::Clone), &whole_words());
    assert!(close(min, width_of("bbbb") + edges + 3.0));
    assert!(close(max, width_of(text) + edges + 6.0));
    // Once: the widest word has one edge of the inner box.
    let (min, same) = plain_widths(text, &boxed(DecorationBreak::Slice), &whole_words());
    let first = width_of("aa") + 5.0;
    let last = width_of("cc") + 10.0 + 3.0;
    assert!(close(min, first.max(width_of("bbbb") + 3.0).max(last)));
    assert_eq!(same, max);
}

#[test]
fn content_widths_count_the_indent_on_the_first_line() {
    let text = "ab waffled";
    let widths = |indent| plain_widths(text, &[], &whole_words().indent(indent));
    let (min, max) = widths(0.0);
    assert!(close(min, width_of("waffled")));
    // Too small to matter to the short first word, then not.
    assert_eq!(widths(5.0).0, min);
    let (wide, wide_max) = widths(100.0);
    assert!(close(wide, width_of("ab") + 100.0));
    assert!(close(wide_max, max + 100.0));
    // Room for the first word before the edge.
    let (hanging, hanging_max) = widths(-40.0);
    assert_eq!(hanging, min);
    // The whole line is less wide than its second word then, as in Chrome.
    assert!(max - 40.0 < min);
    assert_eq!(hanging_max, min);
    assert!(close(widths(-10.0).1, max - 10.0));
    // Right to left the same.
    let hebrew = "של עולמות";
    let (min, max) = plain_widths(hebrew, &[], &whole_words().indent(100.0));
    assert!(close(min, width_of("של") + 100.0));
    assert!(close(max, width_of(hebrew) + 100.0));
}

#[test]
fn content_widths_count_objects_and_styles() {
    let text = "a \u{fffc} big";
    let big = Style::new(stack(), 40.0);
    let spans = [
        Span::text(0..2, base()),
        Span::atom(2..5, Atom::new(33.0, 10.0, 0.0)),
        Span::text(5..6, base()),
        Span::text(6..9, big),
    ];
    let widths = |options: &LayoutOptions| content_widths(text, &base(), &spans, &[], options);
    let (min, max) = widths(&whole_words());
    let word = width_of("big") * 2.5;
    assert!(close(min, word));
    let space = width_of("a a") - 2.0 * width_of("a");
    assert!(close(max, width_of("a") + 2.0 * space + 33.0 + word));
    // An object is never divided.
    assert!(close(widths(&LayoutOptions::new(16.0)).0, 33.0));
}

// ----- `overflow-wrap` -----

const WRAPS: [OverflowWrap; 3] = [
    OverflowWrap::Normal,
    OverflowWrap::Anywhere,
    OverflowWrap::BreakWord,
];

#[test]
fn only_anywhere_makes_the_smallest_width_smaller() {
    let min = |text: &str, boxes: &[InlineBox], options: &LayoutOptions| {
        WRAPS.map(|w| plain_widths(text, boxes, &options.clone().overflow_wrap(w)).0)
    };
    let options = LayoutOptions::new(16.0);
    // CSS Text 3: the widest word, but for `anywhere` the widest letter.
    let text = "an office waffled";
    let word = width_of("waffled");
    let [normal, anywhere, break_word] = min(text, &[], &options);
    assert!(close(normal, word) && close(break_word, word));
    assert!(close(anywhere, width_of("w")));

    // The breaks of `word-break` count for all three.
    let all = options.clone().word_break(WordBreak::BreakAll);
    let [normal, anywhere, break_word] = min(text, &[], &all);
    assert!(close(normal, width_of("w")));
    assert_eq!([anywhere, break_word], [normal; 2]);

    // With the edges of a cloned box on every line, and the indent.
    let side = InlineEdge::new(0.0, 1.0, 4.0);
    let boxed = [InlineBox::new(0..text.len())
        .edges(side, side)
        .decoration_break(DecorationBreak::Clone)];
    let [normal, anywhere, break_word] = min(text, &boxed, &options);
    assert!(close(normal, word + 10.0) && close(break_word, word + 10.0));
    assert!(close(anywhere, width_of("w") + 10.0));
    let [normal, anywhere, break_word] = min(text, &[], &options.clone().indent(100.0));
    assert!(close(normal, width_of("an") + 100.0));
    assert_eq!(break_word, normal);
    assert!(close(anywhere, width_of("a") + 100.0));

    // Joined text too, whose letters are narrower or wider apart.
    let [normal, anywhere, break_word] = min("مستشفيات", &[], &options);
    assert_eq!(break_word, normal);
    assert!(anywhere < normal / 2.0);

    // The widest line has no break inside a word in any of them.
    let max = WRAPS.map(|w| plain_widths(text, &[], &options.clone().overflow_wrap(w)).1);
    assert_eq!(max, [max[0]; 3]);
}

#[test]
fn break_word_breaks_lines_as_anywhere() {
    let styled = "The supercalifragilistic waffle, e\u{301}e\u{301}e\u{301}e\u{301} مستشفيات";
    let mut broke = 0;
    for text in [LATIN, MIXED, styled, "日本語", "a\u{a0}b\nwaffled "] {
        let side = InlineEdge::new(1.0, 1.0, 2.0);
        let boxes = [InlineBox::new(0..text.len())
            .edges(side, side)
            .decoration_break(DecorationBreak::Clone)];
        for word_break in [WordBreak::Normal, WordBreak::BreakAll, WordBreak::KeepAll] {
            let options = LayoutOptions::new(16.0).word_break(word_break);
            let options = options.align(Align::Justify).max_lines(9, "…");
            let [normal, anywhere, break_word] =
                WRAPS.map(|w| paragraph(text, &boxes, &options.clone().overflow_wrap(w)));
            for width in [0.0, 11.0, 30.0, 47.0, 90.0, 400.0] {
                let got = lines(&break_word, &[width, width / 2.0]);
                assert_eq!(got, lines(&anywhere, &[width, width / 2.0]), "{text:?}");
                broke += usize::from(got != lines(&normal, &[width, width / 2.0]));

                let spans = [Span::text(0..text.len(), base())];
                let block = |w| {
                    let options = options.clone().width(width).overflow_wrap(w);
                    layout_spans(text, &base(), &spans, &boxes, &options).unwrap()
                };
                assert_eq!(
                    block(OverflowWrap::BreakWord),
                    block(OverflowWrap::Anywhere)
                );
            }
        }
    }
    assert!(broke > 20, "words that do not fit were tested: {broke}");
}

/// A paragraph can outlive its text, fonts and spans, move between threads and
/// be shared.
#[test]
fn an_owned_paragraph_can_be_kept() {
    fn kept<T: Send + Sync + 'static>(it: T) -> T {
        it
    }
    let lines = |p: &Paragraph<'_>, width: f32| {
        let mut lines = Vec::new();
        let mut at = 0;
        while let Some(laid) = p.line(at, &LineOptions::new(width)).unwrap() {
            at = laid.next;
            lines.push(laid);
        }
        lines
    };
    let (owned, want) = {
        let text = String::from("An office,\tשלום and السلام\u{fffc} waffles… 漢字");
        let stack: Vec<Shaper> = stack().to_vec();
        let features = vec![Feature::new(Tag::new(b"liga"), 0)];
        let language = String::from("tr");
        let base = Style::new(&stack, 16.0).language(&language);
        let object = text.find('\u{fffc}').unwrap();
        let spans = [
            Span::text(0..10, base.features(&features)).tag(7),
            Span::text(10..object, base.letter_spacing(0.5).word_spacing(2.0)),
            Span::atom(object..object + 3, Atom::new(20.0, 9.0, 1.0)),
            Span::text(object + 3..text.len(), Style::new(&stack[1..], 20.0)),
        ];
        let side = InlineEdge::new(0.0, 1.0, 2.0);
        let boxes = [InlineBox::new(3..object).edges(side, side)];
        // The ellipsis shapes with the fonts it kept.
        let mut options = LayoutOptions::new(16.0);
        options.ellipsis = Some("…".into());
        let p = Paragraph::new(&text, &base, &spans, &boxes, &options).unwrap();
        let want: Vec<_> = [0.0, 90.0, 1000.0].map(|w| lines(&p, w)).into();
        let cut = p.line(0, &LineOptions::new(60.0).last(true)).unwrap();
        assert_eq!(p.text(), text);
        (p.clone().into_owned(), (want, cut, text.clone()))
    };
    let (want, cut, text) = want;
    let owned = std::sync::Arc::new(kept(owned));
    let threads = [0.0, 90.0, 1000.0].map(|width| {
        let p = owned.clone();
        std::thread::spawn(move || {
            let mut lines = Vec::new();
            let mut at = 0;
            while let Some(laid) = p.line(at, &LineOptions::new(width)).unwrap() {
                at = laid.next;
                lines.push(laid);
            }
            lines
        })
    });
    let got: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(got, want);
    let last = LineOptions::new(60.0).last(true);
    assert_eq!(owned.line(0, &last).unwrap(), cut);
    assert!(cut.unwrap().line.ellipsis);
    assert_eq!(owned.text(), text);
    // Again changes nothing, and an empty text can be owned too.
    let again = (*owned).clone().into_owned();
    assert_eq!(lines(&again, 90.0), want[1]);
    let base = Style::new(&[], 16.0);
    let none = Paragraph::new(
        "",
        &Style::new(stack(), 16.0),
        &[],
        &[],
        &LayoutOptions::new(16.0),
    );
    assert_eq!(
        none.unwrap()
            .into_owned()
            .line(0, &LineOptions::new(9.0))
            .unwrap(),
        None
    );
    assert!(Paragraph::new("", &base, &[], &[], &LayoutOptions::new(16.0)).is_err());
}
