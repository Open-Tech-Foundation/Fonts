//! Inline boxes: margin, border and padding around part of a paragraph
//! (D38, D39).

use core::cmp::Reverse;
use core::fmt;
use core::ops::{Range, RangeInclusive};

use crate::breaks::{NO_BREAK_SPACE, is_hard_break};
use crate::trailing::Inserted;
use crate::{Error, WhiteSpace};
use otf_fonts_shape::Direction;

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
/// The start edge stays with the box's first character, and the end edge with
/// its last visible one, so no line break separates them: spaces at the end
/// of a line are not visible. A box that starts with the space a line wraps
/// at starts on that line, and its start edge takes room there. So does a box
/// that starts with a line break. For the end edge a hard break counts as
/// visible if nothing else on its line is in the box, so one over an empty
/// line has a piece on it, without any width of its own. If the box holds only
/// spaces, both edges stay with the first. Text never shapes across an edge that has any
/// width, nor joins a ligature across the end of any box with text.
///
/// The range may be empty, for a box without content such as a padded
/// `<span></span>`: it takes the room of its edges, both on one line. It is no
/// place to break a line, and stays with the text before it; after a hard
/// break, and at the start of the text or of the box it is in, with what
/// follows. At the start or the end of another box it is outside it, unless
/// [`inside`](Self::inside) says otherwise; of several at one place, the
/// earlier in the list comes first.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct InlineBox {
    /// The byte range of the text, on character boundaries.
    pub range: Range<usize>,
    /// Margin, border and padding before the box's text, on the side its
    /// [`direction`](Self::direction) starts at: the left of a left-to-right
    /// box.
    pub start: InlineEdge,
    /// Margin, border and padding after the box's text, on the other side.
    pub end: InlineEdge,
    /// The box's own direction (CSS `direction`), which says on which side its
    /// edges are. `None` is the paragraph's.
    ///
    /// In a right-to-left box the start edge is right of its rightmost piece on
    /// the box's first line, and the end edge left of its leftmost piece on the
    /// last, whatever the direction of the paragraph or of the boxes around it.
    ///
    /// It does not change the order of the text, which goes by the characters.
    /// For an element with `dir` or `unicode-bidi`, put the controls of CSS
    /// Writing Modes 4 §2.4.2 around its text as well, such as U+2067 and U+2069
    /// for `<span dir="rtl">`. They belong outside the box's range.
    pub direction: Option<Direction>,
    /// Whether every line the box wraps onto has both edges.
    pub decoration_break: DecorationBreak,
    /// For a box with an empty range: the index in the list of the box it is
    /// in. A range does not say it at the start or the end of that box, where
    /// `<b>a<i></i></b>` and `<b>a</b><i></i>` have the same ones. If that box
    /// is empty too, it must come first in the list. Not used for a box with
    /// text.
    pub inside: Option<usize>,
    /// The `white-space` of the box itself. It says only whether a line can
    /// wrap between two spans in the box, or before and after a box or an
    /// inline object in it: in CSS, the nearest element that holds both sides
    /// decides that (CSS Text 3 §5.1), which spans do not show. The text's own
    /// is in its [`Style`](crate::Style).
    ///
    /// Set it on the box of each element that has another `white-space` than
    /// the one around it. If `None`, spans on both sides that agree decide,
    /// and between spans that differ the paragraph does.
    pub white_space: Option<WhiteSpace>,
}

impl InlineBox {
    /// A box around `range`, without margin, border or padding.
    pub fn new(range: Range<usize>) -> Self {
        Self {
            range,
            start: InlineEdge::default(),
            end: InlineEdge::default(),
            direction: None,
            decoration_break: DecorationBreak::Slice,
            inside: None,
            white_space: None,
        }
    }

    /// Sets the margin, border and padding at the box's start and end.
    #[must_use]
    pub fn edges(mut self, start: InlineEdge, end: InlineEdge) -> Self {
        self.start = start;
        self.end = end;
        self
    }

    /// Sets the box's own direction.
    #[must_use]
    pub fn direction(mut self, direction: Direction) -> Self {
        self.direction = Some(direction);
        self
    }

    /// Puts a box with an empty range inside the box at `index` of the list.
    #[must_use]
    pub fn inside(mut self, index: usize) -> Self {
        self.inside = Some(index);
        self
    }

