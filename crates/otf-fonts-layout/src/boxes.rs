//! Inline boxes: margin, border and padding around part of a paragraph
//! (D38, D39).

use core::cmp::Reverse;
use core::fmt;
use core::ops::Range;

use crate::Error;

/// The space at one end of an inline box (CSS's margin, border and
/// padding), from the outside in.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct InlineEdge {
    /// The margin: outside the border, may be negative.
    pub margin: f32,
    /// The border width.
    pub border: f32,
    /// The padding: inside the border.
    pub padding: f32,
}

impl InlineEdge {
    /// An edge with these widths.
    pub fn new(margin: f32, border: f32, padding: f32) -> Self {
        Self {
            margin,
            border,
            padding,
        }
    }

    /// The space the edge takes on the line: margin, border and padding.
    pub fn width(&self) -> f32 {
        self.margin + self.border + self.padding
    }

    /// No margin, border or padding.
    pub fn is_empty(&self) -> bool {
        self.margin == 0.0 && self.border == 0.0 && self.padding == 0.0
    }

    fn is_valid(&self) -> bool {
        self.margin.is_finite()
            && [self.border, self.padding]
                .iter()
                .all(|v| v.is_finite() && *v >= 0.0)
    }
}

/// What an inline box's edges do where it wraps onto several lines (CSS
/// `box-decoration-break`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DecorationBreak {
    /// One box cut into pieces: its start edge is on its first line only,
    /// and its end edge on its last.
    #[default]
    Slice,
    /// Each line's piece is a box of its own: both edges are on every line
    /// that shows some of the box, and take room there.
    Clone,
}

/// A box around part of a paragraph's text (a CSS inline box): what a
/// background, a border or spacing is drawn on. It is independent of the
/// [`Span`](crate::Span)s, which carry style, and may hold several, or part
/// of one, and inline objects.
///
/// Boxes may nest to any depth, but two boxes never partly overlap. List
/// them in any order; of two with the same range, the earlier is the outer.
///
/// The start edge stays with the box's first visible character and the end
/// edge with its last, so no line break separates them: spaces hanging at
/// the end of a line are not visible. If the box holds only white space,
/// both stay with its first character. Text never shapes across an edge that
/// has any width, nor joins a ligature across the end of any box.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct InlineBox {
    /// The byte range of the text; not empty, on character boundaries.
    pub range: Range<usize>,
    /// Margin, border and padding before the box's text, on the side of the
    /// paragraph's start (left in left-to-right text).
    pub start: InlineEdge,
    /// Margin, border and padding after the box's text.
    pub end: InlineEdge,
    /// Whether every line the box wraps onto has both edges.
    pub decoration_break: DecorationBreak,
}

impl InlineBox {
    /// A box around `range`, without margin, border or padding.
    pub fn new(range: Range<usize>) -> Self {
        Self {
            range,
            start: InlineEdge::default(),
            end: InlineEdge::default(),
            decoration_break: DecorationBreak::Slice,
        }
    }

    /// Sets the margin, border and padding at the box's start and end.
    #[must_use]
    pub fn edges(mut self, start: InlineEdge, end: InlineEdge) -> Self {
        self.start = start;
        self.end = end;
        self
    }

    /// Sets what the edges do where the box wraps.
    #[must_use]
    pub fn decoration_break(mut self, decoration_break: DecorationBreak) -> Self {
        self.decoration_break = decoration_break;
        self
    }
}

/// What is wrong with an inline box.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum BoxProblem {
    /// The range is empty.
    Empty,
    /// The range ends past the text, or before it starts.
    OutOfRange,
    /// The range splits a character.
    NotCharBoundary,
    /// The box starts inside another and ends outside it.
    PartialOverlap {
        /// The index of the other box.
        other: usize,
    },
    /// An edge's margin is not finite, or its border or padding is negative
    /// or not finite.
    InvalidEdge,
}

impl fmt::Display for BoxProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("empty range"),
            Self::OutOfRange => f.write_str("range outside the text"),
            Self::NotCharBoundary => f.write_str("range splits a character"),
            Self::PartialOverlap { other } => write!(f, "partly overlaps inline box {other}"),
            Self::InvalidEdge => {
                f.write_str("edge margin not finite, or border or padding negative")
            }
        }
    }
}

