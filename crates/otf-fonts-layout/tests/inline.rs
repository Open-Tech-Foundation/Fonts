//! Inline boxes as CSS sets them (D38): baseline shift (text and atoms),
//! line height from a span's first font, nested inline boxes, and
//! `word-break`; and a language per span and boxes cloned on every line
//! (D39).

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::OnceLock;

use otf_fonts_core::{Font, Metrics, Variations};
use otf_fonts_layout::{
    Align, Atom, BaselineShift, BoxFragment, BoxProblem, DecorationBreak, EdgeSide, Error,
    InlineBox, InlineEdge, Layout, LayoutOptions, Line, LineHeight, OBJECT_REPLACEMENT,
    OverflowWrap, Span, SpanProblem, Style, WordBreak, layout, layout_spans,
};
use otf_fonts_shape::Shaper;

fn font(name: &str) -> Font {
    let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
    Font::from_bytes(std::fs::read(&path).unwrap().into(), 0).unwrap()
}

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
        .map(|name| Shaper::new(&font(name), &Variations::new()).unwrap())
        .collect()
    })
}

fn metrics(i: usize, size: f32) -> Metrics {
    stack()[i].font().metrics(size).unwrap()
}

/// The paragraph style: 16 units with 24-unit lines (Tailwind's
/// `text-base leading-6`).
fn base() -> Style<'static> {
    Style::new(stack(), 16.0).line_height(LineHeight::Fixed(24.0))
}