    /// Sets the `white-space` of the box itself.
    #[must_use]
    pub fn white_space(mut self, white_space: WhiteSpace) -> Self {
        self.white_space = Some(white_space);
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
    /// The range ends past the text, or before it starts.
    OutOfRange,
    /// The range splits a character.
    NotCharBoundary,
    /// The box starts inside another and ends outside it.
    PartialOverlap {
        /// The index of the other box.
        other: usize,
    },
    /// The box has an empty range and says it is [`inside`](InlineBox::inside)
    /// one that it is not in: there is none with that index, its range does
    /// not touch this one's, or another box is between them.
    NotInside {
        /// The index it gives.
        other: usize,
    },
    /// An edge's margin is not finite, or its border or padding is negative
    /// or not finite.
    InvalidEdge,
}

impl fmt::Display for BoxProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange => f.write_str("range outside the text"),
            Self::NotCharBoundary => f.write_str("range splits a character"),
            Self::PartialOverlap { other } => write!(f, "partly overlaps inline box {other}"),
            Self::NotInside { other } => write!(f, "is not inside inline box {other}"),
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
    /// How many boxes are around it.
    depth: usize,
    /// The place of one further out, or its own if none is around it: from box
    /// to box by these, any around it is a logarithm of `depth` away.
    jump: usize,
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
        self.inline.range.end.max(self.last.saturating_add(1))
    }

    /// Whether the box has its start and its end edge on `line`, which it is
    /// on.
    pub fn edges_on(&self, line: &Range<usize>) -> (bool, bool) {
        match self.inline.decoration_break {
            DecorationBreak::Clone => (true, true),
            DecorationBreak::Slice => (line.contains(&self.first), line.contains(&self.last)),
        }
    }

    /// How wide its edges on `line` are, on the left and on the right, in a
    /// paragraph of `direction`.
    pub fn edge_widths_on(&self, line: &Range<usize>, direction: Direction) -> (f32, f32) {
        let (start, end) = self.edges_on(line);
        let start = if start {
            self.inline.start.width()
        } else {
            0.0
        };
        let end = if end { self.inline.end.width() } else { 0.0 };
        match self.inline.direction.unwrap_or(direction) {
            Direction::LeftToRight => (start, end),
            Direction::RightToLeft => (end, start),
        }
    }
}

/// Validated boxes, outer before inner, with their edges ready to measure.
#[derive(Clone, Debug)]
pub(crate) struct Boxes {
    pub order: Vec<Ordered>,
    /// Every place a box starts or ends, sorted.
    pub cuts: Vec<usize>,
    /// The cuts that no cluster of glyphs may cross: all but those of empty
    /// boxes without edges.
    pub apart: Vec<usize>,
    solid: Solid,
    /// The `white-space` of the boxes, if any has one: at every place one
    /// starts or ends.
    white_space: Vec<BoxWhiteSpace>,
    /// The text ends in a hard break, or is empty, and an empty box with edges
    /// follows, so it has one more line for that.
    pub line_after_text: bool,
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

/// The `white-space` of the boxes around a place in the text.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct AroundPlace {
    /// That of the innermost box that says it and has text on both sides.
    pub of_box: Option<WhiteSpace>,
    /// A box that says it starts or ends here.
    pub at_an_end: bool,
}

/// The same from one place where a box that says it starts or ends to the
/// next.
#[derive(Copy, Clone, Debug)]
struct BoxWhiteSpace {
    at: usize,
    /// That of the innermost box with text on both sides of `at`.
    across: Option<WhiteSpace>,
    /// That of the innermost box after `at`.
    after: Option<WhiteSpace>,
}

