//! Inline boxes as CSS sets them (D38): baseline shift (text and atoms),
//! line height from a span's first font, inline edges, and `word-break`.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::OnceLock;

use otf_fonts_core::{Font, Metrics, Variations};
use otf_fonts_layout::{
    Align, Atom, BaselineShift, EdgeSide, Error, InlineEdge, Layout, LayoutOptions, Line,
    LineHeight, Span, SpanProblem, Style, WordBreak, layout, layout_spans,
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
    layout_spans(text, &base(), spans, options).unwrap()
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
    let block = layout_spans(text, &base, &spans, &options).unwrap();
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
        Span::atom(4..7, atom)
            .tag(1)
            .edges(edge(1.0, 1.0, 1.0), edge(1.0, 1.0, 1.0)),
        Span::text(7..text.len(), base()).tag(2),
    ];
    let options = LayoutOptions::new(16.0).width(width_of("aaa") + 2.0);
    let block = spans_layout(text, &spans, &options);
    let line = block.lines.iter().find(|l| !l.atoms.is_empty()).unwrap();
    let placed = &line.atoms[0];
    assert!(close(line.baseline - placed.baseline, 16.0 / 3.0 + 1.0));
    assert_eq!(line.edges.len(), 2);
    assert!(close(line.edges[0].x + 3.0, placed.x));
    assert!(close(line.edges[1].x, placed.x + 20.0));
}

