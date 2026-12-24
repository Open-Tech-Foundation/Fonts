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
/// the end of a line are not visible. A hard break counts as visible if
/// nothing else on its line is in the box: a box starting with a line break
/// starts on the line that ends there, and one over an empty line has a piece
/// on it, without any width of its own. If the box holds only spaces, both
/// edges stay with the first. Text never shapes across an edge that has any
/// width, nor joins a ligature across the end of any box.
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

/// A box with the characters its edges stay with.
#[derive(Clone, Debug)]
pub(crate) struct Ordered {
    /// Its place in the caller's list.
    pub index: usize,
    pub inline: InlineBox,
    /// Its place in the order.
    pub place: usize,
    /// The place in the order of the box around it.
    pub parent: Option<usize>,
    /// A byte of the character its start edge stays with. The box is on no
    /// line before that one's.
    first: usize,
    /// A byte of the character its end edge stays with.
    last: usize,
}

impl Ordered {
    /// Whether some of the box is on `line`, the text of a line with the
    /// spaces and the break that end it.
    fn is_on(&self, line: &Range<usize>) -> bool {
        self.first < line.end && self.end() > line.start
    }

    /// Where the lines it is on end.
    fn end(&self) -> usize {
        self.inline.range.end.max(self.last + 1)
    }

