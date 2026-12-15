//! Paragraphs with mixed styles and inline objects (`layout_spans`, D36).

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use otf_fonts_core::{Font, Tag, Variations};
use otf_fonts_layout::{
    Align, Atom, Error, Layout, LayoutOptions, LineHeight, Span, SpanProblem, Style, layout,
    layout_spans,
};
use otf_fonts_shape::{Feature, Shaper};

/// Cantarell's `ﬁ` ligature (HarfBuzz gives the same).
const FI: u32 = 489;

fn font(name: &str) -> Font {
    let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
    Font::from_bytes(std::fs::read(&path).unwrap().into(), 0).unwrap()
}

/// Cantarell then Tamil, Arabic and Hebrew, at a weight.
fn stack_at(weight: Option<f32>) -> Vec<Shaper> {
    let mut variations = Variations::new();
    if let Some(w) = weight {
        variations = variations.set(Tag::new(b"wght"), w);
    }
    [
        "Cantarell-VF.otf",
        "NotoSansTamil-Regular.ttf",
        "NotoSansArabic-Regular.ttf",
        "NotoSansHebrew-Regular.ttf",
    ]
    .iter()
    .map(|name| Shaper::new(&font(name), &variations).unwrap())
    .collect()
}

fn stack() -> Vec<Shaper> {
    stack_at(None)
}

/// Spans tiling `text` at the byte offsets in `cuts`, each with the style
/// `style_of(i)` and tag `i`.
fn tiled<'a>(text: &str, cuts: &[usize], style_of: impl Fn(usize) -> Style<'a>) -> Vec<Span<'a>> {
    let mut bounds = vec![0];
    bounds.extend_from_slice(cuts);
    bounds.push(text.len());
    bounds
        .windows(2)
        .enumerate()
        .map(|(i, w)| Span::text(w[0]..w[1], style_of(i)).tag(i as u32))
        .collect()
}

/// Lines tile the text, every run's start lies in its span, and atoms in
/// kept text come out once.
fn check_invariants(text: &str, spans: &[Span<'_>], block: &Layout) {
    let mut at = 0;
    for line in &block.lines {
        assert_eq!(line.range.start, at);
        assert!(line.content.end <= line.range.end);
        at = line.range.end;
        for run in line.runs.iter().filter(|r| !r.ellipsis) {
            let span = &spans[run.span];
            assert!(
                span.range.contains(&run.range.start),
                "run {:?} outside span {} {:?}",
                run.range,
                run.span,
                span.range
            );
            assert!(span.style().is_some());
        }
        for atom in &line.atoms {
            assert!(spans[atom.span].as_atom().is_some());
            assert_eq!(spans[atom.span].range, atom.range);
            assert!(line.content.contains(&atom.range.start));
            assert_eq!(atom.baseline, line.baseline);
        }
    }
    if !block.truncated {
        assert_eq!(at, text.len());
        let atoms = spans.iter().filter(|s| s.as_atom().is_some()).count();
        let placed: usize = block.lines.iter().map(|l| l.atoms.len()).sum();
        assert_eq!(atoms, placed);
    }
}

/// Glyph ids and positions of a block in drawing order.
fn drawn(block: &Layout) -> Vec<(u32, i32, i32)> {
    block
        .glyphs()
        .map(|(_, g)| {
            (
                g.id.0,
                (g.x * 100.0).round() as i32,
                (g.y * 100.0).round() as i32,
            )
        })
        .collect()
}

#[test]
fn layout_is_one_span() {
    let stack = stack();
    for text in [
        "The quick brown fox jumps over the lazy dog.\nSecond\tline.",
        "שלום עולם (Hebrew) with English, 42.",
        "வணக்கம் உலகம். مرحبا بالعالم",
        "",
    ] {
        for options in [
            LayoutOptions::new(16.0).width(120.0).align(Align::Justify),
            LayoutOptions::new(16.0).width(90.0).max_lines(2, "…"),
            LayoutOptions::new(16.0).width(60.0).no_wrap("…"),
        ] {
            let style = Style::new(&stack, 16.0);
            let spans: Vec<Span<'_>> = if text.is_empty() {
                vec![]
            } else {
                vec![Span::text(0..text.len(), style)]
            };
            let a = layout(&stack, text, &options).unwrap();
            let b = layout_spans(text, &spans, &options).unwrap();
            assert_eq!(a, b, "{text:?}");
        }
    }
}