fn box_white_space(order: &[Ordered]) -> Vec<BoxWhiteSpace> {
    let mut out: Vec<BoxWhiteSpace> = Vec::new();
    // The boxes around the last place, each with where it ends.
    let mut open: Vec<(usize, WhiteSpace)> = Vec::new();
    let close = |open: &mut Vec<(usize, WhiteSpace)>, out: &mut Vec<BoxWhiteSpace>, to: usize| {
        while let Some(&(at, _)) = open.last().filter(|o| o.0 <= to) {
            while open.last().is_some_and(|o| o.0 == at) {
                open.pop();
            }
            let around = open.last().map(|o| o.1);
            out.push(BoxWhiteSpace {
                at,
                across: around,
                after: around,
            });
        }
    };
    for b in order {
        let range = &b.inline.range;
        let Some(own) = b.inline.white_space.filter(|_| !range.is_empty()) else {
            continue;
        };
        close(&mut open, &mut out, range.start);
        let around = open.last().map(|o| o.1);
        match out.last_mut() {
            Some(last) if last.at == range.start => last.after = Some(own),
            _ => out.push(BoxWhiteSpace {
                at: range.start,
                across: around,
                after: Some(own),
            }),
        }
        open.push((range.end, own));
    }
    close(&mut open, &mut out, usize::MAX);
    out
}

/// Where a line can end with padding or a border after its text, sorted and
/// apart: spaces before that cannot hang (CSS Text 3 §8.2). A box in the other
/// direction than the paragraph has none: spaces at the end of a line are in the
/// paragraph's direction (UAX #9, L1), so its end edge is not after them.
#[derive(Clone, Debug)]
struct Solid(Vec<RangeInclusive<usize>>);

impl Solid {
    /// The empty boxes of `order` have their places.
    fn new(
        text: &str,
        order: &[Ordered],
        paragraph: impl Fn(usize) -> Direction,
        inserted: &Inserted,
    ) -> Self {
        let mut places: Vec<RangeInclusive<usize>> = Vec::new();
        for b in order {
            let range = &b.inline.range;
            let own = b.inline.direction;
            if own.is_some_and(|own| own != paragraph(range.start)) {
                continue;
            }
            let is_solid = |e: &InlineEdge| e.border + e.padding != 0.0;
            let (start, end) = (is_solid(&b.inline.start), is_solid(&b.inline.end));
            if range.is_empty() {
                // It has both edges after the text, if it is on that line.
                if (start || end) && b.first < range.start {
                    places.push(range.start..=range.start);
                }
                continue;
            }
            // Its start is after text on the line if that goes on with a space
            // or a break.
            let rest = text.get(inserted.past(range.start)..).unwrap_or_default();
            if start && rest.starts_with(char::is_whitespace) {
                places.push(range.start..=range.start);
            }
            if end {
                let first = match b.inline.decoration_break {
                    DecorationBreak::Clone => range.start + 1,
                    DecorationBreak::Slice => range.end,
                };
                places.push(first..=range.end);
            }
        }
        places.sort_unstable_by_key(|s| *s.start());
        places.dedup_by(|next, last| {
            let meets = next.start() <= last.end();
            if meets && next.end() > last.end() {
                *last = *last.start()..=*next.end();
            }
            meets
        });
        Self(places)
    }

    fn within(&self, places: RangeInclusive<usize>) -> bool {
        self.last(*places.end())
            .is_some_and(|p| p >= *places.start())
    }

    /// The last such place up to `end`.
    fn last(&self, end: usize) -> Option<usize> {
        let count = self.0.partition_point(|s| *s.start() <= end);
        let last = count.checked_sub(1).and_then(|i| self.0.get(i));
        last.map(|s| *s.end().min(&end))
    }
}

impl Boxes {
    /// `text_white_space` gives that of the character at a byte of `text`, and
    /// `paragraph` the direction of the paragraph it is in.
    pub fn new(
        text: &str,
        list: &[InlineBox],
        text_white_space: impl Fn(usize) -> WhiteSpace,
        paragraph: impl Fn(usize) -> Direction,
        inserted: &Inserted,
    ) -> Result<Self, Error> {
        validate(text, list)?;
        let mut order = nest(list)?;
        let line_after_text = ends_lines(text, text.len())
            && list
                .iter()
                .any(|b| b.range.start == text.len() && !(b.start.is_empty() && b.end.is_empty()));
        for i in 0..order.len() {
            let Some(b) = order.get(i) else { break };
            let at = b.inline.range.start;
            if !b.inline.range.is_empty() {
                continue;
            }
            let around = b.parent.and_then(|p| order.get(p));
            let stays_with = match around {
                Some(o) if o.inline.range.is_empty() => o.first,
                Some(o) if o.inline.range.start == at => at,
                _ if !ends_lines(text, at) => at - 1,
                _ if at == text.len() && !line_after_text => usize::MAX,
                _ => at,
            };
            if let Some(b) = order.get_mut(i) {
                (b.first, b.last) = (stays_with, stays_with);
            }
        }
        let solid = Solid::new(text, &order, paragraph, inserted);
        let white_space = box_white_space(&order);
        let spaces = match list.is_empty() {
            true => Spaces::default(),
            false => Spaces::new(text, text_white_space, &solid, inserted),
        };
        for b in &mut order {
            if !b.inline.range.is_empty() {
                (b.first, b.last) = spaces.edges(&b.inline.range);
            }
        }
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
            if first == usize::MAX {
                continue;
            }
            if let Some(parent) = order.get_mut(parent) {
                parent.first = parent.first.min(first);
                parent.last = parent.last.max(last);
            }
        }