    /// Whether the box has its start and its end edge on `line`, which it is
    /// on.
    pub fn edges_on(&self, line: &Range<usize>) -> (bool, bool) {
        match self.inline.decoration_break {
            DecorationBreak::Clone => (true, true),
            DecorationBreak::Slice => (line.contains(&self.first), line.contains(&self.last)),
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
    /// The bytes that edges placed once stay with.
    sliced: Widths,
    /// The boxes with both edges on every line, by where they start.
    cloned_starts: Widths,
    /// The same by where they end.
    cloned_ends: Widths,
}

/// Widths at places in the text, sorted, each with the sum of all up to it.
#[derive(Clone, Debug)]
struct Widths(Vec<(usize, f64)>);

impl Widths {
    fn new(mut list: Vec<(usize, f64)>) -> Self {
        list.sort_by_key(|w| w.0);
        let mut sum = 0.0;
        for (_, width) in &mut list {
            sum += *width;
            *width = sum;
        }
        Self(list)
    }

    /// The sum of those at places before `at`.
    fn before(&self, at: usize) -> f64 {
        let count = self.0.partition_point(|w| w.0 < at);
        let last = count.checked_sub(1).and_then(|i| self.0.get(i));
        last.map_or(0.0, |w| w.1)
    }
}

impl Boxes {
    pub fn new(text: &str, list: &[InlineBox]) -> Result<Self, Error> {
        validate(text, list)?;
        let spaces = Spaces::new(if list.is_empty() { "" } else { text });
        let mut order: Vec<Ordered> = list
            .iter()
            .enumerate()
            .map(|(index, inline)| {
                let (first, last) = spaces.edges(&inline.range);
                Ordered {
                    index,
                    inline: inline.clone(),
                    place: 0,
                    parent: None,
                    first,
                    last,
                }
            })
            .collect();
        // Stable, so equal ranges keep the caller's order.
        order.sort_by_key(|b| (b.inline.range.start, Reverse(b.inline.range.end)));
        nest(&mut order)?;
        // A box is on every line that a box inside it is on.
        for i in (0..order.len()).rev() {
            let Some(&Ordered {
                parent: Some(parent),
                first,
                last,
                ..
            }) = order.get(i)
            else {
                continue;
            };
            if let Some(parent) = order.get_mut(parent) {
                parent.first = parent.first.min(first);
                parent.last = parent.last.max(last);
            }
        }

        let (mut cuts, mut unshaped, mut sliced) = (Vec::new(), Vec::new(), Vec::new());
        let (mut starts, mut ends) = (Vec::new(), Vec::new());
        for (place, b) in order.iter_mut().enumerate() {
            b.place = place;
            let InlineBox {
                range, start, end, ..
            } = &b.inline;
            for (edge, at) in [(start, range.start), (end, range.end)] {
                cuts.push(at);
                if !edge.is_empty() {
                    unshaped.push(at);
                }
            }
            let (start, end) = (f64::from(start.width()), f64::from(end.width()));
            match b.inline.decoration_break {
                DecorationBreak::Slice => sliced.extend([(b.first, start), (b.last, end)]),
                DecorationBreak::Clone => {
                    starts.push((b.first, start + end));
                    ends.push((b.end(), start + end));
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        unshaped.sort_unstable();
        unshaped.dedup();
        Ok(Self {
            order,
            cuts,
            unshaped,
            sliced: Widths::new(sliced),
            cloned_starts: Widths::new(starts),
            cloned_ends: Widths::new(ends),
        })
    }

    /// The width of the edges on `line`, the text of a line with the spaces
    /// and the break that end it.
    pub fn width_on(&self, line: &Range<usize>) -> f64 {
        if line.is_empty() || self.order.is_empty() {
            return 0.0;
        }
        // Those on every line: of the boxes that start before the line's end,
        // without those that end by its start.
        self.sliced.before(line.end) - self.sliced.before(line.start)
            + self.cloned_starts.before(line.end)
            - self.cloned_ends.before(line.start + 1)
    }

    /// The boxes on `line`, the text of a line with the spaces and the break
    /// that end it, outer before inner.
    pub fn on(&self, line: &Range<usize>) -> Vec<&Ordered> {
        if line.is_empty() {
            return Vec::new();
        }
        // Of those that start before the line, only the last and the ones
        // around it can go on into it.
        let started = self
            .order
            .partition_point(|b| b.inline.range.start < line.start);
        let innermost = started.checked_sub(1).and_then(|i| self.order.get(i));
        let mut on: Vec<&Ordered> =
            core::iter::successors(innermost, |b| b.parent.and_then(|i| self.order.get(i)))
                .filter(|b| b.is_on(line))
                .collect();
        on.reverse();
        on.extend(
            self.order
                .get(started..)
                .unwrap_or_default()
                .iter()
                .take_while(|b| b.inline.range.start < line.end)
                .filter(|b| b.is_on(line)),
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

/// Where a text has spaces and hard breaks, to find each box's visible ends
/// without a scan of its text: nested boxes may share long stretches.
struct Spaces {
    /// The stretches of spaces and hard breaks.
    stretches: Vec<Range<usize>>,
    /// The hard breaks: the last character of each.
    breaks: Vec<usize>,
}

impl Spaces {
    fn new(text: &str) -> Self {
        let (mut stretches, mut breaks) = (Vec::<Range<usize>>::new(), Vec::new());
        for (i, c) in text.char_indices().filter(|(_, c)| c.is_whitespace()) {
            let end = i + c.len_utf8();
            match stretches.last_mut() {
                Some(last) if last.end == i => last.end = end,
                _ => stretches.push(i..end),
            }
            if is_hard_break(c) && !(c == '\r' && text.get(end..).is_some_and(starts_with_lf)) {
                breaks.push(i);
            }
        }
        Self { stretches, breaks }
    }

    /// A byte of the characters that the start and the end edge of a box over
    /// `range` stay with.
    fn edges(&self, range: &Range<usize>) -> (usize, usize) {
        let stretch = |at: usize| {
            let i = self.stretches.partition_point(|s| s.end <= at);
            self.stretches.get(i).filter(|s| s.start <= at)
        };
        let breaks_from = |at: usize| {
            let i = self.breaks.partition_point(|&b| b < at);
            self.breaks.get(i..).unwrap_or_default()
        };
        let first =
            stretch(range.start).map_or(range.start, |s| match breaks_from(range.start).first() {
                Some(&b) if b < s.end.min(range.end) => b,
                _ if s.end < range.end => s.end,
                _ => range.start,
            });
        let end = range.end.saturating_sub(1);
        let last = stretch(end).map_or(end, |s| {
            let from = s.start.max(range.start);
            let breaks = breaks_from(from);
            let count = breaks.partition_point(|&b| b < range.end);
            // Text before the stretch has the first break on its line. The
            // others end lines with nothing else of the box.
            let text_before = s.start > range.start;
            match count.checked_sub(1).and_then(|i| breaks.get(i)) {
                Some(&b) if count > 1 || !text_before => b,
                _ if text_before => s.start - 1,
                _ => range.start,
            }
        });
        (first, last)
    }
}

fn starts_with_lf(text: &str) -> bool {
    text.starts_with('\n')
}

/// A character that ends a line (UAX #14's BK, CR, LF and NL).
pub(crate) fn is_hard_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\u{B}' | '\u{C}' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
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
            (b.first, b.last)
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
        // A break is on the line of the text before it, if that is in the
        // box, or else counts on its own.
        assert_eq!(anchors("\nab", 0..3), (0, 2));
        assert_eq!(anchors("ab\n", 0..3), (0, 1));
        assert_eq!(anchors("a\nb", 1..2), (1, 1));
        assert_eq!(anchors("a\n\n", 0..3), (0, 2));
        assert_eq!(anchors("a \n b", 1..4), (2, 2));
        assert_eq!(anchors("\r\na\r\n", 0..5), (1, 2));
        assert_eq!(anchors("a\r\n", 1..2), (1, 1));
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
            // Those of the sliced one are at bytes 0 and 8.
            let once = [0, 8].iter().filter(|e| (a..b).contains(*e)).count();
            let all = width + 1000.0 * once as f64;
            assert_eq!(boxes.width_on(&(a..b)), all, "{a}..{b}");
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