#[test]
fn tag_only_spans_shape_as_one() {
    // Splitting text into spans that differ only in tag changes nothing
    // that is drawn: every glyph at the same place.
    let stack = stack();
    let text = "Office affluent Wave AVATAR — வணக்கம், שלום עולם fin.";
    let options = LayoutOptions::new(20.0).width(200.0).align(Align::Justify);
    let one = layout(&stack, text, &options).unwrap();
    let cuts: Vec<usize> = text
        .char_indices()
        .map(|(i, _)| i)
        .filter(|&i| i > 0)
        .step_by(2)
        .collect();
    let spans = tiled(text, &cuts, |_| Style::new(&stack, 20.0));
    let many = layout_spans(text, &spans, &options).unwrap();
    check_invariants(text, &spans, &many);
    assert_eq!(drawn(&one), drawn(&many));
    assert_eq!(one.height, many.height);
    // But the runs are split by span.
    let runs = |b: &Layout| b.lines.iter().map(|l| l.runs.len()).sum::<usize>();
    assert!(runs(&many) > runs(&one));
}

#[test]
fn ligature_survives_a_colour_change() {
    let stack = stack();
    let text = "office";
    // "off" in one colour, "ice" in another: the boundary is inside "fi".
    let spans = tiled(text, &[3], |_| Style::new(&stack, 20.0));
    let block = layout_spans(text, &spans, &LayoutOptions::new(20.0)).unwrap();
    check_invariants(text, &spans, &block);
    let runs = &block.lines[0].runs;
    let lig = runs
        .iter()
        .find(|r| r.glyphs.iter().any(|g| g.id.0 == FI))
        .expect("the fi ligature forms across a tag-only boundary");
    // It belongs to the span of its first character, the "f".
    assert_eq!(lig.span, 0);
    assert_eq!(lig.range, 0..4);
    let rest = runs.iter().find(|r| r.span == 1).unwrap();
    assert_eq!(rest.range, 4..6);
    // Text for a ToUnicode map is still complete.
    let joined: String = block.glyph_texts(text).filter_map(|g| g.2).collect();
    assert_eq!(joined, text);
}

#[test]
fn ligature_breaks_at_a_weight_change() {
    let regular = stack();
    let bold = stack_at(Some(700.0));
    let text = "office";
    let spans = vec![
        Span::text(0..3, Style::new(&regular, 20.0)),
        Span::text(3..6, Style::new(&bold, 20.0)).tag(1),
    ];
    let block = layout_spans(text, &spans, &LayoutOptions::new(20.0)).unwrap();
    check_invariants(text, &spans, &block);
    let ids: Vec<u32> = block.glyphs().map(|(_, g)| g.id.0).collect();
    assert!(!ids.contains(&FI), "{ids:?}");
    assert_eq!(ids.len(), 6);
    let spans_of: Vec<usize> = block.lines[0].runs.iter().map(|r| r.span).collect();
    assert_eq!(spans_of, [0, 1]);
    // The same weight on both sides does form it.
    let spans = vec![
        Span::text(0..3, Style::new(&bold, 20.0)),
        Span::text(3..6, Style::new(&bold, 20.0)).tag(1),
    ];
    let block = layout_spans(text, &spans, &LayoutOptions::new(20.0)).unwrap();
    assert!(block.glyphs().any(|(_, g)| g.id.0 == FI));
}