fn spans_layout(text: &str, spans: &[Span<'_>], options: &LayoutOptions) -> Layout {
    layout_spans(text, &base(), spans, &[], options).unwrap()
}

/// Two spans: "ab " in the base style and "cd" in `style`.
fn two(style: Style<'static>) -> (String, Vec<Span<'static>>) {
    let text = "ab cd".to_owned();
    let spans = vec![Span::text(0..3, base()), Span::text(3..5, style).tag(1)];
    (text, spans)
}

fn run_of(line: &Line, span: usize) -> &otf_fonts_layout::PositionedRun {
    line.runs.iter().find(|r| r.span == Some(span)).unwrap()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

// ----- Baseline shift -----

#[test]
fn super_and_sub_shift_by_chromes_offsets_and_grow_the_line() {
    let options = LayoutOptions::new(16.0);
    let (text, plain) = two(base());
    let flat = &spans_layout(&text, &plain, &options).lines[0];
    assert!(close(flat.height, 24.0));

    for (shift, raise) in [
        (BaselineShift::Super, 16.0 / 3.0 + 1.0),
        (BaselineShift::Sub, -(16.0 / 5.0 + 1.0)),
        (BaselineShift::Length(7.5), 7.5),
        (BaselineShift::Length(-3.0), -3.0),
    ] {
        let (text, spans) = two(base().baseline_shift(shift));
        let line = &spans_layout(&text, &spans, &options).lines[0];
        let shifted = run_of(line, 1);
        let unshifted = run_of(line, 0);
        assert!(close(unshifted.baseline, line.baseline), "{shift:?}");
        assert!(close(line.baseline - shifted.baseline, raise), "{shift:?}");
        // Glyphs sit on the run's baseline.
        assert!(shifted.glyphs.iter().all(|g| close(g.y, shifted.baseline)));
        // Same size and line height as the strut: the line grows by the
        // shift, above for a raise and below for a drop.
        assert!(close(line.height, 24.0 + raise.abs()), "{shift:?}");
        let above = line.baseline - line.top;
        let flat_above = flat.baseline - flat.top;
        assert!(close(above - flat_above, raise.max(0.0)), "{shift:?}");
    }
}

#[test]
fn sub_and_super_measure_from_the_base_size() {
    // A small superscript still rises by a third of the base size.
    let small = Style::new(stack(), 10.0)
        .line_height(LineHeight::Fixed(14.0))
        .baseline_shift(BaselineShift::Super);
    let (text, spans) = two(small);
    let line = &spans_layout(&text, &spans, &LayoutOptions::new(16.0)).lines[0];
    assert!(close(
        line.baseline - run_of(line, 1).baseline,
        16.0 / 3.0 + 1.0
    ));
}

#[test]
fn middle_centres_the_box_on_half_the_x_height() {
    let style = Style::new(stack(), 32.0).baseline_shift(BaselineShift::Middle);
    let (text, spans) = two(style);
    let line = &spans_layout(&text, &spans, &LayoutOptions::new(16.0)).lines[0];
    let big = metrics(0, 32.0);
    let x_height = metrics(0, 16.0).x_height.unwrap();
    let (a, d) = (big.ascent, -big.descent);
    let raise = x_height / 2.0 - (a - d) / 2.0;
    assert!(close(line.baseline - run_of(line, 1).baseline, raise));
    // The middle of the big text's box is half an x-height above the
    // line's baseline.
    let run = run_of(line, 1);
    let middle = run.baseline - (a - d) / 2.0;
    assert!(close(line.baseline - middle, x_height / 2.0));
}

#[test]
fn zero_line_height_superscripts_leave_the_line_alone() {
    // Tailwind's preflight sets `sup { line-height: 0 }`.
    let sup = base()
        .line_height(LineHeight::Fixed(0.0))
        .baseline_shift(BaselineShift::Super);
    let (text, spans) = two(sup);
    let line = &spans_layout(&text, &spans, &LayoutOptions::new(16.0)).lines[0];
    assert!(close(line.height, 24.0));
    assert!(run_of(line, 1).baseline < line.baseline);
}

#[test]
fn shifted_text_never_shapes_with_unshifted() {
    // "fi" forms a ligature; split by a shift, it cannot.
    let text = "fi";
    let joined = [Span::text(0..1, base()), Span::text(1..2, base()).tag(1)];
    let lig = spans_layout(text, &joined, &LayoutOptions::new(16.0));
    assert_eq!(lig.glyphs().count(), 1);
    let shifted = [
        Span::text(0..1, base()),
        Span::text(1..2, base().baseline_shift(BaselineShift::Super)),
    ];
    let apart = spans_layout(text, &shifted, &LayoutOptions::new(16.0));
    assert_eq!(apart.glyphs().count(), 2);
}

#[test]
fn ellipsis_and_strut_are_never_shifted() {
    // The base style's own shift is ignored, as CSS ignores vertical-align
    // on the root inline box.
    let base = base().baseline_shift(BaselineShift::Length(50.0));
    let text = "aaa bbb ccc";
    let spans = [Span::text(0..text.len(), base)];
    let options = LayoutOptions::new(16.0).width(60.0).max_lines(1, "…");
    let block = layout_spans(text, &base, &spans, &[], &options).unwrap();
    let line = &block.lines[0];
    let ellipsis = line.runs.iter().find(|r| r.ellipsis).unwrap();
    assert!(close(ellipsis.baseline, line.baseline));
    // The span's own shift does apply.
    let text_run = line.runs.iter().find(|r| !r.ellipsis).unwrap();
    assert!(close(line.baseline - text_run.baseline, 50.0));
}

// ----- Baseline shift on atoms -----

/// "a" then an atom: the layout and its one line.
fn with_atom(atom: Atom) -> Layout {
    let text = "a\u{FFFC}";
    let spans = [Span::text(0..1, base()), Span::atom(1..4, atom).tag(1)];
    spans_layout(text, &spans, &LayoutOptions::new(16.0))
}

#[test]
fn atoms_shift_by_the_text_rules_and_grow_the_line() {
    // A tall atom sets the top of the line, a deep one the bottom, so a
    // raise grows the line above and a drop below, by exactly the shift.
    let tall = Atom::new(12.0, 30.0, 0.0);
    let deep = Atom::new(12.0, 0.0, 30.0);
    for (shift, raise) in [
        (BaselineShift::Super, 16.0 / 3.0 + 1.0),
        (BaselineShift::Sub, -(16.0 / 5.0 + 1.0)),
        (BaselineShift::Length(10.0), 10.0),
        (BaselineShift::Length(-4.0), -4.0),
    ] {
        let atom = if raise > 0.0 { tall } else { deep };
        let flat = with_atom(atom);
        let block = with_atom(atom.baseline_shift(shift));
        let (flat, line) = (&flat.lines[0], &block.lines[0]);
        let placed = &line.atoms[0];
        assert!(close(line.baseline - placed.baseline, raise), "{shift:?}");
        assert!(close(line.height - flat.height, raise.abs()), "{shift:?}");
        // The atom's box stays inside the line box, which covers it.
        assert!(placed.baseline - placed.ascent >= line.top - 1e-3);
        assert!(placed.baseline + placed.descent <= line.top + line.height + 1e-3);
        assert!(
            close(line.ascent.max(line.descent), 30.0 + raise.abs()),
            "{shift:?}"
        );
        // Text stays on the line's baseline.
        assert!(close(run_of(line, 0).baseline, line.baseline));
    }
}

#[test]
fn middle_centres_an_atom_on_half_the_x_height_as_it_does_text() {
    let x_height = metrics(0, 16.0).x_height.unwrap();
    // An icon 16 high sitting on the baseline: its middle goes to half the
    // base font's x-height.
    let icon = Atom::new(16.0, 16.0, 0.0).baseline_shift(BaselineShift::Middle);
    let block = with_atom(icon);
    let (line, placed) = (&block.lines[0], &block.lines[0].atoms[0]);
    let middle = placed.baseline - (placed.ascent - placed.descent) / 2.0;
    assert!(close(line.baseline - middle, x_height / 2.0));
    assert!(close(line.baseline - placed.baseline, x_height / 2.0 - 8.0));

    // An atom with the ascent and descent of 32-unit text moves exactly as
    // that text does.
    let big = metrics(0, 32.0);
    let (a, d) = (big.ascent, -big.descent);
    let text = "ab cd\u{FFFC}";
    let spans = [
        Span::text(0..3, base()),
        Span::text(
            3..5,
            Style::new(stack(), 32.0).baseline_shift(BaselineShift::Middle),
        )
        .tag(1),
        Span::atom(
            5..8,
            Atom::new(10.0, a, d).baseline_shift(BaselineShift::Middle),
        )
        .tag(2),
    ];
    let line = &spans_layout(text, &spans, &LayoutOptions::new(16.0)).lines[0];
    assert!(close(line.atoms[0].baseline, run_of(line, 1).baseline));
}

#[test]
fn shifted_atoms_wrap_and_keep_their_edges() {
    // A shifted atom still breaks as one character and keeps its edges.
    let text = "aaa \u{FFFC} bbb";
    let atom = Atom::new(20.0, 10.0, 2.0).baseline_shift(BaselineShift::Super);
    let spans = [
        Span::text(0..4, base()),
        Span::atom(4..7, atom).tag(1),
        Span::text(7..text.len(), base()).tag(2),
    ];
    let boxes = [InlineBox::new(4..7).edges(edge(1.0, 1.0, 1.0), edge(1.0, 1.0, 1.0))];
    let options = LayoutOptions::new(16.0).width(width_of("aaa") + 2.0);
    let block = layout_spans(text, &base(), &spans, &boxes, &options).unwrap();
    let line = block.lines.iter().find(|l| !l.atoms.is_empty()).unwrap();
    let placed = &line.atoms[0];
    assert!(close(line.baseline - placed.baseline, 16.0 / 3.0 + 1.0));
    assert_eq!(line.boxes.len(), 1);
    let content = line.boxes[0].content_box();
    assert!(close(content.start, placed.x) && close(content.end, placed.x + 20.0));
}

#[test]
fn bad_atom_shifts_are_errors() {
    let text = "a\u{FFFC}";
    for v in [f32::NAN, f32::INFINITY] {
        let atom = Atom::new(4.0, 4.0, 0.0).baseline_shift(BaselineShift::Length(v));
        let spans = [Span::text(0..1, base()), Span::atom(1..4, atom)];
        let err = layout_spans(text, &base(), &spans, &[], &LayoutOptions::new(16.0)).unwrap_err();
        assert!(
            matches!(
                err,
                Error::InvalidSpan { index: 1, problem: SpanProblem::InvalidBaselineShift(x) }
                    if x.is_nan() == v.is_nan()
            ),
            "{err:?}"
        );
    }
}

// ----- Line height from the first font -----

#[test]
fn fallback_fonts_keep_a_fixed_line_height() {
    // Typeset's case: `leading-6` with Hebrew, which only the fourth font
    // has, gives lines of exactly 24 units.
    let text = "שלום עולם, זהו משפט ארוך שעובר על פני כמה שורות של טקסט";
    let style = base();
    let spans = [Span::text(0..text.len(), style)];
    let block = spans_layout(text, &spans, &LayoutOptions::new(16.0).width(120.0));
    assert!(block.lines.len() > 2);
    for line in &block.lines {
        assert!(line.runs.iter().any(|r| r.font == 3));
        assert!(close(line.height, 24.0), "{}", line.height);
    }
    assert!(close(block.height, 24.0 * block.lines.len() as f32));
    // The same through `layout`, and with a relative height.
    for line_height in [LineHeight::Fixed(24.0), LineHeight::Relative(1.5)] {
        let options = LayoutOptions::new(16.0)
            .width(120.0)
            .line_height(line_height);
        let block = layout(stack(), text, &options).unwrap();
        assert!(block.lines.iter().all(|l| close(l.height, 24.0)));
    }
    // The line still reports the Hebrew font's own extent.
    let hebrew = metrics(3, 16.0);
    let line = &block.lines[0];
    assert!(line.ascent >= hebrew.ascent - 1e-3);
}

#[test]
fn fallback_fonts_grow_a_normal_line() {
    // With `line-height: normal` the fonts the text uses count, as
    // browsers do: a Tamil line is as tall as the taller of Cantarell
    // (the first font) and Tamil, ascent, descent and gap each.
    let text = "தமிழ்";
    let base = Style::new(stack(), 20.0);
    let spans = [Span::text(0..text.len(), base)];
    let block = layout_spans(text, &base, &spans, &[], &LayoutOptions::new(20.0)).unwrap();
    let (c, t) = (metrics(0, 20.0), metrics(1, 20.0));
    let want = c.ascent.max(t.ascent) + (-c.descent).max(-t.descent) + c.line_gap.max(t.line_gap);
    assert!(
        close(block.lines[0].height, want),
        "{}",
        block.lines[0].height
    );
    assert!(want > c.line_height());
}

#[test]
fn fixed_line_height_boxes_use_the_first_font_of_each_span() {
    // A 32-unit Hebrew span with 40-unit lines: its box is centred on
    // Cantarell's ascent and descent at 32, not Hebrew's.
    let text = "ab שלום";
    let big = Style::new(stack(), 32.0).line_height(LineHeight::Fixed(40.0));
    let spans = [Span::text(0..3, base()), Span::text(3..text.len(), big)];
    let line = &spans_layout(text, &spans, &LayoutOptions::new(16.0)).lines[0];
    let (s, b) = (metrics(0, 16.0), metrics(0, 32.0));
    let box_of = |m: &Metrics, h: f32| {
        let (a, d) = (m.ascent, -m.descent);
        let above = (h - (a + d)) / 2.0 + a;
        (above, h - above)
    };
    let (sa, sb) = box_of(&s, 24.0);
    let (ba, bb) = box_of(&b, 40.0);
    assert!(close(line.height, sa.max(ba) + sb.max(bb)));
}

// ----- Inline boxes -----

fn edge(margin: f32, border: f32, padding: f32) -> InlineEdge {
    InlineEdge::new(margin, border, padding)
}

fn width_of(text: &str) -> f32 {
    let spans = [Span::text(0..text.len(), base())];
    spans_layout(text, &spans, &LayoutOptions::new(16.0)).width
}

/// One span in the base style, with each U+FFFC an atom 20 wide.
fn tile(text: &str) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut at = 0;
    for (i, object) in text.match_indices(OBJECT_REPLACEMENT) {
        if i > at {
            spans.push(Span::text(at..i, base()));
        }
        at = i + object.len();
        spans.push(Span::atom(i..at, Atom::new(20.0, 10.0, 0.0)));
    }
    if at < text.len() {
        spans.push(Span::text(at..text.len(), base()));
    }
    spans
}

/// `text` in the base style with `boxes`, checked by [`check_boxes`].
fn boxed(text: &str, boxes: &[InlineBox], options: &LayoutOptions) -> Layout {
    let block = layout_spans(text, &base(), &tile(text), boxes, options).unwrap();
    check_boxes(&block, boxes);
    block
}

/// Every line is as wide as its glyphs, atoms and edges; its fragments are
/// listed outer first, each inside the content of a fragment of the boxes
/// around it; and each edge is on the paragraph's side for it.
fn check_boxes(block: &Layout, boxes: &[InlineBox]) {
    for line in &block.lines {
        let glyphs: f32 = line
            .runs
            .iter()
            .flat_map(|r| &r.glyphs)
            .map(|g| g.advance)
            .sum();
        let atoms: f32 = line.atoms.iter().map(|a| a.width).sum();
        let edges: f32 = line
            .boxes
            .iter()
            .flat_map(BoxFragment::edges)
            .map(|e| e.edge.width())
            .sum();
        assert!(close(line.width, glyphs + atoms + edges), "{line:?}");
        let rtl = line.direction == otf_fonts_shape::Direction::RightToLeft;
        for (i, f) in line.boxes.iter().enumerate() {
            for e in f.edges() {
                assert_eq!(e.left, (e.side == EdgeSide::Start) != rtl);
            }
            assert!(f.left.as_ref().is_none_or(|e| e.left));
            assert!(f.right.as_ref().is_none_or(|e| !e.left));
            let range = &boxes[f.index].range;
            for (o, outer) in boxes.iter().enumerate() {
                let around = outer.range.start <= range.start
                    && outer.range.end >= range.end
                    && (outer.range != *range || o < f.index)
                    && o != f.index;
                if around {
                    assert!(
                        line.boxes[..i].iter().any(|g| {
                            let c = g.content_box();
                            g.index == o
                                && c.start <= f.x + 1e-3
                                && c.end >= f.margin_box().end - 1e-3
                        }),
                        "box {o} is around {} but not on the line: {:?}",
                        f.index,
                        line.boxes
                    );
                }
            }
        }
    }
}

/// Each line's fragments: the box, and its edges left to right.
fn fragments(block: &Layout) -> Vec<Vec<(usize, Vec<EdgeSide>)>> {
    let of = |f: &BoxFragment| (f.index, f.edges().map(|e| e.side).collect());
    block
        .lines
        .iter()
        .map(|l| l.boxes.iter().map(of).collect())
        .collect()
}

/// The extent of the glyphs of a line that came from `range`.
fn extent_of(line: &Line, range: std::ops::Range<usize>) -> std::ops::Range<f32> {
    line.runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .filter(|g| range.contains(&(g.cluster as usize)))
        .fold(f32::MAX..f32::MIN, |e, g| {
            e.start.min(g.x)..e.end.max(g.x + g.advance)
        })
}

const START: [EdgeSide; 1] = [EdgeSide::Start];
const END: [EdgeSide; 1] = [EdgeSide::End];
const BOTH: [EdgeSide; 2] = [EdgeSide::Start, EdgeSide::End];
const NONE: [EdgeSide; 0] = [];

#[test]
fn a_box_reports_each_layer_around_its_text() {
    let text = "ab cd ef";
    let boxes = [InlineBox::new(3..5).edges(edge(2.0, 1.0, 3.0), edge(4.0, 2.0, 5.0))];
    let line = &boxed(text, &boxes, &LayoutOptions::new(16.0)).lines[0];
    let glyphs = extent_of(line, 3..5);
    let f = &line.boxes[0];
    let same = |a: std::ops::Range<f32>, b: std::ops::Range<f32>| {
        assert!(
            close(a.start, b.start) && close(a.end, b.end),
            "{a:?} {b:?}"
        );
    };
    same(f.content_box(), glyphs.clone());
    same(f.padding_box(), glyphs.start - 3.0..glyphs.end + 5.0);
    same(f.border_box(), glyphs.start - 4.0..glyphs.end + 7.0);
    same(f.margin_box(), glyphs.start - 6.0..glyphs.end + 11.0);
    assert!(close(f.x, extent_of(line, 0..3).end));
    let s = f.left.as_ref().unwrap();
    assert_eq!(
        (s.margin(), s.border(), s.padding()),
        (s.x..s.x + 2.0, s.x + 2.0..s.x + 3.0, s.x + 3.0..s.x + 6.0)
    );
    // On the right, the padding is innermost: next to the text.
    let e = f.right.as_ref().unwrap();
    assert_eq!(e.padding(), e.x..e.x + 5.0);
    assert_eq!(e.border(), e.x + 5.0..e.x + 7.0);
    assert_eq!(e.margin(), e.x + 7.0..e.x + 11.0);
    assert_eq!(e.extent(), e.x..e.x + 11.0);
    // The text after starts after the end edge; the line holds all of it.
    assert!(close(extent_of(line, 5..8).start, f.margin_box().end));
    assert!(close(line.width, width_of(text) + 17.0));
}

#[test]
fn no_break_separates_an_edge_from_its_character() {
    // The start edge goes to the next line with "cd", not left behind.
    let text = "ab cd";
    let (wide, none) = (edge(0.0, 0.0, 10.0), InlineEdge::default());
    let options = LayoutOptions::new(16.0).width(width_of(text) + 1.0);
    let block = boxed(text, &[InlineBox::new(3..5).edges(wide, none)], &options);
    assert_eq!(fragments(&block), [vec![], vec![(0, BOTH.to_vec())]]);
    let line = &block.lines[1];
    assert!(close(line.boxes[0].x, 0.0));
    assert!(close(line.runs[0].glyphs[0].x, 10.0));

    // If the box starts with the space the line breaks at, it stays there.
    let options = options.width(width_of("ab") + 11.0);
    let block = boxed(text, &[InlineBox::new(2..5).edges(wide, none)], &options);
    let [start, end] = BOTH.map(|side| vec![(0, vec![side])]);
    assert_eq!(fragments(&block), [start, end]);
    assert!(close(block.lines[0].width, width_of("ab") + 10.0));

    // The end edge of "ab" stays on its line and pushes "cd" down.
    let block = boxed(text, &[InlineBox::new(0..3).edges(none, wide)], &options);
    assert_eq!(fragments(&block), [vec![(0, BOTH.to_vec())], vec![]]);
    // After "ab", before the hanging space.
    let line = &block.lines[0];
    assert!(close(line.boxes[0].content_box().end, width_of("ab")));
    assert!(close(line.width, width_of("ab") + 10.0));
}

#[test]
fn edges_follow_the_paragraph_direction() {
    let (start, end) = (edge(1.0, 2.0, 3.0), edge(4.0, 5.0, 6.0));
    // Right to left: the start edge is on the right of the box.
    let text = "שלום עולם";
    let boxes = [InlineBox::new(9..text.len()).edges(start, end)];
    let line = &boxed(text, &boxes, &LayoutOptions::new(16.0)).lines[0];
    let glyphs = extent_of(line, 9..text.len());
    let f = &line.boxes[0];
    let (e, s) = (f.left.as_ref().unwrap(), f.right.as_ref().unwrap());
    assert_eq!((e.side, s.side), (EdgeSide::End, EdgeSide::Start));
    assert!(close(s.x, glyphs.end) && close(e.x + 15.0, glyphs.start));
    // Margins outermost on both sides.
    assert_eq!(s.padding(), s.x..s.x + 3.0);
    assert_eq!(e.margin(), e.x..e.x + 4.0);

    // A Hebrew box in left-to-right text: start on its left, end on its
    // right, around the whole right-to-left word.
    let text = "ab שלום cd";
    let boxes = [InlineBox::new(3..11).edges(start, end)];
    let line = &boxed(text, &boxes, &LayoutOptions::new(16.0)).lines[0];
    let glyphs = extent_of(line, 3..11);
    let f = &line.boxes[0];
    let (s, e) = (f.left.as_ref().unwrap(), f.right.as_ref().unwrap());
    assert_eq!((s.side, e.side), (EdgeSide::Start, EdgeSide::End));
    assert!(close(s.x + 6.0, glyphs.start) && close(e.x, glyphs.end));
}

#[test]
fn a_box_pulled_apart_by_bidi_has_a_fragment_for_each_piece() {
    // The box holds "ab " and the first two Hebrew letters, which are drawn
    // at the right end of the word: the other two sit between.
    let text = "ab שלום cd";
    let boxes = [
        InlineBox::new(0..7).edges(edge(0.0, 1.0, 1.0), edge(0.0, 1.0, 2.0)),
        InlineBox::new(3..7).edges(edge(0.0, 0.0, 4.0), edge(0.0, 0.0, 5.0)),
    ];
    let line = &boxed(text, &boxes, &LayoutOptions::new(16.0)).lines[0];
    let sides = |f: &BoxFragment| (f.index, f.left.is_some(), f.right.is_some());
    let got: Vec<_> = line.boxes.iter().map(sides).collect();
    assert_eq!(got, [(0, true, false), (0, false, true), (1, true, true)]);
    let rest = line.runs.iter().find(|r| r.range == (7..11)).unwrap();
    let rest: f32 = rest.glyphs.iter().map(|g| g.advance).sum();
    let from = line.boxes[0].margin_box().end + rest;
    assert!(close(line.boxes[1].x, from));
    assert!(close(line.boxes[2].x, from));
    assert!(close(
        line.boxes[2].margin_box().end,
        line.boxes[1].content_box().end
    ));
}

#[test]
fn boxes_and_shaping() {
    let options = LayoutOptions::new(16.0);
    let count = |boxes: &[InlineBox]| boxed("fi", boxes, &options).glyphs().count();
    assert_eq!(count(&[InlineBox::new(0..2)]), 1, "around the ligature");
    let wide = edge(0.0, 0.0, 1.0);
    assert_eq!(count(&[InlineBox::new(1..2).edges(wide, wide)]), 2);
    // Without an edge too: a background must cover the `i` and only it.
    let block = boxed("of fi", &[InlineBox::new(4..5)], &options);
    let line = &block.lines[0];
    assert_eq!(line.boxes[0].content_box(), extent_of(line, 4..5));
    // Elsewhere, a box without edges leaves the shaping alone, inside a
    // span or not: Noto Sans's "AV" keeps its kerning.
    let path = "../otf-fonts-bundled/fonts/NotoSans-Regular.ttf";
    let path = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
    let noto = Font::from_bytes(std::fs::read(path).unwrap().into(), 0).unwrap();
    let noto = [Shaper::new(&noto, &Variations::new()).unwrap()];
    let style = Style::new(&noto, 16.0);
    let av = |boxes: &[InlineBox]| {
        layout_spans("AV", &style, &[Span::text(0..2, style)], boxes, &options).unwrap()
    };
    let (plain, edgeless) = (av(&[]), av(&[InlineBox::new(1..2)]));
    assert!(close(edgeless.width, plain.width));
    let split = av(&[InlineBox::new(1..2).edges(wide, wide)]);
    assert!(split.width - 2.0 > plain.width + 0.1, "kerned");
    // The box has a run of its own, still of the one span.
    let runs = &edgeless.lines[0].runs;
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().all(|r| r.span == Some(0)));
}

