//! What layout costs: no input makes it grow faster than its size, and
//! `LayoutOptions::max_work` stops the rest (D41).

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::OnceLock;
use std::time::Instant;

use otf_fonts_core::{Font, Variations};
use otf_fonts_layout::{
    BaselineShift, Error, InlineBox, InlineEdge, LayoutOptions, LineHeight, LineOptions,
    OverflowWrap, Paragraph, Span, Style, WhiteSpace, layout, layout_spans,
};
use otf_fonts_shape::Shaper;

fn stack() -> &'static [Shaper] {
    static STACK: OnceLock<Vec<Shaper>> = OnceLock::new();
    STACK.get_or_init(|| {
        [
            "crates/otf-fonts-bundled/fonts/NotoSans-Regular.ttf",
            "corpus/fonts/NotoSansHebrew-Regular.ttf",
        ]
        .map(|path| {
            let path = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
            let font = Font::from_bytes(std::fs::read(path).unwrap().into(), 0).unwrap();
            Shaper::new(&font, &Variations::new()).unwrap()
        })
        .into()
    })
}

fn base() -> Style<'static> {
    Style::new(stack(), 16.0)
}

/// `padding: 1px` around `range`.
fn padded(range: std::ops::Range<usize>) -> InlineBox {
    let side = InlineEdge::new(0.0, 0.0, 1.0);
    InlineBox::new(range).edges(side, side)
}

/// A paragraph that could be slow, and the width of its lines.
struct Hostile {
    text: String,
    spans: Vec<Span<'static>>,
    boxes: Vec<InlineBox>,
    options: LayoutOptions,
}

impl Hostile {
    fn new(text: String, boxes: Vec<InlineBox>) -> Self {
        let options = LayoutOptions::new(16.0).width(800.0);
        Self {
            spans: vec![Span::text(0..text.len(), base())],
            text,
            boxes,
            options: options.overflow_wrap(OverflowWrap::Normal),
        }
    }

    /// One span for each letter.
    fn styled(count: usize, style: impl Fn(usize) -> Style<'static>) -> Self {
        let spans = (0..count).map(|i| Span::text(i..i + 1, style(i)));
        Self {
            spans: spans.collect(),
            ..Self::new("a".repeat(count), Vec::new())
        }
    }

    fn paragraph(&self) -> Paragraph<'_> {
        let base = base();
        Paragraph::new(&self.text, &base, &self.spans, &self.boxes, &self.options).unwrap()
    }
}

/// `<p>` with `n` times `<span style="padding: 1px">a</span>`, and others that
/// were as slow.
fn hostile(n: usize) -> Vec<(&'static str, Hostile)> {
    let letters = || "a".repeat(n);
    let spaces = format!("a{}", "\u{2003}".repeat(n));
    vec![
        (
            "boxes side by side",
            Hostile::new(letters(), (0..n).map(|i| padded(i..i + 1)).collect()),
        ),
        (
            "boxes in each other",
            Hostile::new(letters(), (0..n).map(|i| padded(i..n)).collect()),
        ),
        (
            "boxes over spaces",
            Hostile::new(
                spaces,
                (0..n)
                    .map(|i| InlineBox::new(1 + 3 * i..4 + 3 * i))
                    .collect(),
            ),
        ),
        (
            "line heights",
            Hostile::styled(n, |i| base().line_height(LineHeight::Fixed(i as f32))),
        ),
        (
            "baseline shifts",
            Hostile::styled(n, |i| {
                base().baseline_shift(BaselineShift::Length(i as f32))
            }),
        ),
    ]
}

/// Eight times as much takes eight times as long, give or take: at most
/// twenty times. Were it to grow with the square, it would be 64.
fn assert_linear(case: usize) {
    const SIZES: [usize; 4] = [10_000, 20_000, 40_000, 80_000];
    let cases = SIZES.map(|n| hostile(n).swap_remove(case));
    let paragraphs = cases.each_ref().map(|(_, h)| h.paragraph());
    let name = cases[0].0;
    let mut fastest = [f64::INFINITY; 4];
    // The machine can be busy with something else: the fastest counts, and it
    // has some more tries.
    let linear = (0..8).any(|round| {
        for (p, fastest) in paragraphs.iter().zip(&mut fastest) {
            let start = Instant::now();
            let laid = p.line(0, &LineOptions::new(800.0)).unwrap().unwrap();
            *fastest = fastest.min(start.elapsed().as_secs_f64());
            assert_eq!(laid.next, p.text().len(), "{name}: one line");
        }
        round > 0 && fastest[3] < 20.0 * fastest[0]
    });
    assert!(linear, "{name}: {SIZES:?} take {fastest:?} s");
}

#[test]
fn a_line_of_boxes_side_by_side_takes_linear_time() {
    assert_linear(0);
}

#[test]
fn a_line_of_boxes_in_each_other_takes_linear_time() {
    assert_linear(1);
}

#[test]
fn a_line_of_boxes_over_spaces_takes_linear_time() {
    assert_linear(2);
}

#[test]
fn a_line_of_many_line_heights_takes_linear_time() {
    assert_linear(3);
}

#[test]
fn a_line_of_many_baseline_shifts_takes_linear_time() {
    assert_linear(4);
}