#[test]
fn mixed_sizes_share_a_baseline_and_the_tallest_sets_the_height() {
    let stack = stack();
    let text = "small BIG small";
    let spans = vec![
        Span::text(0..6, Style::new(&stack, 12.0)),
        Span::text(6..9, Style::new(&stack, 36.0)).tag(1),
        Span::text(9..15, Style::new(&stack, 12.0)).tag(2),
    ];
    let options = LayoutOptions::new(12.0);
    let block = layout_spans(text, &spans, &options).unwrap();
    check_invariants(text, &spans, &block);
    assert_eq!(block.lines.len(), 1);
    let line = &block.lines[0];
    let small = layout(&stack, "small", &LayoutOptions::new(12.0)).unwrap();
    let big = layout(&stack, "BIG", &LayoutOptions::new(36.0)).unwrap();
    assert!(
        (line.height - big.height).abs() < 1e-3,
        "{} vs {}",
        line.height,
        big.height
    );
    assert!((line.baseline - big.lines[0].baseline).abs() < 1e-3);
    assert!((line.ascent - big.lines[0].ascent).abs() < 1e-3);
    assert!(line.height > 2.5 * small.height);
    // Every glyph on one baseline (Latin has no vertical offsets).
    for (_, g) in block.glyphs() {
        assert!((g.y - line.baseline).abs() < 1e-3);
    }
    // Widths add up: the big word is three times as wide as at 12.
    let big_run = line.runs.iter().find(|r| r.span == 1).unwrap();
    let big_width: f32 = big_run.glyphs.iter().map(|g| g.advance).sum();
    let at_12 = layout(&stack, "BIG", &LayoutOptions::new(12.0))
        .unwrap()
        .width;
    assert!((big_width - 3.0 * at_12).abs() < 0.05);
    // Decorations come at each run's size.
    let small_run = &line.runs[0];
    let (u_small, u_big) = (small_run.underline.unwrap(), big_run.underline.unwrap());
    assert!(u_small.thickness > 0.0 && u_small.offset < 0.0);
    assert!((u_big.thickness - 3.0 * u_small.thickness).abs() < 1e-3);
    let (s_small, s_big) = (small_run.strikeout.unwrap(), big_run.strikeout.unwrap());
    assert!(s_small.offset > 0.0);
    assert!((s_big.offset - 3.0 * s_small.offset).abs() < 1e-3);

    // Relative line height applies to each style's own size.
    let relative = LayoutOptions::new(12.0).line_height(LineHeight::Relative(1.5));
    let block = layout_spans(text, &spans, &relative).unwrap();
    assert!((block.height - 54.0).abs() < 1e-3, "{}", block.height);
}

#[test]
fn rtl_span_inside_ltr_text() {
    let stack = stack();
    let hebrew = stack_at(Some(700.0));
    let text = "Say שלום עולם now";
    let he = text.find('ש').unwrap();
    let second = text.find("עולם").unwrap();
    let he_end = text.find(" now").unwrap();
    // The Hebrew is bold, and its second word another colour.
    let spans = vec![
        Span::text(0..he, Style::new(&stack, 20.0)),
        Span::text(he..second, Style::new(&hebrew, 20.0)).tag(1),
        Span::text(second..he_end, Style::new(&hebrew, 20.0)).tag(2),
        Span::text(he_end..text.len(), Style::new(&stack, 20.0)).tag(3),
    ];
    let block = layout_spans(text, &spans, &LayoutOptions::new(20.0)).unwrap();
    check_invariants(text, &spans, &block);
    let line = &block.lines[0];
    assert_eq!(line.direction, otf_fonts_shape::Direction::LeftToRight);
    // Visual order: "Say ", then the Hebrew right to left (its second word
    // on the left), then " now".
    let order: Vec<(usize, u8)> = line.runs.iter().map(|r| (r.span, r.level)).collect();
    assert_eq!(order, [(0, 0), (2, 1), (1, 1), (3, 0)]);
    // Glyphs advance left to right across the whole line.
    let xs: Vec<f32> = block.glyphs().map(|(_, g)| g.x).collect();
    assert!(xs.windows(2).all(|w| w[1] >= w[0] - 1e-3), "{xs:?}");
    // Every Hebrew glyph comes from the Hebrew font of its span's stack.
    for run in line.runs.iter().filter(|r| r.level == 1) {
        let fonts = spans[run.span].style().unwrap().stack;
        assert!(
            fonts[run.font]
                .font()
                .info()
                .family
                .unwrap()
                .contains("Hebrew")
        );
    }
}