#[test]
fn boxes_hold_atoms_and_move_with_alignment() {
    let text = "a\u{FFFC}";
    let boxes = [InlineBox::new(1..4).edges(edge(2.0, 0.0, 0.0), edge(3.0, 0.0, 0.0))];
    let line = &boxed(text, &boxes, &LayoutOptions::new(16.0)).lines[0];
    let atom = &line.atoms[0];
    assert_eq!(line.boxes[0].content_box(), atom.x..atom.x + 20.0);
    assert!(close(line.width, width_of("a") + 25.0));

    // Negative margins pull in.
    let boxes = [InlineBox::new(0..2).edges(edge(-2.0, 1.0, 1.0), InlineEdge::default())];
    let options = LayoutOptions::new(16.0).width(100.0).align(Align::Center);
    let line = &boxed("ab", &boxes, &options).lines[0];
    assert!(close(line.width, width_of("ab")));
    let f = &line.boxes[0];
    assert!(close(f.x, line.x) && close(f.left.as_ref().unwrap().x, line.x));
    assert!(close(f.right.as_ref().unwrap().x, line.x + line.width));
    assert!(close(line.runs[0].glyphs[0].x, line.x));
    assert!(close(f.border_box().start, line.x - 2.0));
}

#[test]
fn justified_space_widens_the_box_around_it() {
    let text = "a b cc dddd";
    let boxes = [InlineBox::new(0..3).edges(edge(0.0, 0.0, 2.0), edge(0.0, 0.0, 2.0))];
    let options = LayoutOptions::new(16.0)
        .width(width_of("a b cc") + 14.0)
        .align(Align::Justify);
    let block = boxed(text, &boxes, &options);
    let line = &block.lines[0];
    assert!(close(line.width, width_of("a b cc") + 14.0));
    let glyphs = extent_of(line, 0..3);
    assert!(close(line.boxes[0].content_box().end, glyphs.end));
    assert!(glyphs.end - glyphs.start > width_of("a b") + 4.0);
}