/// A box with the characters its edges stay with when it is sliced.
#[derive(Clone, Debug)]
pub(crate) struct Ordered {
    /// Its place in the caller's list.
    pub index: usize,
    pub inline: InlineBox,
    /// The place in the order of the box around it.
    parent: Option<usize>,
    /// A byte of the first visible character.
    first_visible: usize,
    /// A byte of the last visible character.
    last_visible: usize,
}

impl Ordered {
    /// Whether the box has its start and its end edge on a line that shows
    /// `content` and some of the box.
    pub fn edges_on(&self, content: &Range<usize>) -> (bool, bool) {
        match self.inline.decoration_break {
            DecorationBreak::Clone => (true, true),
            DecorationBreak::Slice => (
                content.contains(&self.first_visible),
                content.contains(&self.last_visible),
            ),
        }
    }
}

/// Validated boxes, outer before inner, with their edges ready to measure.
#[derive(Clone, Debug)]
pub(crate) struct Boxes {
    pub order: Vec<Ordered>,
    /// Every place a box starts or ends, sorted.
    pub cuts: Vec<usize>,
    /// The cuts that text does not shape across, sorted.
    pub unshaped: Vec<usize>,
    /// The widths of the edges placed once, each with the byte of its
    /// character, sorted.
    pub sliced: Vec<(usize, f32)>,
    /// The boxes with both edges on every line: where they start, sorted,
    /// each with the width of the edges of all boxes up to it.
    cloned_starts: Vec<(usize, f64)>,
    /// The same by where they end.
    cloned_ends: Vec<(usize, f64)>,
}