#[test]
fn atoms_are_placed_in_line_and_wrap_whole() {
    let stack = stack();
    // Three 40-wide images among words, in a 75-wide box: lines end after
    // the first atom, between the two adjacent ones (U+FFFC breaks on both
    // sides), and the last line starts with an atom.
    let text = "ab \u{FFFC} cd \u{FFFC}\u{FFFC} ef";
    let objects: Vec<usize> = text.match_indices('\u{FFFC}').map(|(i, _)| i).collect();
    let mut spans = Vec::new();
    let mut at = 0;
    for (k, &o) in objects.iter().enumerate() {
        if o > at {
            spans.push(Span::text(at..o, Style::new(&stack, 16.0)));
        }
        spans.push(Span::atom(o..o + 3, Atom::new(40.0, 30.0, 5.0)).tag(100 + k as u32));
        at = o + 3;
    }
    spans.push(Span::text(at..text.len(), Style::new(&stack, 16.0)));
    let width = 75.0;
    let block = layout_spans(text, &spans, &LayoutOptions::new(16.0).width(width)).unwrap();
    check_invariants(text, &spans, &block);
    let contents: Vec<&str> = block
        .lines
        .iter()
        .map(|l| &text[l.content.clone()])
        .collect();
    assert_eq!(contents, ["ab \u{FFFC}", "cd \u{FFFC}", "\u{FFFC} ef"]);
    let mut seen = 0;
    for line in &block.lines {
        for atom in &line.atoms {
            seen += 1;
            assert!(atom.x >= -1e-3 && atom.x + atom.width <= width + 1e-3);
            assert_eq!((atom.width, atom.ascent, atom.descent), (40.0, 30.0, 5.0));
            // The line is tall enough for it.
            assert!(line.baseline - line.top >= 30.0 - 1e-3);
            assert!(line.top + line.height - line.baseline >= 5.0 - 1e-3);
            // It does not overlap a glyph.
            for g in line.runs.iter().flat_map(|r| &r.glyphs) {
                assert!(g.x + g.advance <= atom.x + 1e-3 || g.x >= atom.x + atom.width - 1e-3);
            }
        }
    }
    assert_eq!(seen, 3);
    // An atom ends some line, and one starts a line at the left edge.
    let ends = block
        .lines
        .iter()
        .any(|l| l.atoms.last().is_some_and(|a| a.range.end == l.content.end));
    let starts = block.lines.iter().any(|l| {
        l.atoms
            .first()
            .is_some_and(|a| a.range.start == l.range.start && a.x == 0.0)
    });
    let shape: Vec<(&str, Vec<f32>)> = block
        .lines
        .iter()
        .map(|l| {
            (
                &text[l.range.clone()],
                l.atoms.iter().map(|a| a.x).collect(),
            )
        })
        .collect();
    assert!(ends && starts, "{shape:?}");

    // An atom wider than the box gets a line of its own, unsplit.
    let text = "a \u{FFFC} b";
    let spans = vec![
        Span::text(0..2, Style::new(&stack, 16.0)),
        Span::atom(2..5, Atom::new(500.0, 10.0, 0.0)),
        Span::text(5..7, Style::new(&stack, 16.0)),
    ];
    let block = layout_spans(text, &spans, &LayoutOptions::new(16.0).width(width)).unwrap();
    check_invariants(text, &spans, &block);
    let lines: Vec<&str> = block
        .lines
        .iter()
        .map(|l| &text[l.content.clone()])
        .collect();
    assert_eq!(lines, ["a", "\u{FFFC}", "b"]);

    // A line of only an atom is as tall as the atom.
    let spans = vec![Span::atom(0..3, Atom::new(10.0, 12.0, 3.0))];
    let block = layout_spans("\u{FFFC}", &spans, &LayoutOptions::new(16.0)).unwrap();
    assert_eq!(block.height, 15.0);
    assert_eq!(block.width, 10.0);
}

#[test]
fn atom_in_rtl_text_takes_its_visual_place() {
    let stack = stack();
    let text = "שלום \u{FFFC} עולם";
    let o = text.find('\u{FFFC}').unwrap();
    let spans = vec![
        Span::text(0..o, Style::new(&stack, 20.0)),
        Span::atom(o..o + 3, Atom::new(30.0, 20.0, 0.0)),
        Span::text(o + 3..text.len(), Style::new(&stack, 20.0)),
    ];
    let block = layout_spans(text, &spans, &LayoutOptions::new(20.0)).unwrap();
    check_invariants(text, &spans, &block);
    let line = &block.lines[0];
    let atom = &line.atoms[0];
    assert_eq!(atom.level, 1);
    // Right to left: the first word is right of the atom, the second left.
    let x_of = |start: usize| {
        line.runs
            .iter()
            .find(|r| r.range.start == start)
            .unwrap()
            .glyphs[0]
            .x
    };
    assert!(x_of(0) > atom.x + atom.width - 1e-3);
    assert!(x_of(o + 3) < atom.x);
}