/// Preparing many short paragraphs, and many boxes, takes time that grows with
/// the text, and so does its smallest width.
#[test]
fn preparing_many_short_pieces_takes_linear_time() {
    let texts: [fn(usize) -> Hostile; 3] = [
        |n| Hostile::new("a\n".repeat(n), Vec::new()),
        |n| Hostile::new("\n".repeat(n), Vec::new()),
        |n| Hostile::new("a".repeat(n), (0..n).map(|i| padded(i..i + 1)).collect()),
    ];
    for (case, text) in texts.iter().enumerate() {
        let sizes = [2_000, 16_000].map(text);
        let mut fastest = [f64::INFINITY; 2];
        let linear = (0..8).any(|round| {
            for (h, fastest) in sizes.iter().zip(&mut fastest) {
                let start = Instant::now();
                h.paragraph().min_content_width().unwrap();
                *fastest = fastest.min(start.elapsed().as_secs_f64());
            }
            round > 0 && fastest[1] < 20.0 * fastest[0]
        });
        assert!(linear, "text {case}: {fastest:?} s");
    }
}

/// The fewest steps with which `run` does not stop.
fn steps(run: impl Fn(u64) -> Result<(), Error>) -> u64 {
    let (mut few, mut enough) = (0u64, 1 << 30);
    while few + 1 < enough {
        let max = few.midpoint(enough);
        match run(max) {
            Ok(()) => enough = max,
            Err(e) => {
                assert_eq!(e, Error::TooMuchWork { max });
                few = max;
            }
        }
    }
    enough
}

/// The same as in time, but on any machine to the step.
#[test]
fn the_steps_for_a_line_grow_with_its_size() {
    let of = |n: usize| -> Vec<u64> {
        let steps_of = |(_, h): (&str, Hostile)| {
            steps(|max| {
                let options = h.options.clone().max_work(max);
                layout_spans(&h.text, &base(), &h.spans, &h.boxes, &options).map(|_| ())
            })
        };
        hostile(n).into_iter().map(steps_of).collect()
    };
    for (few, many) in of(100).into_iter().zip(of(800)) {
        assert!(many <= 8 * few, "{few}, then {many}");
    }
}

/// A piece of every box is on every line, so boxes in each other around many
/// lines are the square of the input whatever the code: the limit is for that.
fn many_pieces() -> Hostile {
    let text = "a ".repeat(3000);
    let boxes = vec![InlineBox::new(0..text.len()); 3000];
    let mut hostile = Hostile::new(text, boxes);
    hostile.options.width = Some(0.0);
    hostile
}

#[test]
fn the_limit_stops_hostile_input() {
    let h = many_pieces();
    let stopped = Error::TooMuchWork { max: 100_000 };
    let options = h.options.clone().max_work(100_000);
    let block = layout_spans(&h.text, &base(), &h.spans, &h.boxes, &options);
    assert_eq!(block, Err(stopped.clone()));
    assert_eq!(
        stopped.to_string(),
        "layout needs more than the 100000 steps allowed"
    );

    // Each line on its own is within it, and the paragraph; all of them, which
    // the content widths go over, are not.
    let p = Paragraph::new(&h.text, &base(), &h.spans, &h.boxes, &options).unwrap();
    assert_eq!(p.min_content_width(), Err(stopped.clone()));
    let line = p.line(0, &LineOptions::new(0.0)).unwrap().unwrap();
    assert_eq!((line.next, line.line.boxes.len()), (2, 3000));

    // `layout` counts the lines that its text needs.
    let text = "word ".repeat(2000);
    let of = |max| layout(stack(), &text, &options.clone().max_work(max));
    assert_eq!(of(9_999), Err(Error::TooMuchWork { max: 9_999 }));
    assert_eq!(of(15_000), Err(Error::TooMuchWork { max: 15_000 }));
    assert_eq!(of(100_000).unwrap().lines.len(), 2000);
}

#[test]
fn the_limit_stops_one_line() {
    // Its tabs are only measured once a line is set, so it is set many times.
    let text = "\ta".repeat(2000);
    let options = LayoutOptions::new(16.0).white_space(WhiteSpace::PreWrap);
    let spans = [Span::text(0..text.len(), base())];
    let of = |max, at, width| {
        let options = options.clone().max_work(max);
        let p = Paragraph::new(&text, &base(), &spans, &[], &options).unwrap();
        p.line(at, &LineOptions::new(width))
            .map(|l| l.unwrap().next)
    };
    let max = 5_000;
    assert_eq!(of(max, 0, 20_000.0), Err(Error::TooMuchWork { max }));
    // The limit is for each call, and one stopped says nothing of others.
    assert_eq!(of(max, 3_990, 1e9), Ok(4_000));
    let default = LayoutOptions::DEFAULT_MAX_WORK;
    assert!(of(default, 0, 20_000.0).unwrap() < 4_000);
}

#[test]
fn the_default_is_enough_for_ordinary_text() {
    let text = "The office staff waffled over AV cables, To and fro. ".repeat(20);
    for width in [0.0, 40.0, 300.0, 1e6] {
        let options = LayoutOptions::new(16.0).width(width);
        assert_eq!(options.max_work, LayoutOptions::DEFAULT_MAX_WORK);
        // The longest text the options allow by default takes a third of it.
        let third = LayoutOptions::DEFAULT_MAX_WORK / 3;
        let share = third * text.len() as u64 / options.shape.max_len as u64;
        let block = layout(stack(), &text, &options.max_work(share));
        assert!(block.is_ok(), "{width}: {share} steps for {}", text.len());
    }
}