#[test]
fn bad_atom_shifts_are_errors() {
    let text = "a\u{FFFC}";
    for v in [f32::NAN, f32::INFINITY] {
        let atom = Atom::new(4.0, 4.0, 0.0).baseline_shift(BaselineShift::Length(v));
        let spans = [Span::text(0..1, base()), Span::atom(1..4, atom)];
        let err = layout_spans(text, &base(), &spans, &LayoutOptions::new(16.0)).unwrap_err();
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
    let block = layout_spans(text, &base, &spans, &LayoutOptions::new(20.0)).unwrap();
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

// ----- Inline edges -----

fn edge(margin: f32, border: f32, padding: f32) -> InlineEdge {
    InlineEdge::new(margin, border, padding)
}

fn width_of(text: &str) -> f32 {
    let spans = [Span::text(0..text.len(), base())];
    spans_layout(text, &spans, &LayoutOptions::new(16.0)).width
}

#[test]
fn edges_sit_around_the_span_and_report_each_layer() {
    let (start, end) = (edge(2.0, 1.0, 3.0), edge(4.0, 2.0, 5.0));
    let text = "ab cd ef";
    let spans = [
        Span::text(0..3, base()),
        Span::text(3..5, base()).tag(1).edges(start, end),
        Span::text(5..8, base()).tag(2),
    ];
    let line = &spans_layout(text, &spans, &LayoutOptions::new(16.0)).lines[0];
    let run = run_of(line, 1);
    let (left, right) = (
        run.glyphs[0].x,
        run.glyphs.last().map(|g| g.x + g.advance).unwrap(),
    );
    assert_eq!(line.edges.len(), 2);
    let s = &line.edges[0];
    assert_eq!((s.span, s.side, s.left), (1, EdgeSide::Start, true));
    let before = run_of(line, 0)
        .glyphs
        .last()
        .map(|g| g.x + g.advance)
        .unwrap();
    assert!(close(s.x, before));
    assert!(close(s.x + 6.0, left));
    assert_eq!(
        (s.margin(), s.border(), s.padding()),
        (s.x..s.x + 2.0, s.x + 2.0..s.x + 3.0, s.x + 3.0..s.x + 6.0)
    );
    let e = &line.edges[1];
    assert_eq!((e.span, e.side, e.left), (1, EdgeSide::End, false));
    assert!(close(e.x, right));
    // On the right, the padding is innermost: next to the text.
    assert_eq!(e.padding(), e.x..e.x + 5.0);
    assert_eq!(e.border(), e.x + 5.0..e.x + 7.0);
    assert_eq!(e.margin(), e.x + 7.0..e.x + 11.0);
    assert_eq!(e.extent(), e.x..e.x + 11.0);
    // The next span starts after the end edge; the line holds all of it.
    assert!(close(run_of(line, 2).glyphs[0].x, e.x + 11.0));
    assert!(close(line.width, width_of(text) + 17.0));
}

#[test]
fn no_break_separates_an_edge_from_its_character() {
    // The start edge goes to the next line with "cd", not left behind.
    let text = "ab cd";
    let wide = edge(0.0, 0.0, 10.0);
    let spans = [
        Span::text(0..3, base()),
        Span::text(3..5, base()).edges(wide, InlineEdge::default()),
    ];
    let fits_plain = width_of(text) + 1.0;
    let block = spans_layout(text, &spans, &LayoutOptions::new(16.0).width(fits_plain));
    assert_eq!(block.lines.len(), 2);
    assert!(block.lines[0].edges.is_empty());
    let line = &block.lines[1];
    assert_eq!(line.edges.len(), 1);
    assert!(close(line.edges[0].x, 0.0));
    assert!(close(line.runs[0].glyphs[0].x, 10.0));

    // The end edge of "ab" stays on its line and pushes "cd" down.
    let spans = [
        Span::text(0..3, base()).edges(InlineEdge::default(), wide),
        Span::text(3..5, base()),
    ];
    let block = spans_layout(text, &spans, &LayoutOptions::new(16.0).width(fits_plain));
    assert_eq!(block.lines.len(), 2);
    let line = &block.lines[0];
    assert_eq!(line.edges.len(), 1);
    // After "ab", before the hanging space.
    assert!(close(line.edges[0].x, width_of("ab")));
    assert!(close(line.width, width_of("ab") + 10.0));
}

#[test]
fn a_wrapped_span_has_its_start_on_the_first_line_and_end_on_the_last() {
    let text = "aaa bbb ccc";
    let spans = [Span::text(0..text.len(), base()).edges(edge(1.0, 1.0, 2.0), edge(1.0, 1.0, 2.0))];
    let block = spans_layout(
        text,
        &spans,
        &LayoutOptions::new(16.0).width(width_of("aaa") + 5.0),
    );
    assert_eq!(block.lines.len(), 3);
    let sides: Vec<Vec<EdgeSide>> = block
        .lines
        .iter()
        .map(|l| l.edges.iter().map(|e| e.side).collect())
        .collect();
    assert_eq!(sides, [vec![EdgeSide::Start], vec![], vec![EdgeSide::End]]);
    for line in &block.lines {
        assert!(line.width <= width_of("aaa") + 5.0 + 1e-3);
    }
}

#[test]
fn edges_follow_the_paragraph_direction() {
    let (start, end) = (edge(1.0, 2.0, 3.0), edge(4.0, 5.0, 6.0));
    // Right to left: the start edge is on the right of the span.
    let text = "שלום עולם";
    let spans = [
        Span::text(0..9, base()),
        Span::text(9..text.len(), base()).tag(1).edges(start, end),
    ];
    let line = &spans_layout(text, &spans, &LayoutOptions::new(16.0)).lines[0];
    let run = run_of(line, 1);
    let left = run.glyphs.iter().map(|g| g.x).fold(f32::MAX, f32::min);
    let right = run
        .glyphs
        .iter()
        .map(|g| g.x + g.advance)
        .fold(f32::MIN, f32::max);
    let s = line
        .edges
        .iter()
        .find(|e| e.side == EdgeSide::Start)
        .unwrap();
    let e = line.edges.iter().find(|e| e.side == EdgeSide::End).unwrap();
    assert!(!s.left && e.left);
    assert!(close(s.x, right));
    assert!(close(e.x + 15.0, left));
    // Margins outermost on both sides.
    assert_eq!(s.padding(), s.x..s.x + 3.0);
    assert_eq!(e.margin(), e.x..e.x + 4.0);

    // A Hebrew span in left-to-right text: start on its left, end on its
    // right, around the whole right-to-left word.
    let text = "ab שלום cd";
    let hebrew = 3..11;
    let spans = [
        Span::text(0..3, base()),
        Span::text(hebrew.clone(), base()).tag(1).edges(start, end),
        Span::text(11..text.len(), base()).tag(2),
    ];
    let line = &spans_layout(text, &spans, &LayoutOptions::new(16.0)).lines[0];
    let run = run_of(line, 1);
    let left = run.glyphs.iter().map(|g| g.x).fold(f32::MAX, f32::min);
    let right = run
        .glyphs
        .iter()
        .map(|g| g.x + g.advance)
        .fold(f32::MIN, f32::max);
    let s = line
        .edges
        .iter()
        .find(|e| e.side == EdgeSide::Start)
        .unwrap();
    let e = line.edges.iter().find(|e| e.side == EdgeSide::End).unwrap();
    assert!(s.left && !e.left);
    assert!(close(s.x + 6.0, left));
    assert!(close(e.x, right));
}

#[test]
fn edges_stop_ligatures_and_wrap_atoms() {
    // "f|i" with an edge between them shapes apart.
    let spans = [
        Span::text(0..1, base()),
        Span::text(1..2, base()).edges(edge(0.0, 0.0, 1.0), InlineEdge::default()),
    ];
    let block = spans_layout("fi", &spans, &LayoutOptions::new(16.0));
    assert_eq!(block.glyphs().count(), 2);
    // An atom with edges: they sit around it.
    let text = "a\u{FFFC}";
    let spans = [
        Span::text(0..1, base()),
        Span::atom(1..4, Atom::new(10.0, 8.0, 0.0)).edges(edge(2.0, 0.0, 0.0), edge(3.0, 0.0, 0.0)),
    ];
    let line = &spans_layout(text, &spans, &LayoutOptions::new(16.0)).lines[0];
    let atom = &line.atoms[0];
    assert!(close(line.edges[0].x + 2.0, atom.x));
    assert!(close(line.edges[1].x, atom.x + 10.0));
    assert!(close(line.width, width_of("a") + 15.0));
}

#[test]
fn edges_move_with_alignment_and_negative_margins_pull_in() {
    let text = "ab";
    let spans = [Span::text(0..2, base()).edges(edge(-2.0, 1.0, 1.0), InlineEdge::default())];
    let options = LayoutOptions::new(16.0).width(100.0).align(Align::Center);
    let line = &spans_layout(text, &spans, &options).lines[0];
    assert!(close(line.width, width_of("ab")));
    assert!(close(line.edges[0].x, line.x));
    assert!(close(line.runs[0].glyphs[0].x, line.x));
    assert_eq!(line.edges[0].margin(), line.x..line.x - 2.0);
}

#[test]
fn bad_shifts_and_edges_are_errors() {
    let fail = |spans: &[Span<'_>]| {
        layout_spans("ab", &base(), spans, &LayoutOptions::new(16.0)).unwrap_err()
    };
    let shift = base().baseline_shift(BaselineShift::Length(f32::NAN));
    assert!(matches!(
        fail(&[Span::text(0..2, shift)]),
        Error::InvalidSpan { index: 0, problem: SpanProblem::InvalidBaselineShift(v) } if v.is_nan()
    ));
    for bad in [
        edge(f32::NAN, 0.0, 0.0),
        edge(0.0, -1.0, 0.0),
        edge(0.0, 0.0, -1.0),
        edge(0.0, f32::INFINITY, 0.0),
    ] {
        for spans in [
            [Span::text(0..2, base()).edges(bad, InlineEdge::default())],
            [Span::text(0..2, base()).edges(InlineEdge::default(), bad)],
        ] {
            assert_eq!(
                fail(&spans),
                Error::InvalidSpan {
                    index: 0,
                    problem: SpanProblem::InvalidEdge
                }
            );
        }
    }
    // A bad shift on the base is an error too, though the shift is unused.
    let err = layout_spans("", &shift, &[], &LayoutOptions::new(16.0)).unwrap_err();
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
    options.overflow_wrap = false;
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
    options.overflow_wrap = false;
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