#[test]
fn wrapping_with_spans_fits_and_tiles() {
    let regular = stack();
    let bold = stack_at(Some(700.0));
    let text = "The quick brown fox jumps over the lazy dog, and then the BIG dog barks at வணக்கம் and שלום twice.";
    let cuts: Vec<usize> = text.match_indices(' ').map(|(i, _)| i).step_by(3).collect();
    let spans = tiled(text, &cuts, |i| match i % 3 {
        0 => Style::new(&regular, 14.0),
        1 => Style::new(&bold, 18.0),
        _ => Style::new(&regular, 10.0).letter_spacing(1.0),
    });
    for width in [40.0, 90.0, 160.0, 400.0] {
        for align in [Align::Start, Align::Center, Align::Justify] {
            let options = LayoutOptions::new(14.0).width(width).align(align);
            let block = layout_spans(text, &spans, &options).unwrap();
            check_invariants(text, &spans, &block);
            let mut top = 0.0;
            for line in &block.lines {
                if line.width > width + 0.01 {
                    assert!(text[line.content.clone()].chars().count() <= 3);
                }
                assert!((line.top - top).abs() < 1e-3);
                top += line.height;
                assert!(line.baseline > line.top);
            }
            assert!((block.height - top).abs() < 1e-3);
        }
    }
}

#[test]
fn ellipsis_takes_the_style_of_what_it_replaces() {
    let regular = stack();
    let text = "first words then LARGER WORDS AT THE END";
    let big = text.find("LARGER").unwrap();
    let spans = vec![
        Span::text(0..big, Style::new(&regular, 12.0)),
        Span::text(big..text.len(), Style::new(&regular, 30.0)).tag(1),
    ];
    // Cut inside the large span: the ellipsis is large.
    let options = LayoutOptions::new(12.0).width(220.0).no_wrap("…");
    let block = layout_spans(text, &spans, &options).unwrap();
    check_invariants(text, &spans, &block);
    let line = &block.lines[0];
    assert!(line.ellipsis && block.truncated);
    assert!(line.width <= 220.0 + 0.01);
    let mark = line.runs.iter().find(|r| r.ellipsis).unwrap();
    assert_eq!(mark.span, 1);
    let mark_width: f32 = mark.glyphs.iter().map(|g| g.advance).sum();
    let small_mark = layout(&regular, "…", &LayoutOptions::new(12.0))
        .unwrap()
        .width;
    assert!((mark_width - 2.5 * small_mark).abs() < 0.05);

    // Cut inside the small span: the ellipsis is small.
    let options = LayoutOptions::new(12.0).width(40.0).no_wrap("…");
    let block = layout_spans(text, &spans, &options).unwrap();
    let mark = block.lines[0].runs.iter().find(|r| r.ellipsis).unwrap();
    assert_eq!(mark.span, 0);

    // max_lines: the mark replaces the next line's text.
    let options = LayoutOptions::new(12.0).width(130.0).max_lines(1, "…");
    let block = layout_spans(text, &spans, &options).unwrap();
    check_invariants(text, &spans, &block);
    assert_eq!(block.lines.len(), 1);
    let mark = block.lines[0].runs.iter().find(|r| r.ellipsis).unwrap();
    let cut = block.lines[0].content.end;
    let next = text[cut..].find(|c: char| !c.is_whitespace()).unwrap() + cut;
    assert_eq!(mark.span, usize::from(next >= big));
    assert!(block.lines[0].width <= 130.0 + 0.01);
}

#[test]
fn ellipsis_over_an_atom_uses_the_text_before_it() {
    let stack = stack();
    let text = "words \u{FFFC}\u{FFFC} more";
    let spans = vec![
        Span::text(0..6, Style::new(&stack, 16.0)),
        Span::atom(6..9, Atom::new(50.0, 10.0, 0.0)),
        Span::atom(9..12, Atom::new(50.0, 10.0, 0.0)),
        Span::text(12..17, Style::new(&stack, 24.0)).tag(1),
    ];
    let options = LayoutOptions::new(16.0).width(80.0).no_wrap("…");
    let block = layout_spans(text, &spans, &options).unwrap();
    check_invariants(text, &spans, &block);
    let line = &block.lines[0];
    assert!(line.width <= 80.0 + 0.01);
    let mark = line.runs.iter().find(|r| r.ellipsis).unwrap();
    assert_eq!(mark.span, 0);
    // Atoms cut by the ellipsis are not placed.
    assert!(line.atoms.iter().all(|a| a.range.end <= line.content.end));

    // Only atoms: the text is cut without a mark.
    let text = "\u{FFFC}\u{FFFC}";
    let spans = vec![
        Span::atom(0..3, Atom::new(50.0, 10.0, 0.0)),
        Span::atom(3..6, Atom::new(50.0, 10.0, 0.0)),
    ];
    let block = layout_spans(
        text,
        &spans,
        &LayoutOptions::new(16.0).width(60.0).no_wrap("…"),
    )
    .unwrap();
    assert!(block.truncated);
    assert!(block.lines[0].runs.is_empty());
}