#[test]
fn bad_boxes_are_errors() {
    let options = LayoutOptions::new(16.0);
    let fail = |text: &str, boxes: &[InlineBox]| {
        layout_spans(text, &base(), &tile(text), boxes, &options).unwrap_err()
    };
    #[allow(clippy::reversed_empty_ranges)]
    let ranges = [
        (2..2, BoxProblem::NotCharBoundary),
        (5..5, BoxProblem::OutOfRange),
        (0..9, BoxProblem::OutOfRange),
        (2..1, BoxProblem::OutOfRange),
        (0..2, BoxProblem::NotCharBoundary),
    ];
    for (range, problem) in ranges {
        let err = fail("aéb", &[InlineBox::new(0..1), InlineBox::new(range)]);
        assert_eq!(err, Error::InvalidBox { index: 1, problem });
    }
    for bad in [
        edge(f32::NAN, 0.0, 0.0),
        edge(0.0, -1.0, 0.0),
        edge(0.0, 0.0, -1.0),
        edge(0.0, f32::INFINITY, 0.0),
    ] {
        for (start, end) in [(bad, InlineEdge::default()), (InlineEdge::default(), bad)] {
            assert_eq!(
                fail("ab", &[InlineBox::new(0..2).edges(start, end)]),
                Error::InvalidBox {
                    index: 0,
                    problem: BoxProblem::InvalidEdge
                }
            );
        }
    }
    // An empty box that says it is in one that it is not in: too far away,
    // itself, not there, later though empty, or around another box.
    let at = |i: usize| InlineBox::new(i..i);
    for (boxes, index, other) in [
        (vec![InlineBox::new(0..1), at(2).inside(0)], 1, 0),
        (vec![at(1).inside(0)], 0, 0),
        (vec![at(1).inside(7)], 0, 7),
        (vec![at(1).inside(1), at(1)], 0, 1),
        (
            vec![InlineBox::new(0..4), InlineBox::new(1..4), at(2).inside(0)],
            2,
            0,
        ),
    ] {
        let problem = BoxProblem::NotInside { other };
        let err = fail("abcd", &boxes);
        assert_eq!(err, Error::InvalidBox { index, problem });
        assert!(err.to_string().contains(&format!("inline box {other}")));
    }
    // Empty text has room only for an empty box.
    assert!(matches!(
        fail("", &[InlineBox::new(0..1)]),
        Error::InvalidBox {
            index: 0,
            problem: BoxProblem::OutOfRange
        }
    ));
}

