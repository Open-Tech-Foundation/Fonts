//! The white space of a text, to find what a line leaves out at its end
//! without a scan of it: every place where a line can end asks (D41).

use core::ops::Range;

use crate::breaks::{NO_BREAK_SPACE, is_hard_break};
use crate::{Span, WhiteSpace};

/// Stretches of text, in order and apart.
#[derive(Clone, Debug, Default)]
struct Stretches(Vec<Range<usize>>);

impl Stretches {
    /// Adds `range`, after all others, to the stretch that ends there or as
    /// its own.
    fn add(&mut self, range: Range<usize>) {
        if !self.extend(&range) {
            self.0.push(range);
        }
    }

    /// Adds `range` only to a stretch that ends there; whether there is one.
    fn extend(&mut self, range: &Range<usize>) -> bool {
        let last = self.0.last_mut().filter(|s| s.end == range.start);
        last.map(|last| last.end = range.end).is_some()
    }

    /// Where the stretch that `end` is in, or at the end of, starts; `end` if
    /// there is none.
    fn start(&self, end: usize) -> usize {
        let i = self.0.partition_point(|s| s.end < end);
        self.0.get(i).map_or(end, |s| s.start.min(end))
    }
}

/// Characters with the Bidi_Control property (UAX #9).
fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// The bidi controls that the caller put in the text, which spaces go through
/// as if they were not there (CSS Text 4 §4.3.1).
#[derive(Clone, Debug, Default)]
pub(crate) struct Inserted(Stretches);

impl Inserted {
    /// Those of `spans`, which tile `text`.
    pub fn new(text: &str, spans: &[Span<'_>]) -> Self {
        let mut new = Self::default();
        for span in spans.iter().filter(|s| s.inserted_controls) {
            let part = text.get(span.range.clone()).unwrap_or_default();
            for (i, c) in part.char_indices().filter(|(_, c)| is_bidi_control(*c)) {
                let at = span.range.start + i;
                new.0.add(at..at + c.len_utf8());
            }
        }
        new
    }

    /// Where the text goes on after those at `at`; `at` if there are none.
    pub fn past(&self, at: usize) -> usize {
        let i = self.0.0.partition_point(|s| s.end <= at);
        let here = self.0.0.get(i).filter(|s| s.start <= at);
        here.map_or(at, |s| s.end)
    }

    /// Of `text` without its spaces that are not no-break ones and the controls
    /// among them, from `at` on: where the rest starts.
    pub fn past_white(&self, text: &str, mut at: usize) -> usize {
        loop {
            let from = self.past(at);
            let rest = text.get(from..).unwrap_or_default();
            let visible = |c: char| !c.is_whitespace() || c == NO_BREAK_SPACE;
            let to = from + rest.find(visible).unwrap_or(rest.len());
            if to == at {
                return at;
            }
            at = to;
        }
    }
}

/// Where a text has white space that lines leave out, or let hang.
#[derive(Clone, Debug, Default)]
pub(crate) struct Trailing {
    /// Spaces that are removed or hang at the end of a line, and hard breaks.
    /// Here and below, a stretch goes on through the controls in [`Inserted`].
    out: Stretches,
    /// All white space but no-break spaces is in `out`.
    all_out: bool,
    /// Where each space that hangs ends.
    hanging: Vec<usize>,
    /// Every space and hard break, whatever its `white-space`; for an
    /// ellipsis, which none is kept before.
    hidden: Stretches,
    /// The same with no-break spaces.
    white: Stretches,
}

impl Trailing {
    /// `white_space` gives that of the character at a byte of `text`.
    pub fn new(text: &str, white_space: impl Fn(usize) -> WhiteSpace, inserted: &Inserted) -> Self {
        let mut controls = inserted.0.0.iter().peekable();
        let mut new = Self {
            all_out: true,
            ..Self::default()
        };
        for (i, c) in text.char_indices() {
            if !c.is_whitespace() {
                if let Some(run) = controls.next_if(|run| run.start == i) {
                    for stretches in [&mut new.out, &mut new.hidden, &mut new.white] {
                        stretches.extend(run);
                    }
                }
                continue;
            }
            let end = i + c.len_utf8();
            new.white.add(i..end);
            // A no-break space is no white space in CSS (CSS Text 3 §4).
            if c == NO_BREAK_SPACE {
                continue;
            }
            new.hidden.add(i..end);
            if !is_hard_break(c) {
                match white_space(i) {
                    WhiteSpace::Pre | WhiteSpace::BreakSpaces => {
                        new.all_out = false;
                        continue;
                    }
                    WhiteSpace::PreWrap => new.hanging.push(end),
                    WhiteSpace::Normal | WhiteSpace::NoWrap | WhiteSpace::PreLine => {}
                }
            }
            new.out.add(i..end);
        }
        new
    }