#[test]
fn letter_spacing_widens_and_stops_ligatures() {
    let stack = stack();
    let text = "office";
    let plain = layout(&stack, text, &LayoutOptions::new(20.0)).unwrap();
    assert!(plain.glyphs().any(|(_, g)| g.id.0 == FI));
    let spans = vec![Span::text(
        0..6,
        Style::new(&stack, 20.0).letter_spacing(2.0),
    )];
    let spaced = layout_spans(text, &spans, &LayoutOptions::new(20.0)).unwrap();
    let ids: Vec<u32> = spaced.glyphs().map(|(_, g)| g.id.0).collect();
    assert_eq!(ids.len(), 6, "no ligatures under letter spacing: {ids:?}");
    // Six clusters, two units each; the ligature-free text is also wider.
    let unligated = [Feature::new(Tag::new(b"liga"), 0)];
    let spans = vec![Span::text(
        0..6,
        Style::new(&stack, 20.0).features(&unligated),
    )];
    let base = layout_spans(text, &spans, &LayoutOptions::new(20.0)).unwrap();
    assert!((spaced.width - base.width - 12.0).abs() < 1e-3);
    // A style that asks for ligatures keeps them.
    let ligated = [Feature::new(Tag::new(b"liga"), 1)];
    let spans = vec![Span::text(
        0..6,
        Style::new(&stack, 20.0)
            .letter_spacing(2.0)
            .features(&ligated),
    )];
    let block = layout_spans(text, &spans, &LayoutOptions::new(20.0)).unwrap();
    assert!(block.glyphs().any(|(_, g)| g.id.0 == FI));
}

#[test]
fn tabs_and_justification_with_spans() {
    let stack = stack();
    let text = "a\tb c d e f g h i j k l m n o p";
    let spans = tiled(text, &[4, 9], |i| Style::new(&stack, 12.0 + 4.0 * i as f32));
    let options = LayoutOptions::new(12.0).width(90.0).align(Align::Justify);
    let block = layout_spans(text, &spans, &options).unwrap();
    check_invariants(text, &spans, &block);
    for line in &block.lines[..block.lines.len() - 1] {
        assert!((line.width - 90.0).abs() < 0.05, "{}", line.width);
    }
    let tab = block.glyphs().nth(1).unwrap().1;
    let space = stack[0].font().glyph_id(' ').unwrap();
    assert_eq!(tab.id, space);
}

#[test]
fn hard_breaks_and_empty_lines_with_spans() {
    let stack = stack();
    let text = "one\n\nTWO\nthree";
    let spans = vec![
        Span::text(0..4, Style::new(&stack, 12.0)),
        Span::text(4..9, Style::new(&stack, 24.0)).tag(1),
        Span::text(9..14, Style::new(&stack, 12.0)).tag(2),
    ];
    let block = layout_spans(text, &spans, &LayoutOptions::new(12.0).width(200.0)).unwrap();
    check_invariants(text, &spans, &block);
    assert_eq!(block.lines.len(), 4);
    // The empty line takes the style of its span: 24, as tall as "TWO".
    assert!(block.lines[1].runs.is_empty());
    assert!((block.lines[1].height - block.lines[2].height).abs() < 1e-3);
    assert!(block.lines[0].height < block.lines[1].height);
}