#[test]
fn partly_overlapping_boxes_are_errors() {
    let text = "abcdef";
    let go = |ranges: &[std::ops::Range<usize>]| {
        let boxes: Vec<InlineBox> = ranges.iter().cloned().map(InlineBox::new).collect();
        layout_spans(
            text,
            &base(),
            &tile(text),
            &boxes,
            &LayoutOptions::new(16.0),
        )
    };
    let err = go(&[0..6, 0..3, 2..5]).unwrap_err();
    assert_eq!(
        err,
        Error::InvalidBox {
            index: 2,
            problem: BoxProblem::PartialOverlap { other: 1 }
        }
    );
    assert_eq!(
        err.to_string(),
        "inline box 2: partly overlaps inline box 1"
    );
    // Touching, sharing an end, equal, and listed inner first are fine.
    for ranges in [
        vec![0..3, 3..6],
        vec![0..6, 3..6, 0..3],
        vec![1..2; 3],
        vec![2..3, 0..6],
    ] {
        assert!(go(&ranges).is_ok(), "{ranges:?}");
    }
}

#[test]
fn bad_shifts_are_errors() {
    let fail = |spans: &[Span<'_>]| {
        layout_spans("ab", &base(), spans, &[], &LayoutOptions::new(16.0)).unwrap_err()
    };
    let shift = base().baseline_shift(BaselineShift::Length(f32::NAN));
    assert!(matches!(
        fail(&[Span::text(0..2, shift)]),
        Error::InvalidSpan { index: 0, problem: SpanProblem::InvalidBaselineShift(v) } if v.is_nan()
    ));
    // A bad shift on the base is an error too, though the shift is unused.
    let err = layout_spans("", &shift, &[], &[], &LayoutOptions::new(16.0)).unwrap_err();
    assert!(matches!(
        err,
        Error::InvalidBase(SpanProblem::InvalidBaselineShift(_))
    ));
}

// ----- word-break -----

#[test]
fn break_all_breaks_inside_words_and_keep_all_keeps_them() {
    let text = "abcdefgh ijkl";
    let mut options = LayoutOptions::new(16.0).width(width_of("abcde") + 0.5);
    options.overflow_wrap = OverflowWrap::Normal;
    // Normal: the long word overflows its line.
    let normal = layout(stack(), text, &options).unwrap();
    assert_eq!(normal.lines[0].content, 0..8);
    // Break-all: lines fill to the width, breaking between letters.
    let all = layout(
        stack(),
        text,
        &options.clone().word_break(WordBreak::BreakAll),
    )
    .unwrap();
    assert_eq!(all.lines[0].content, 0..5);
    assert!(
        all.lines
            .iter()
            .all(|l| l.width <= options.width.unwrap() + 1e-3)
    );

    // Keep-all: Japanese breaks only at the space.
    let stack = [Shaper::new(&font("NotoSansJP-Subset.otf"), &Variations::new()).unwrap()];
    let text = "日本語日本語 日本語";
    let mut options = LayoutOptions::new(16.0).width(40.0);
    options.overflow_wrap = OverflowWrap::Normal;
    let normal = layout(&stack, text, &options).unwrap();
    let keep = layout(
        &stack,
        text,
        &options.clone().word_break(WordBreak::KeepAll),
    )
    .unwrap();
    assert!(
        normal.lines.len() > keep.lines.len(),
        "{} {}",
        normal.lines.len(),
        keep.lines.len()
    );
    let contents: Vec<&str> = keep
        .lines
        .iter()
        .map(|l| &text[l.content.clone()])
        .collect();
    assert_eq!(contents, ["日本語日本語", "日本語"]);
}