    /// Where the text up to `end` ends without the spaces that are removed or
    /// hang, and the hard breaks.
    pub fn start(&self, text: &str, end: usize) -> usize {
        // Nearly always there is no space or just one, which needs no search.
        let mut before = text.get(..end).unwrap_or_default().chars();
        let is_text =
            |c: Option<char>| c.is_some_and(|c| !c.is_whitespace() && !is_bidi_control(c));
        match before.next_back() {
            Some(' ') if self.all_out && is_text(before.next_back()) => end - 1,
            c if is_text(c) => end,
            _ => self.out.start(end),
        }
    }

    /// Where the last space in `range` that hangs ends.
    pub fn last_hanging(&self, range: Range<usize>) -> Option<usize> {
        if self.hanging.is_empty() {
            return None;
        }
        let count = self.hanging.partition_point(|&h| h <= range.end);
        let last = count.checked_sub(1).and_then(|i| self.hanging.get(i));
        last.copied().filter(|&h| h > range.start)
    }

    /// Where the text up to `end` ends without any spaces or hard breaks.
    pub fn visible_end(&self, end: usize) -> usize {
        self.hidden.start(end)
    }

    /// The same, also without no-break spaces.
    pub fn trimmed_end(&self, end: usize) -> usize {
        self.white.start(end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretches_go_by_the_white_space_of_each_character() {
        use WhiteSpace::{Normal, Pre, PreWrap};
        let of = |text: &str, all: &[WhiteSpace]| {
            let trailing = Trailing::new(text, |i| all[i], &Inserted::default());
            let starts = (0..=text.len())
                .map(|end| trailing.start(text, end))
                .collect();
            let visible = (0..=text.len()).map(|e| trailing.visible_end(e)).collect();
            (starts, visible)
        };
        let same = |all: Vec<usize>| (all.clone(), all);
        assert_eq!(of("a  b", &[Normal; 4]), same(vec![0, 1, 1, 1, 4]));
        assert_eq!(of(" \na", &[Normal; 3]), same(vec![0, 0, 0, 3]));
        assert_eq!(of("", &[]), same(vec![0]));
        // Kept spaces end a stretch.
        assert_eq!(
            of("a   b", &[Normal, Normal, Pre, Normal, Normal]),
            (vec![0, 1, 1, 3, 3, 5], vec![0, 1, 1, 1, 1, 5])
        );
        let trailing = Trailing::new("a  \nb ", |_| PreWrap, &Inserted::default());
        assert_eq!(trailing.last_hanging(1..4), Some(3));
        assert_eq!(trailing.last_hanging(1..2), Some(2));
        assert_eq!(trailing.last_hanging(3..5), None);
        assert_eq!(trailing.last_hanging(0..1), None);
    }

    #[test]
    fn a_no_break_space_is_no_space() {
        let text = "a \u{a0} ";
        let trailing = Trailing::new(text, |_| WhiteSpace::Normal, &Inserted::default());
        assert_eq!(trailing.start(text, 5), 4);
        assert_eq!(trailing.visible_end(4), 4);
        assert_eq!(trailing.trimmed_end(5), 1);
    }

    #[test]
    fn spaces_go_through_inserted_controls_only() {
        use WhiteSpace::{Normal, Pre, PreWrap};
        const FONTS: &[otf_fonts_shape::Shaper] = &[];
        let style = crate::Style::new(FONTS, 16.0);
        // Two spaces around one, one after text, and one before a break.
        let text = "a \u{2069} \u{2069}b\u{2069} \u{202c}\u{2069}\n";
        let of = |inserted: bool| {
            let spans = [Span::text(0..text.len(), style).inserted_controls(inserted)];
            Inserted::new(text, &spans)
        };
        let start = |inserted, white_space, end| {
            let trailing = Trailing::new(text, |_| white_space, &of(inserted));
            trailing.start(text, end)
        };
        for white_space in [Normal, PreWrap] {
            assert_eq!(
                [2, 5, 6, 9].map(|end| start(true, white_space, end)),
                [1; 4]
            );
            assert_eq!(start(true, white_space, 10), 10);
            // The control right after text stays with it.
            assert_eq!(start(true, white_space, 13), 13);
            assert_eq!(
                [14, 17, 20, 21].map(|end| start(true, white_space, end)),
                [13; 4]
            );
            assert_eq!(
                [2, 5, 6, 9].map(|end| start(false, white_space, end)),
                [1, 5, 5, 9]
            );
            assert_eq!(
                [14, 20, 21].map(|end| start(false, white_space, end)),
                [13, 20, 20]
            );
        }
        // Spaces that are kept are no stretch for them to go on.
        assert_eq!([2, 5, 6, 9].map(|end| start(true, Pre, end)), [2, 5, 6, 9]);
        let trailing = Trailing::new(text, |_| Normal, &of(true));
        assert_eq!((trailing.visible_end(9), trailing.trimmed_end(9)), (1, 1));

        let inserted = of(true);
        assert_eq!(
            [0, 2, 5, 14, 17].map(|at| inserted.past(at)),
            [0, 5, 5, 20, 20]
        );
        assert_eq!(
            [0, 1, 2, 13].map(|at| inserted.past_white(text, at)),
            [0, 9, 9, 21]
        );
        assert_eq!(of(false).past_white(text, 1), 2);
    }
}