#[test]
fn invalid_spans_are_errors() {
    let stack = stack();
    let style = Style::new(&stack, 16.0);
    let options = LayoutOptions::new(16.0);
    let problem = |text: &str, spans: &[Span<'_>]| match layout_spans(text, spans, &options) {
        Err(Error::InvalidSpan { index, problem }) => (index, problem),
        other => panic!("{text:?}: {other:?}"),
    };
    let text = "abc déf";
    assert_eq!(
        problem(text, &[Span::text(0..0, style), Span::text(0..8, style)]),
        (0, SpanProblem::Empty)
    );
    #[allow(clippy::reversed_empty_ranges)]
    let backwards = Span::text(5..2, style);
    assert_eq!(problem(text, &[backwards]), (0, SpanProblem::Empty));
    assert_eq!(
        problem(text, &[Span::text(0..9, style)]),
        (0, SpanProblem::OutOfRange)
    );
    assert_eq!(
        problem(
            text,
            &[Span::text(0..3, style), Span::text(3..usize::MAX, style)]
        ),
        (1, SpanProblem::OutOfRange)
    );
    assert_eq!(
        problem(text, &[Span::text(0..6, style), Span::text(6..8, style)]),
        (0, SpanProblem::NotCharBoundary)
    );
    assert_eq!(
        problem(text, &[Span::text(0..4, style), Span::text(3..8, style)]),
        (1, SpanProblem::Overlap)
    );
    assert_eq!(
        problem(text, &[Span::text(0..3, style), Span::text(4..8, style)]),
        (1, SpanProblem::Gap)
    );
    assert_eq!(
        problem(text, &[Span::text(1..8, style)]),
        (0, SpanProblem::Gap)
    );
    assert_eq!(
        problem(text, &[Span::text(0..4, style)]),
        (1, SpanProblem::Gap)
    );
    assert_eq!(problem(text, &[]), (0, SpanProblem::Gap));
    // Out of order: the first span leaves a gap, a later one overlaps.
    assert_eq!(
        problem(text, &[Span::text(4..8, style), Span::text(0..4, style)]),
        (0, SpanProblem::Gap)
    );
    assert_eq!(
        problem(
            text,
            &[
                Span::text(0..4, style),
                Span::text(4..8, style),
                Span::text(0..4, style)
            ]
        ),
        (2, SpanProblem::Overlap)
    );

    // Styles.
    assert_eq!(
        problem("ab", &[Span::text(0..2, Style::new(&[], 16.0))]),
        (0, SpanProblem::NoFonts)
    );
    for size in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let (index, p) = problem("ab", &[Span::text(0..2, Style::new(&stack, size))]);
        assert_eq!(index, 0);
        assert!(matches!(p, SpanProblem::InvalidSize(_)));
    }
    assert!(matches!(
        problem("ab", &[Span::text(0..2, style.letter_spacing(f32::NAN))]).1,
        SpanProblem::InvalidLetterSpacing(_)
    ));
    // Negative spacing is fine (CSS allows it).
    assert!(
        layout_spans(
            "ab",
            &[Span::text(0..2, style.letter_spacing(-1.0))],
            &options
        )
        .is_ok()
    );

    // Atoms.
    let atom = Atom::new(10.0, 10.0, 0.0);
    assert_eq!(
        problem("ab", &[Span::atom(0..2, atom)]),
        (0, SpanProblem::NotObjectReplacement)
    );
    assert_eq!(
        problem("\u{FFFC}\u{FFFC}", &[Span::atom(0..6, atom)]),
        (0, SpanProblem::NotObjectReplacement)
    );
    for bad in [
        Atom::new(-1.0, 1.0, 1.0),
        Atom::new(f32::NAN, 1.0, 1.0),
        Atom::new(1.0, f32::INFINITY, 1.0),
        Atom::new(1.0, 1.0, f32::NEG_INFINITY),
    ] {
        assert_eq!(
            problem("\u{FFFC}", &[Span::atom(0..3, bad)]),
            (0, SpanProblem::InvalidAtom)
        );
    }
    // A U+FFFC in a text span is just text.
    assert!(layout_spans("a\u{FFFC}", &[Span::text(0..4, style)], &options).is_ok());

    // Empty text takes no spans; any span is out of place.
    assert!(layout_spans("", &[], &options).unwrap().lines.is_empty());
    assert_eq!(
        problem("", &[Span::text(0..0, style)]),
        (0, SpanProblem::Empty)
    );
    assert_eq!(
        problem("", &[Span::text(0..1, style)]),
        (0, SpanProblem::OutOfRange)
    );

    // Errors display without panicking.
    let e = layout_spans(text, &[], &options).unwrap_err();
    assert!(e.to_string().contains("span 0"));

    // Options are still checked first, and the length limit holds.
    assert!(matches!(
        layout_spans("ab", &[], &LayoutOptions::new(16.0).width(f32::NAN)),
        Err(Error::InvalidWidth(_))
    ));
    let mut short = LayoutOptions::new(16.0);
    short.shape.max_len = 1;
    assert!(matches!(
        layout_spans("ab", &[Span::text(0..2, style)], &short),
        Err(Error::Shape(otf_fonts_shape::Error::TooLong { .. }))
    ));
}