// ----- Language per span -----

/// The glyph ids of each span's runs, in drawing order.
fn ids_by_span(block: &Layout, spans: usize) -> Vec<Vec<u32>> {
    (0..spans)
        .map(|i| {
            block
                .lines
                .iter()
                .flat_map(|l| &l.runs)
                .filter(|r| r.span == Some(i))
                .flat_map(|r| r.glyphs.iter().map(|g| g.id.0))
                .collect()
        })
        .collect()
}

#[test]
fn a_span_shapes_in_its_own_language() {
    // Cantarell's Turkish forms: no `fi` ligature, which would hide the dot,
    // and an `i` with its dot marked.
    let text = "fi fi fi";
    let mut options = LayoutOptions::new(16.0);
    let ids = |spans: &[Span<'_>], options: &LayoutOptions| {
        ids_by_span(&spans_layout(text, spans, options), spans.len())
    };
    let plain = |r| Span::text(r, base());
    let in_language = |r, l| Span::text(r, base().language(l));
    let got = ids(
        &[
            plain(0..2),
            plain(2..3),
            in_language(3..5, "tr"),
            plain(5..8),
        ],
        &options,
    );
    assert_eq!(got[0].len(), 1, "ligature");
    assert_eq!(got[2].len(), 2, "no ligature in Turkish");
    assert_eq!(got[3].last(), got[0].first());

    // The paragraph's language is the default, and a span can leave it.
    options.shape.language = Some("tr".to_owned());
    let turkish = ids(
        &[
            plain(0..2),
            plain(2..3),
            in_language(3..5, "en"),
            plain(5..8),
        ],
        &options,
    );
    assert_eq!(turkish[0], got[2]);
    assert_eq!(turkish[2], got[0]);

    // The base style's language comes before the options', for the text
    // and for the ellipsis.
    let count = |base: Style<'_>, options: &LayoutOptions| {
        let spans = [plain(0..text.len())];
        let block = layout_spans(text, &base, &spans, &[], options).unwrap();
        block.lines[0]
            .runs
            .iter()
            .map(|r| r.glyphs.len())
            .sum::<usize>()
    };
    let cut = |language| {
        let mut o = options.clone().max_lines(1, "fi").width(5.0);
        o.shape.language = language;
        o
    };
    assert_eq!(count(base(), &options), 8);
    assert_eq!(count(base().language("en"), &options), 5);
    let english = count(base().language("en"), &cut(Some("tr".to_owned())));
    let turkish = count(base().language("tr"), &cut(None));
    assert_eq!((english, turkish), (1, 2), "only the ellipsis fits");
}

#[test]
fn different_languages_never_shape_together() {
    let text = "fi";
    let options = LayoutOptions::new(16.0);
    let glyphs = |a: Option<&'static str>, b: Option<&'static str>, options: &LayoutOptions| {
        let style = |language| {
            let mut s = base();
            s.language = language;
            s
        };
        let spans = [
            Span::text(0..1, style(a)),
            Span::text(1..2, style(b)).tag(1),
        ];
        let block = spans_layout(text, &spans, options);
        block.lines[0]
            .runs
            .iter()
            .map(|r| r.glyphs.len())
            .sum::<usize>()
    };
    // Cantarell sets these alike, so only the language keeps them apart.
    assert_eq!(glyphs(Some("en"), Some("de"), &options), 2);
    assert_eq!(glyphs(None, Some("de"), &options), 2);
    assert_eq!(glyphs(Some("de"), None, &options), 2);
    // The same language joins, however it is written or inherited.
    assert_eq!(glyphs(Some("de"), Some("de"), &options), 1);
    assert_eq!(glyphs(Some("de-AT"), Some("DE-at"), &options), 1);
    let mut german = options.clone();
    german.shape.language = Some("de".to_owned());
    assert_eq!(glyphs(None, Some("de"), &german), 1);
    assert_eq!(glyphs(Some("en"), None, &german), 2);
}

#[test]
fn a_bad_language_tag_has_no_effect() {
    let text = "fi っっ";
    let options = LayoutOptions::new(16.0).width(20.0);
    let want = spans_layout(text, &[Span::text(0..text.len(), base())], &options);
    for bad in ["", "not a language!", "\u{0}", "日本語"] {
        let spans = [Span::text(0..text.len(), base().language(bad))];
        assert_eq!(spans_layout(text, &spans, &options), want, "{bad:?}");
    }
}

#[test]
fn a_span_breaks_lines_by_its_own_language() {
    let stack = [Shaper::new(&font("NotoSansJP-Subset.otf"), &Variations::new()).unwrap()];
    // Two words of kana, each with a small one, which may start a line only
    // in Japanese and Chinese.
    let text = "あっあっ";
    let style = |language: Option<&'static str>| {
        let mut s = Style::new(&stack, 16.0);
        s.language = language;
        s
    };
    let contents = |paragraph: Option<&str>, a, b| {
        // Too narrow for two characters, so every opportunity is taken.
        let mut options = LayoutOptions::new(16.0).width(1.0);
        options.overflow_wrap = OverflowWrap::Normal;
        options.shape.language = paragraph.map(str::to_owned);
        let spans = [Span::text(0..6, style(a)), Span::text(6..12, style(b))];
        let block = layout_spans(text, &style(None), &spans, &[], &options).unwrap();
        block
            .lines
            .iter()
            .map(|l| &text[l.content.clone()])
            .collect::<Vec<_>>()
    };
    assert_eq!(contents(None, None, None), ["あっ", "あっ"]);
    assert_eq!(contents(None, Some("ja"), None), ["あ", "っ", "あっ"]);
    assert_eq!(contents(None, None, Some("zh-Hant")), ["あっ", "あ", "っ"]);
    assert_eq!(contents(Some("ja"), None, None), ["あ", "っ", "あ", "っ"]);
    assert_eq!(contents(Some("ja"), Some("ko"), None), ["あっ", "あ", "っ"]);

    // `layout` takes the paragraph's language too.
    let mut options = LayoutOptions::new(16.0).width(1.0);
    options.overflow_wrap = OverflowWrap::Normal;
    assert_eq!(layout(&stack, text, &options).unwrap().lines.len(), 2);
    options.shape.language = Some("ja".to_owned());
    assert_eq!(layout(&stack, text, &options).unwrap().lines.len(), 4);
}

#[test]
fn between_languages_the_paragraph_decides_the_break() {
    let stack = [Shaper::new(&font("NotoSansJP-Subset.otf"), &Variations::new()).unwrap()];
    let text = "あっ";
    let lines = |paragraph, a, b| {
        let mut options = LayoutOptions::new(16.0).width(1.0);
        options.overflow_wrap = OverflowWrap::Normal;
        let style = Style::new(&stack, 16.0);
        let spans = [
            Span::text(0..3, style.language(a)),
            Span::text(3..6, style.language(b)),
        ];
        let base = style.language(paragraph);
        layout_spans(text, &base, &spans, &[], &options)
            .unwrap()
            .lines
            .len()
    };
    assert_eq!(lines("en", "ja", "en"), 1);
    assert_eq!(lines("en", "en", "ja"), 1);
    assert_eq!(lines("ja", "ja", "en"), 2);
    // Chinese and Japanese share their rules.
    assert_eq!(lines("en", "ja", "zh"), 2);
}