        let (mut cuts, mut apart) = (Vec::new(), Vec::new());
        let (mut unshaped, mut sliced) = (Vec::new(), Vec::new());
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
                if !(edge.is_empty() && range.is_empty()) {
                    apart.push(at);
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
        for cuts in [&mut cuts, &mut apart, &mut unshaped] {
            cuts.sort_unstable();
            cuts.dedup();
        }
        Ok(Self {
            order,
            cuts,
            apart,
            solid,
            white_space,
            line_after_text,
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

    /// The places where boxes start in `range`, in order, each once.
    pub fn starts_in(&self, range: Range<usize>) -> impl Iterator<Item = usize> + '_ {
        let first = (self.order).partition_point(|b| b.inline.range.start < range.start);
        let boxes = self.order.get(first..).unwrap_or_default();
        boxes
            .chunk_by(|a, b| a.inline.range.start == b.inline.range.start)
            .filter_map(|same| same.first())
            .map(|b| b.inline.range.start)
            .take_while(move |&start| start < range.end)
    }

    /// Whether a box that starts at `at` with an edge has text from `text` on.
    pub fn edge_before(&self, at: usize, text: usize) -> bool {
        let first = (self.order).partition_point(|b| b.inline.range.start < at);
        let mut boxes = (self.order.get(first..).unwrap_or_default().iter())
            .map(|b| &b.inline)
            .take_while(|b| b.range.start == at);
        boxes.any(|b| {
            let cloned = b.decoration_break == DecorationBreak::Clone && !b.end.is_empty();
            text < b.range.end && (cloned || !b.start.is_empty())
        })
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
        let last = started.checked_sub(1);
        let innermost = last.and_then(|i| self.going_past(i, line.start));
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
                // An empty box at the end can stay with the text before it.
                .take_while(|b| b.inline.range.start <= line.end)
                .filter(|b| b.is_on(line)),
        );
        on
    }

    /// The box at place `i` of the order or the innermost around it that goes on
    /// past `at`. Those around a box end no earlier than it.
    fn going_past(&self, mut i: usize, at: usize) -> Option<&Ordered> {
        loop {
            let b = self.order.get(i)?;
            if b.end() > at {
                return Some(b);
            }
            let parent = b.parent?;
            let ended = self.order.get(b.jump).is_some_and(|b| b.end() <= at);
            i = if ended { b.jump } else { parent };
        }
    }

    /// The cuts strictly inside `range`.
    pub fn cuts_in(&self, range: &Range<usize>) -> &[usize] {
        inside(&self.cuts, range)
    }

    /// Some box says its `white-space`.
    pub fn have_white_space(&self) -> bool {
        !self.white_space.is_empty()
    }

    /// The `white-space` of the boxes around the place `pos`.
    pub fn white_space_at(&self, pos: usize) -> AroundPlace {
        let i = self.white_space.partition_point(|w| w.at <= pos);
        match i.checked_sub(1).and_then(|i| self.white_space.get(i)) {
            Some(w) if w.at == pos => AroundPlace {
                of_box: w.across,
                at_an_end: true,
            },
            w => AroundPlace {
                of_box: w.and_then(|w| w.after),
                at_an_end: false,
            },
        }
    }

    /// The last place up to `end` where a line can have the padding or the
    /// border of a box.
    pub fn last_solid(&self, end: usize) -> Option<usize> {
        self.solid.last(end)
    }

    /// The cuts strictly inside `range` that no cluster may cross.
    pub fn apart_in(&self, range: &Range<usize>) -> &[usize] {
        inside(&self.apart, range)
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
#[derive(Default)]
struct Spaces {
    /// The stretches of spaces and hard breaks, without the spaces that are
    /// kept: those are visible.
    stretches: Vec<Range<usize>>,
    /// The hard breaks: the last character of each.
    breaks: Vec<usize>,
}

impl Spaces {
    fn new(
        text: &str,
        white_space: impl Fn(usize) -> WhiteSpace,
        solid: &Solid,
        inserted: &Inserted,
    ) -> Self {
        let (mut stretches, mut breaks) = (Vec::<Range<usize>>::new(), Vec::new());
        // Where the white space that a character is in ends.
        let mut white_end = 0;
        for (i, c) in text.char_indices().filter(|(_, c)| c.is_whitespace()) {
            let end = i + c.len_utf8();
            if end > white_end {
                white_end = inserted.past_white(text, end);
            }
            if is_hard_break(c) {
                if !(c == '\r' && text.get(end..).is_some_and(starts_with_lf)) {
                    breaks.push(i);
                }
            } else {
                let kept = match white_space(i) {
                    _ if c == NO_BREAK_SPACE => true,
                    WhiteSpace::Pre | WhiteSpace::BreakSpaces => true,
                    WhiteSpace::PreWrap => solid.within(end..=white_end),
                    WhiteSpace::Normal | WhiteSpace::NoWrap | WhiteSpace::PreLine => false,
                };
                if kept {
                    continue;
                }
            }
            // A stretch goes on through the controls after a space.
            match stretches.last_mut() {
                Some(last) if last.end == i => last.end = inserted.past(end),
                _ => stretches.push(i..inserted.past(end)),
            }
        }
        Self { stretches, breaks }
    }

    /// A byte of the characters that the start and the end edge of a box over
    /// `range` stay with. The first is on the line that the box starts on, also
    /// if it is a space that line ends with, as in Chrome.
    fn edges(&self, range: &Range<usize>) -> (usize, usize) {
        let stretch = |at: usize| {
            let i = self.stretches.partition_point(|s| s.end <= at);
            self.stretches.get(i).filter(|s| s.start <= at)
        };
        let breaks_from = |at: usize| {
            let i = self.breaks.partition_point(|&b| b < at);
            self.breaks.get(i..).unwrap_or_default()
        };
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
        (range.start, last)
    }
}

fn starts_with_lf(text: &str) -> bool {
    text.starts_with('\n')
}

fn validate(text: &str, list: &[InlineBox]) -> Result<(), Error> {
    for (index, b) in list.iter().enumerate() {
        let range = &b.range;
        let problem = if range.start > range.end || range.end > text.len() {
            BoxProblem::OutOfRange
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

/// `at` is the start of the text, or after a hard break.
fn ends_lines(text: &str, at: usize) -> bool {
    let (before, after) = (text.get(..at), text.get(at..));
    match before.and_then(|t| t.chars().next_back()) {
        None => true,
        Some('\r') => !after.is_some_and(starts_with_lf),
        Some(c) => is_hard_break(c),
    }
}

/// The boxes of `list`, outer before inner and in the order they start, each
/// with the one around it. A box must be inside or after every box that starts
/// before it.
fn nest(list: &[InlineBox]) -> Result<Vec<Ordered>, Error> {
    // By where they start. An empty box is after those that end there and
    // before those that start there. Stable, so equal ranges keep the
    // caller's order.
    let mut sorted: Vec<usize> = (0..list.len()).collect();
    sorted.sort_by_key(|&i| {
        let range = list.get(i).map_or(0..0, |b| b.range.clone());
        (range.start, !range.is_empty(), Reverse(range.end))
    });
    let mut parents: Vec<Option<usize>> = vec![None; list.len()];
    let around = |parents: &[Option<usize>], i: usize| parents.get(i).copied().flatten();
    let mut last: Option<usize> = None;
    for &i in &sorted {
        let Some(b) = list.get(i) else { continue };
        let range = &b.range;
        while let Some(o) = last
            && list.get(o).is_some_and(|o| o.range.end <= range.start)
        {
            last = around(&parents, o);
        }
        let fail = |problem| Err(Error::InvalidBox { index: i, problem });
        let mut parent = last;
        if range.is_empty() {
            if let Some(other) = b.inside {
                // It touches the other's end, or the other is around it.
                let ok = list.get(other).is_some_and(|o| {
                    let touches = o.range.start == range.start || o.range.end == range.start;
                    match o.range.is_empty() {
                        true => touches && other < i,
                        false => touches || last == Some(other),
                    }
                });
                if !ok {
                    return fail(BoxProblem::NotInside { other });
                }
                parent = Some(other);
            }
        } else {
            if let Some(other) = last
                && list.get(other).is_some_and(|o| o.range.end < range.end)
            {
                return fail(BoxProblem::PartialOverlap { other });
            }
            last = Some(i);
        }
        if let Some(slot) = parents.get_mut(i) {
            *slot = parent;
        }
    }

    // Each box with those inside it after it, in order.
    let mut held: Vec<Vec<usize>> = vec![Vec::new(); list.len()];
    let mut next = Vec::new();
    for &i in sorted.iter().rev() {
        match around(&parents, i).and_then(|p| held.get_mut(p)) {
            Some(held) => held.push(i),
            None => next.push(i),
        }
    }
    let mut places = vec![0; list.len()];
    let mut order: Vec<Ordered> = Vec::with_capacity(list.len());
    while let Some(i) = next.pop() {
        let Some(inline) = list.get(i) else { continue };
        if let Some(slot) = places.get_mut(i) {
            *slot = order.len();
        }
        let parent = around(&parents, i).and_then(|p| places.get(p).copied());
        let (depth, jump) = match parent.and_then(|p| order.get(p)) {
            None => (0, order.len()),
            Some(p) => (p.depth + 1, jump_past(&order, p)),
        };
        order.push(Ordered {
            index: i,
            inline: inline.clone(),
            place: order.len(),
            parent,
            depth,
            jump,
            first: 0,
            last: 0,
        });
        next.append(held.get_mut(i).unwrap_or(&mut Vec::new()));
    }
    Ok(order)
}

/// Where a box right inside `parent` jumps to: as far as the last two jumps
/// from there together if they are as long as each other, else to `parent`.
fn jump_past(order: &[Ordered], parent: &Ordered) -> usize {
    let first = order.get(parent.jump);
    let second = first.and_then(|b| order.get(b.jump));
    match (first, second) {
        (Some(a), Some(b)) if parent.depth - a.depth == a.depth - b.depth => b.place,
        _ => parent.place,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LTR: fn(usize) -> Direction = |_| Direction::LeftToRight;

    fn wide(range: Range<usize>, width: f32) -> InlineBox {
        let edge = InlineEdge::new(0.0, 0.0, width);
        InlineBox::new(range).edges(edge, edge)
    }

    #[test]
    fn boxes_sort_outer_first_and_keep_equal_ones_in_order() {
        let list = [2..4, 0..6, 2..5, 2..5, 5..6].map(InlineBox::new);
        let boxes = Boxes::new(
            "abcdef",
            &list,
            |_| WhiteSpace::Normal,
            LTR,
            &Inserted::default(),
        )
        .unwrap();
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
                Boxes::new(
                    "abcdef",
                    &list,
                    |_| WhiteSpace::Normal,
                    LTR,
                    &Inserted::default()
                )
                .err(),
                Some(Error::InvalidBox {
                    index,
                    problem: BoxProblem::PartialOverlap { other }
                })
            );
        }
    }

    #[test]
    fn edges_stay_with_the_first_and_the_last_visible_character() {
        let anchors = |text: &str, range| {
            let list = [InlineBox::new(range)];
            let boxes = Boxes::new(
                text,
                &list,
                |_| WhiteSpace::Normal,
                LTR,
                &Inserted::default(),
            )
            .unwrap();
            let b = &boxes.order[0];
            (b.first, b.last)
        };
        assert_eq!(anchors(" ab ", 0..4), (0, 2));
        assert_eq!(anchors("ab", 0..2), (0, 1));
        assert_eq!(anchors("a  b", 1..4), (1, 3));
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
        assert_eq!(anchors("a \n b", 1..4), (1, 2));
        assert_eq!(anchors("\r\na\r\n", 0..5), (0, 2));
        assert_eq!(anchors("a\r\n", 1..2), (1, 1));
    }

    #[test]
    fn empty_boxes_stay_with_the_text_before() {
        let anchor = |text: &str, list: &[InlineBox]| {
            let boxes = Boxes::new(
                text,
                list,
                |_| WhiteSpace::Normal,
                LTR,
                &Inserted::default(),
            )
            .unwrap();
            let last = boxes.order.iter().find(|b| b.index == list.len() - 1);
            last.map(|b| (b.first, b.last)).unwrap()
        };
        let empty = |at: usize| wide(at..at, 1.0);
        assert_eq!(anchor("ab", &[empty(0)]), (0, 0));
        assert_eq!(anchor("ab", &[empty(1)]), (0, 0));
        assert_eq!(anchor("a b", &[empty(2)]), (1, 1));
        // After a hard break, with what follows; not inside CR LF.
        assert_eq!(anchor("a\nb", &[empty(2)]), (2, 2));
        assert_eq!(anchor("a\r\nb", &[empty(2)]), (1, 1));
        assert_eq!(anchor("a\r\nb", &[empty(3)]), (3, 3));
        // At the start of the box it is in, and outside it.
        assert_eq!(
            anchor("a b", &[wide(2..3, 1.0), empty(2).inside(0)]),
            (2, 2)
        );
        assert_eq!(anchor("a b", &[wide(2..3, 1.0), empty(2)]), (1, 1));
        assert_eq!(anchor("a b", &[empty(2), empty(2).inside(0)]), (1, 1));
        // A line after the text, only for edges.
        assert!(
            Boxes::new(
                "",
                &[empty(0)],
                |_| WhiteSpace::Normal,
                LTR,
                &Inserted::default()
            )
            .unwrap()
            .line_after_text
        );
        assert!(
            Boxes::new(
                "a\n",
                &[empty(2)],
                |_| WhiteSpace::Normal,
                LTR,
                &Inserted::default()
            )
            .unwrap()
            .line_after_text
        );
        assert!(
            !Boxes::new(
                "a",
                &[empty(1)],
                |_| WhiteSpace::Normal,
                LTR,
                &Inserted::default()
            )
            .unwrap()
            .line_after_text
        );
        let bare = [InlineBox::new(2..2)];
        let boxes = Boxes::new(
            "a\n",
            &bare,
            |_| WhiteSpace::Normal,
            LTR,
            &Inserted::default(),
        )
        .unwrap();
        assert!(!boxes.line_after_text);
        assert!(boxes.on(&(0..2)).is_empty());
    }

    #[test]
    fn edges_stay_with_spaces_that_are_kept() {
        let anchors = |text: &str, range, white_space, around: &[InlineBox]| {
            let list = [&[InlineBox::new(range)][..], around].concat();
            let boxes =
                Boxes::new(text, &list, |_| white_space, LTR, &Inserted::default()).unwrap();
            let b = boxes.order.iter().find(|b| b.index == 0).unwrap();
            (b.first, b.last)
        };
        for white_space in [WhiteSpace::Pre, WhiteSpace::BreakSpaces] {
            assert_eq!(anchors(" ab ", 0..4, white_space, &[]), (0, 3));
        }
        let of = |text: &str, range, around: &[InlineBox]| {
            anchors(text, range, WhiteSpace::PreWrap, around)
        };
        assert_eq!(of("a b", 1..3, &[]), (1, 2));
        assert_eq!(of("ab  c", 0..4, &[]), (0, 1));
        // The padding of another box is after the spaces, so they show.
        let clone = wide(0..3, 1.0).decoration_break(DecorationBreak::Clone);
        assert_eq!(of("a b", 1..3, &[clone]), (1, 2));
        assert_eq!(of("a b", 1..3, &[wide(0..3, 1.0)]), (1, 2));
        assert_eq!(of("a  b", 1..4, &[wide(2..2, 1.0)]), (1, 3));
    }

    #[test]
    fn empty_boxes_sort_between_their_neighbours() {
        let empty = |at: usize| InlineBox::new(at..at);
        let order = |list: &[InlineBox]| -> Vec<(usize, Option<usize>)> {
            let boxes = Boxes::new(
                "abcdef",
                list,
                |_| WhiteSpace::Normal,
                LTR,
                &Inserted::default(),
            )
            .unwrap();
            let index = |p: usize| boxes.order[p].index;
            let of = |b: &Ordered| (b.index, b.parent.map(index));
            boxes.order.iter().map(of).collect()
        };
        // Outside both, in the first, in the second, and in a box inside.
        let two = [InlineBox::new(0..3), InlineBox::new(3..6)];
        let with = |b: InlineBox| order(&[two[0].clone(), two[1].clone(), b]);
        assert_eq!(with(empty(3)), [(0, None), (2, None), (1, None)]);
        assert_eq!(
            with(empty(3).inside(0)),
            [(0, None), (2, Some(0)), (1, None)]
        );
        assert_eq!(
            with(empty(3).inside(1)),
            [(0, None), (1, None), (2, Some(1))]
        );
        assert_eq!(with(empty(1)), [(0, None), (2, Some(0)), (1, None)]);
        // In each other, and in the order of the list.
        assert_eq!(
            order(&[empty(1), empty(1), empty(1).inside(0)]),
            [(0, None), (2, Some(0)), (1, None)]
        );
    }

    #[test]
    fn the_innermost_box_around_a_place_has_its_white_space() {
        use WhiteSpace::{NoWrap, Normal, Pre};
        let set = |range, ws| InlineBox::new(range).white_space(ws);
        let of = |list: &[InlineBox]| -> Vec<(Option<WhiteSpace>, bool)> {
            let boxes =
                Boxes::new("abcdefgh", list, |_| Normal, LTR, &Inserted::default()).unwrap();
            let at = |p| boxes.white_space_at(p);
            (0..=8).map(at).map(|w| (w.of_box, w.at_an_end)).collect()
        };
        // Two that touch inside another, one ending with it, and one that
        // says nothing.
        let list = [set(1..7, NoWrap), set(2..4, Pre), set(4..7, Normal)];
        let want = [
            (None, false),
            (None, true),
            (Some(NoWrap), true),
            (Some(Pre), false),
            (Some(NoWrap), true),
            (Some(Normal), false),
            (Some(Normal), false),
            (None, true),
            (None, false),
        ];
        assert_eq!(of(&list), want);
        let bare = [&list[..], &[InlineBox::new(2..3)]].concat();
        assert_eq!(of(&bare), want);
        assert!(
            of(&[InlineBox::new(0..8)])
                .iter()
                .all(|w| *w == (None, false))
        );
    }

    #[test]
    fn cloned_width_counts_every_box_on_the_line() {
        let list = [
            wide(0..9, 1.0).decoration_break(DecorationBreak::Clone),
            wide(3..6, 10.0).decoration_break(DecorationBreak::Clone),
            wide(3..4, 100.0).decoration_break(DecorationBreak::Clone),
            wide(0..9, 1000.0),
        ];
        let boxes = Boxes::new(
            "abcdefghijk",
            &list,
            |_| WhiteSpace::Normal,
            LTR,
            &Inserted::default(),
        )
        .unwrap();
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
    fn boxes_that_ended_are_jumped_over() {
        // Each ends one byte after the one in it.
        let text = "a".repeat(1000);
        let list: Vec<InlineBox> = (1..=900).rev().map(|end| InlineBox::new(0..end)).collect();
        let boxes = Boxes::new(
            &text,
            &list,
            |_| WhiteSpace::Normal,
            LTR,
            &Inserted::default(),
        )
        .unwrap();
        for at in 1..1000 {
            let on = boxes.on(&(at..at + 1));
            let want: Vec<usize> = (0..900 - at.min(900)).collect();
            assert_eq!(on.iter().map(|b| b.index).collect::<Vec<_>>(), want);
        }
        // Few steps from the innermost out to any.
        let mut most = 0;
        for start in 0..900 {
            let (mut i, mut steps) = (899, 0);
            while i > start {
                let b = &boxes.order[i];
                i = if b.jump >= start {
                    b.jump
                } else {
                    b.parent.unwrap()
                };
                steps += 1;
            }
            most = most.max(steps);
        }
        assert!(most <= 30, "{most} steps");
    }

    #[test]
    fn any_line_finds_its_boxes() {
        let list = [0..9, 1..3, 4..8, 5..6].map(InlineBox::new);
        let boxes = Boxes::new(
            "abcdefghijk",
            &list,
            |_| WhiteSpace::Normal,
            LTR,
            &Inserted::default(),
        )
        .unwrap();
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