impl Boxes {
    pub fn new(text: &str, list: &[InlineBox]) -> Result<Self, Error> {
        validate(text, list)?;
        // White space, to find each box's visible ends without a scan of
        // its text: nested boxes may share long stretches.
        let mut spaces: Vec<Range<usize>> = Vec::new();
        if !list.is_empty() {
            for (i, c) in text.char_indices().filter(|(_, c)| c.is_whitespace()) {
                let end = i + c.len_utf8();
                match spaces.last_mut() {
                    Some(last) if last.end == i => last.end = end,
                    _ => spaces.push(i..end),
                }
            }
        }
        let visible = |range: &Range<usize>| {
            let after = |at: usize| spaces.partition_point(|s| s.end <= at);
            let first = spaces
                .get(after(range.start))
                .filter(|s| s.start <= range.start)
                .map_or(range.start, |s| s.end);
            let last = spaces
                .get(after(range.end.saturating_sub(1)))
                .filter(|s| s.start < range.end)
                .map_or(range.end, |s| s.start);
            if first < last {
                (first, last - 1)
            } else {
                (range.start, range.start)
            }
        };
        let mut order: Vec<Ordered> = list
            .iter()
            .enumerate()
            .map(|(index, inline)| {
                let (first_visible, last_visible) = visible(&inline.range);
                Ordered {
                    index,
                    inline: inline.clone(),
                    parent: None,
                    first_visible,
                    last_visible,
                }
            })
            .collect();
        // Stable, so equal ranges keep the caller's order.
        order.sort_by_key(|b| (b.inline.range.start, Reverse(b.inline.range.end)));
        nest(&mut order)?;

        let (mut cuts, mut unshaped, mut sliced) = (Vec::new(), Vec::new(), Vec::new());
        let (mut starts, mut ends) = (Vec::new(), Vec::new());
        for b in &order {
            let InlineBox {
                range, start, end, ..
            } = &b.inline;
            for (edge, at) in [(start, range.start), (end, range.end)] {
                cuts.push(at);
                if !edge.is_empty() {
                    unshaped.push(at);
                }
            }
            match b.inline.decoration_break {
                DecorationBreak::Slice => {
                    sliced.push((b.first_visible, start.width()));
                    sliced.push((b.last_visible, end.width()));
                }
                DecorationBreak::Clone => {
                    let width = f64::from(start.width()) + f64::from(end.width());
                    starts.push((range.start, width));
                    ends.push((range.end, width));
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        unshaped.sort_unstable();
        unshaped.dedup();
        sliced.sort_by_key(|s| s.0);
        ends.sort_by_key(|e| e.0);
        for list in [&mut starts, &mut ends] {
            let mut sum = 0.0;
            for (_, width) in list {
                sum += *width;
                *width = sum;
            }
        }
        Ok(Self {
            order,
            cuts,
            unshaped,
            sliced,
            cloned_starts: starts,
            cloned_ends: ends,
        })
    }

    /// The width of the edges that repeat on every line, on a line showing
    /// the text from byte `a` to byte `b`.
    pub fn cloned_width(&self, a: usize, b: usize) -> f32 {
        if a >= b || self.cloned_starts.is_empty() {
            return 0.0;
        }
        // The boxes that start before `b`, without those that end by `a`.
        let sum = |list: &[(usize, f64)], n: usize| {
            n.checked_sub(1)
                .and_then(|i| list.get(i))
                .map_or(0.0, |e| e.1)
        };
        let started = self.cloned_starts.partition_point(|s| s.0 < b);
        let ended = self.cloned_ends.partition_point(|e| e.0 <= a);
        (sum(&self.cloned_starts, started) - sum(&self.cloned_ends, ended)) as f32
    }

    /// The boxes with some of `content`, outer before inner.
    pub fn on(&self, content: &Range<usize>) -> Vec<&Ordered> {
        if content.is_empty() {
            return Vec::new();
        }
        // The last box to start by there, and those around it, are all that
        // can hold the first character.
        let started = self
            .order
            .partition_point(|b| b.inline.range.start <= content.start);
        let innermost = started.checked_sub(1).and_then(|i| self.order.get(i));
        let mut on: Vec<&Ordered> =
            core::iter::successors(innermost, |b| b.parent.and_then(|i| self.order.get(i)))
                .filter(|b| b.inline.range.end > content.start)
                .collect();
        on.reverse();
        on.extend(
            self.order
                .get(started..)
                .unwrap_or_default()
                .iter()
                .take_while(|b| b.inline.range.start < content.end),
        );
        on
    }

    /// The cuts strictly inside `range`.
    pub fn cuts_in(&self, range: &Range<usize>) -> &[usize] {
        inside(&self.cuts, range)
    }

    /// The cuts strictly inside `range` that text does not shape across.
    pub fn unshaped_in(&self, range: &Range<usize>) -> &[usize] {
        inside(&self.unshaped, range)
    }

    /// Text does not shape across `at`.
    pub fn is_unshaped(&self, at: usize) -> bool {
        self.unshaped.binary_search(&at).is_ok()
    }

    /// Stops text from shaping across these cuts too.
    pub fn stop_shaping_at(&mut self, cuts: &[usize]) {
        self.unshaped.extend_from_slice(cuts);
        self.unshaped.sort_unstable();
        self.unshaped.dedup();
    }
}

/// The part of the sorted `cuts` strictly inside `range`.
fn inside<'c>(cuts: &'c [usize], range: &Range<usize>) -> &'c [usize] {
    let first = cuts.partition_point(|&c| c <= range.start);
    let last = cuts.partition_point(|&c| c < range.end);
    cuts.get(first..last).unwrap_or_default()
}

fn validate(text: &str, list: &[InlineBox]) -> Result<(), Error> {
    for (index, b) in list.iter().enumerate() {
        let range = &b.range;
        let problem = if range.start > range.end || range.end > text.len() {
            BoxProblem::OutOfRange
        } else if range.is_empty() {
            BoxProblem::Empty
        } else if !(text.is_char_boundary(range.start) && text.is_char_boundary(range.end)) {
            BoxProblem::NotCharBoundary
        } else if !(b.start.is_valid() && b.end.is_valid()) {
            BoxProblem::InvalidEdge
        } else {
            continue;
        };
        return Err(Error::InvalidBox { index, problem });
    }
    Ok(())
}

/// Finds the box around each box of `order`: each must be inside or after
/// every box before it.
fn nest(order: &mut [Ordered]) -> Result<(), Error> {
    let mut last: Option<usize> = None;
    for i in 0..order.len() {
        let Some((before, b)) = order
            .split_at_mut_checked(i)
            .and_then(|(before, rest)| Some((before, rest.first_mut()?)))
        else {
            break;
        };
        let range = &b.inline.range;
        while let Some(o) = last.and_then(|i| before.get(i))
            && o.inline.range.end <= range.start
        {
            last = o.parent;
        }
        if let Some(outer) = last.and_then(|i| before.get(i))
            && outer.inline.range.end < range.end
        {
            return Err(Error::InvalidBox {
                index: b.index,
                problem: BoxProblem::PartialOverlap { other: outer.index },
            });
        }
        b.parent = last;
        last = Some(i);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(range: Range<usize>, width: f32) -> InlineBox {
        let edge = InlineEdge::new(0.0, 0.0, width);
        InlineBox::new(range).edges(edge, edge)
    }

    #[test]
    fn boxes_sort_outer_first_and_keep_equal_ones_in_order() {
        let list = [2..4, 0..6, 2..5, 2..5, 5..6].map(InlineBox::new);
        let boxes = Boxes::new("abcdef", &list).unwrap();
        let order: Vec<usize> = boxes.order.iter().map(|b| b.index).collect();
        assert_eq!(order, [1, 2, 3, 0, 4]);
        assert_eq!(boxes.cuts, [0, 2, 4, 5, 6]);
        assert!(boxes.unshaped.is_empty());
    }

    #[test]
    fn partial_overlap_names_both_boxes() {
        for (list, index, other) in [
            (vec![0..3, 2..5], 1, 0),
            (vec![2..5, 0..3], 0, 1),
            // Against the innermost box it leaves, also after closed ones.
            (vec![0..6, 0..1, 1..4, 3..5], 3, 2),
        ] {
            let list: Vec<InlineBox> = list.into_iter().map(InlineBox::new).collect();
            assert_eq!(
                Boxes::new("abcdef", &list).err(),
                Some(Error::InvalidBox {
                    index,
                    problem: BoxProblem::PartialOverlap { other }
                })
            );
        }
    }

    #[test]
    fn edges_stay_with_visible_characters() {
        let anchors = |text: &str, range| {
            let list = [InlineBox::new(range)];
            let boxes = Boxes::new(text, &list).unwrap();
            let b = &boxes.order[0];
            (b.first_visible, b.last_visible)
        };
        assert_eq!(anchors(" ab ", 0..4), (1, 2));
        assert_eq!(anchors("ab", 0..2), (0, 1));
        assert_eq!(anchors("a  b", 1..4), (3, 3));
        assert_eq!(anchors("a  b", 0..2), (0, 0));
        // Only white space, all of a stretch or part of one.
        assert_eq!(anchors("a   b", 1..4), (1, 1));
        assert_eq!(anchors("a   b", 2..3), (2, 2));
        // The last byte of a longer character.
        assert_eq!(anchors("é ", 0..3), (0, 1));
    }

    #[test]
    fn cloned_width_counts_every_box_on_the_line() {
        let list = [
            wide(0..9, 1.0).decoration_break(DecorationBreak::Clone),
            wide(3..6, 10.0).decoration_break(DecorationBreak::Clone),
            wide(3..4, 100.0).decoration_break(DecorationBreak::Clone),
            wide(0..9, 1000.0),
        ];
        let boxes = Boxes::new("abcdefghijk", &list).unwrap();
        for (a, b, width) in [
            (0, 11, 222.0),
            (0, 3, 2.0),
            (0, 4, 222.0),
            (4, 6, 22.0),
            (6, 11, 2.0),
            (9, 11, 0.0),
            (4, 4, 0.0),
        ] {
            assert_eq!(boxes.cloned_width(a, b), width, "{a}..{b}");
        }
    }

    #[test]
    fn any_line_finds_its_boxes() {
        let list = [0..9, 1..3, 4..8, 5..6].map(InlineBox::new);
        let boxes = Boxes::new("abcdefghijk", &list).unwrap();
        let on = |r: Range<usize>| -> Vec<usize> { boxes.on(&r).iter().map(|b| b.index).collect() };
        assert_eq!(on(0..2), [0, 1]);
        assert_eq!(on(2..2), [0usize; 0]);
        assert_eq!(on(3..5), [0, 2]);
        assert_eq!(on(5..7), [0, 2, 3]);
        assert_eq!(on(7..11), [0, 2]);
        assert_eq!(on(10..11), [0usize; 0]);
        // In any order.
        assert_eq!(on(2..6), [0, 1, 2, 3]);
        assert_eq!(on(3..4), [0]);
    }
}