// ----- Wrapped and nested boxes -----

/// `range` with 5 units at the start and 7 at the end.
fn padded(range: std::ops::Range<usize>, mode: DecorationBreak) -> InlineBox {
    InlineBox::new(range)
        .edges(edge(1.0, 1.0, 3.0), edge(2.0, 1.0, 4.0))
        .decoration_break(mode)
}

fn cloned(range: std::ops::Range<usize>) -> InlineBox {
    padded(range, DecorationBreak::Clone)
}

fn sliced(range: std::ops::Range<usize>) -> InlineBox {
    padded(range, DecorationBreak::Slice)
}

fn contents<'t>(text: &'t str, block: &Layout) -> Vec<&'t str> {
    let of = |l: &Line| &text[l.content.clone()];
    block.lines.iter().map(of).collect()
}

#[test]
fn slice_has_each_edge_once_and_clone_on_every_line() {
    let text = "aaa bbb ccc";
    let max = width_of("bbb") + 12.5;
    let options = LayoutOptions::new(16.0).width(max);
    let slice = boxed(text, &[sliced(0..11)], &options);
    assert_eq!(
        fragments(&slice),
        [
            [(0, START.to_vec())],
            [(0, NONE.to_vec())],
            [(0, END.to_vec())]
        ]
    );
    let clone = boxed(text, &[cloned(0..11)], &options);
    assert_eq!(fragments(&clone), vec![[(0, BOTH.to_vec())]; 3]);
    for line in slice.lines.iter().chain(&clone.lines) {
        assert!(line.width <= max + 1e-3);
        let content = line.boxes[0].content_box();
        let glyphs = extent_of(line, line.content.clone());
        assert!(close(content.start, glyphs.start) && close(content.end, glyphs.end));
        assert!(close(line.boxes[0].width, line.width));
    }
    assert_eq!(
        InlineBox::new(0..1).decoration_break,
        DecorationBreak::Slice
    );
}

#[test]
fn nested_sliced_boxes_open_and_close_with_their_characters() {
    // [aa (bb cc) dd], one word a line.
    let text = "aa bb cc dd";
    let options = LayoutOptions::new(16.0).width(width_of("bb") + 12.5);
    let block = boxed(text, &[sliced(0..11), sliced(3..8)], &options);
    assert_eq!(contents(text, &block), ["aa", "bb", "cc", "dd"]);
    assert_eq!(
        fragments(&block),
        [
            vec![(0, START.to_vec())],
            vec![(0, NONE.to_vec()), (1, START.to_vec())],
            vec![(0, NONE.to_vec()), (1, END.to_vec())],
            vec![(0, END.to_vec())],
        ]
    );

    // Boxes that start and end together: the outer edge is outside, and
    // both stay with the character.
    let text = "aa bb";
    let boxes = [sliced(3..5), sliced(3..5)];
    let options = LayoutOptions::new(16.0).width(width_of(text) + 20.0);
    let block = boxed(text, &boxes, &options);
    assert_eq!(contents(text, &block), ["aa", "bb"]);
    let both = vec![(0, BOTH.to_vec()), (1, BOTH.to_vec())];
    assert_eq!(fragments(&block), [vec![], both]);
    let [outer, inner] = &block.lines[1].boxes[..] else {
        panic!("two fragments");
    };
    assert!(close(outer.x + 5.0, inner.x));
    assert!(close(outer.margin_box().end, inner.margin_box().end + 7.0));
    // Without the inner box it fits.
    assert_eq!(boxed(text, &boxes[..1], &options).lines.len(), 1);
}

#[test]
fn nested_boxes_mix_slice_and_clone() {
    let text = "aa bb cc dd";
    let line = |outer: &[EdgeSide], inner: Option<&[EdgeSide]>| {
        let mut l = vec![(0, outer.to_vec())];
        l.extend(inner.map(|i| (1, i.to_vec())));
        l
    };
    let options = LayoutOptions::new(16.0).width(width_of("bb") + 24.5);
    let clone = boxed(text, &[cloned(0..11), cloned(3..8)], &options);
    assert_eq!(contents(text, &clone), ["aa", "bb", "cc", "dd"]);
    assert_eq!(
        fragments(&clone),
        [
            line(&BOTH, None),
            line(&BOTH, Some(&BOTH)),
            line(&BOTH, Some(&BOTH)),
            line(&BOTH, None)
        ]
    );
    let outer = boxed(text, &[cloned(0..11), sliced(3..8)], &options);
    assert_eq!(
        fragments(&outer),
        [
            line(&BOTH, None),
            line(&BOTH, Some(&START)),
            line(&BOTH, Some(&END)),
            line(&BOTH, None)
        ]
    );
    // The clone's two edges take no room on lines without it.
    let options = LayoutOptions::new(16.0).width(width_of("bb") + 12.5);
    let inner = boxed(text, &[sliced(0..11), cloned(3..8)], &options);
    assert_eq!(
        fragments(&inner),
        [
            line(&START, None),
            line(&NONE, Some(&BOTH)),
            line(&NONE, Some(&BOTH)),
            line(&END, None)
        ]
    );
    for block in [&clone, &outer, &inner] {
        assert!(block.lines.iter().all(|l| l.width <= width_of("bb") + 24.6));
    }
}

#[test]
fn a_styled_run_inside_a_cloned_box_over_three_lines() {
    // The middle word is a span of its own, larger and in no box of its
    // own: the box around it still has both edges on every line.
    let text = "aa bb cc";
    let big = Style::new(stack(), 20.0);
    let spans = [
        Span::text(0..3, base()),
        Span::text(3..5, big).tag(1),
        Span::text(5..8, base()).tag(2),
    ];
    let boxes = [cloned(0..8)];
    let word = layout(stack(), "bb", &LayoutOptions::new(20.0))
        .unwrap()
        .width;
    let max = word + 12.5;
    let options = LayoutOptions::new(16.0).width(max);
    let block = layout_spans(text, &base(), &spans, &boxes, &options).unwrap();
    check_boxes(&block, &boxes);
    assert_eq!(contents(text, &block), ["aa", "bb", "cc"]);
    assert_eq!(fragments(&block), vec![[(0, BOTH.to_vec())]; 3]);
    for (i, line) in block.lines.iter().enumerate() {
        assert_eq!(line.runs.len(), 1);
        assert_eq!(line.runs[0].span, Some(i));
        assert!(line.width <= max + 1e-3);
        let content = line.boxes[0].content_box();
        let glyphs = extent_of(line, line.content.clone());
        assert!(close(content.start, glyphs.start) && close(content.end, glyphs.end));
    }

    // Styles that change inside a line: one fragment around all of them.
    let wide = LayoutOptions::new(16.0);
    let one = layout_spans(text, &base(), &spans, &boxes, &wide).unwrap();
    check_boxes(&one, &boxes);
    assert_eq!(one.lines[0].runs.len(), 3);
    assert_eq!(fragments(&one), [[(0, BOTH.to_vec())]]);
}

#[test]
fn a_cloned_end_edge_takes_room_where_the_box_wraps() {
    // "aa bb" and the start edge fit; the end edge as well does not.
    let text = "aa bb cc";
    let options = LayoutOptions::new(16.0).width(width_of("aa bb") + 6.0);
    let first = |b: InlineBox| contents(text, &boxed(text, &[b], &options))[0];
    assert_eq!(first(sliced(0..8)), "aa bb");
    assert_eq!(first(cloned(0..8)), "aa");
    // The start edge of a later line takes room too.
    let text = "a bb cc";
    let options = LayoutOptions::new(16.0).width(width_of("bb cc") + 8.0);
    let block = boxed(text, &[cloned(0..7)], &options);
    assert_eq!(contents(text, &block).last(), Some(&"cc"));
}

#[test]
fn only_lines_that_show_the_box_have_it() {
    // The box's trailing space hangs, and "dd" is outside.
    let text = "aa bb cc dd";
    let options = LayoutOptions::new(16.0).width(width_of("bb") + 13.0);
    let block = boxed(text, &[cloned(3..9)], &options);
    let both = vec![(0, BOTH.to_vec())];
    assert_eq!(
        fragments(&block),
        [vec![], both.clone(), both.clone(), vec![]]
    );

    // An empty line inside the box shows a piece of it.
    let block = boxed("a\n\nb", &[cloned(0..4)], &LayoutOptions::new(16.0));
    assert_eq!(
        fragments(&block),
        [both.clone(), both.clone(), both.clone()]
    );

    // Spaces that start a line are shown, so they are in the box.
    let block = boxed("a\n  bb", &[cloned(0..4)], &LayoutOptions::new(16.0));
    assert_eq!(fragments(&block), [both.clone(), both]);
}

#[test]
fn boxes_in_right_to_left_text() {
    // Two words a box, one a line, with the second word in an inner box.
    let text = "שלום עולם";
    let words = width_of("שלום").max(width_of("עולם"));
    let mirrored = [EdgeSide::End, EdgeSide::Start];
    let options = LayoutOptions::new(16.0).width(words + 24.5);
    let block = boxed(text, &[cloned(0..17), cloned(9..17)], &options);
    assert_eq!(
        fragments(&block),
        [
            vec![(0, mirrored.to_vec())],
            vec![(0, mirrored.to_vec()), (1, mirrored.to_vec())]
        ]
    );
    // The start edge of each is on the right, the outer one outside.
    let [outer, inner] = &block.lines[1].boxes[..] else {
        panic!("two fragments");
    };
    assert!(close(inner.margin_box().end + 5.0, outer.margin_box().end));
    assert!(close(outer.x + 7.0, inner.x));

    // Sliced: open on the left where it goes on, and on the right where it
    // came from.
    let block = boxed(text, &[sliced(0..17)], &options);
    let ends: Vec<(bool, bool)> = block
        .lines
        .iter()
        .map(|l| (l.boxes[0].left.is_some(), l.boxes[0].right.is_some()))
        .collect();
    assert_eq!(ends, [(false, true), (true, false)]);
}

#[test]
fn a_broken_word_has_a_whole_cloned_box_on_each_line() {
    let max = width_of("aaa") + 12.5;
    let options = LayoutOptions::new(16.0).width(max);
    let block = boxed("aaaaaaaaaa", &[cloned(0..10)], &options);
    assert_eq!(fragments(&block), vec![[(0, BOTH.to_vec())]; 4]);
    assert!(block.lines.iter().all(|l| l.width <= max + 1e-3));
}

#[test]
fn an_ellipsis_inside_nested_boxes() {
    let text = "aaaa bbbb cccc";
    let max = width_of("aaaa bb") + 24.0;
    for options in [
        LayoutOptions::new(16.0).width(max).max_lines(1, "…"),
        LayoutOptions::new(16.0).width(max).no_wrap("…"),
    ] {
        let go = |outer: InlineBox, inner: InlineBox| {
            let block = boxed(text, &[outer, inner], &options);
            assert!(block.truncated && block.lines[0].ellipsis);
            let line = &block.lines[0];
            assert!(line.width <= max + 1e-3);
            // The boxes end before the ellipsis, which is in neither.
            let mark = line.runs.iter().find(|r| r.ellipsis).unwrap();
            for f in &line.boxes {
                assert!(f.margin_box().end <= mark.glyphs[0].x + 1e-3);
            }
            fragments(&block).remove(0)
        };
        // Cut inside both: cloned boxes are closed, sliced ones left open.
        let (all, part) = (0..14, 2..12);
        assert_eq!(
            go(cloned(all.clone()), cloned(part.clone())),
            [(0, BOTH.to_vec()), (1, BOTH.to_vec())]
        );
        assert_eq!(
            go(sliced(all.clone()), sliced(part.clone())),
            [(0, START.to_vec()), (1, START.to_vec())]
        );
        assert_eq!(
            go(cloned(all.clone()), sliced(part)),
            [(0, BOTH.to_vec()), (1, START.to_vec())]
        );
        // An inner box that is cut away whole is not on the line.
        assert_eq!(go(cloned(all), cloned(10..14)), [(0, BOTH.to_vec())]);
    }

    // In right-to-left text the ellipsis is on the left of the boxes.
    let text = "שלום עולם שלום";
    let options = LayoutOptions::new(16.0)
        .width(width_of("שלום") + 45.0)
        .max_lines(1, "…");
    let block = boxed(text, &[cloned(0..text.len()), cloned(0..17)], &options);
    let line = &block.lines[0];
    assert!(line.ellipsis);
    let mark = line.runs.iter().find(|r| r.ellipsis).unwrap();
    let g = mark.glyphs.last().unwrap();
    assert_eq!(line.boxes.len(), 2);
    assert!(g.x + g.advance <= line.boxes[0].x + 1e-3);
}

#[test]
fn boxes_side_by_side_around_atoms_wrap_apart() {
    let text = "aa \u{FFFC} bb";
    let boxes = [cloned(0..3), cloned(3..6), cloned(6..9), cloned(0..9)];
    let one = boxed(text, &boxes, &LayoutOptions::new(16.0));
    let order: Vec<usize> = one.lines[0].boxes.iter().map(|f| f.index).collect();
    assert_eq!(order, [3, 0, 1, 2], "outer first, then in text order");
    let many = boxed(text, &boxes, &LayoutOptions::new(16.0).width(46.0));
    let order: Vec<Vec<usize>> = many
        .lines
        .iter()
        .map(|l| l.boxes.iter().map(|f| f.index).collect())
        .collect();
    // The last starts with the space after the object, and its edges have no
    // room there.
    assert_eq!(order, [vec![3, 0], vec![3, 1], vec![3, 2]]);
}
