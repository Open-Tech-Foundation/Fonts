//! The white space of a text, to find what a line leaves out at its end
//! without a scan of it: every place where a line can end asks (D41).

use core::ops::Range;

use crate::WhiteSpace;
use crate::breaks::{NO_BREAK_SPACE, is_hard_break};

/// Stretches of text, in order and apart.
#[derive(Clone, Debug, Default)]
struct Stretches(Vec<Range<usize>>);

impl Stretches {
    /// Adds `range`, after all others, to the stretch that ends there or as
    /// its own.
    fn add(&mut self, range: Range<usize>) {
        match self.0.last_mut() {
            Some(last) if last.end == range.start => last.end = range.end,
            _ => self.0.push(range),
        }
    }

    /// Where the stretch that `end` is in, or at the end of, starts; `end` if
    /// there is none.
    fn start(&self, end: usize) -> usize {
        let i = self.0.partition_point(|s| s.end < end);
        self.0.get(i).map_or(end, |s| s.start.min(end))
    }
}

/// Where a text has white space that lines leave out, or let hang.
#[derive(Clone, Debug, Default)]
pub(crate) struct Trailing {
    /// Spaces that are removed or hang at the end of a line, and hard breaks.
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
    pub fn new(text: &str, white_space: impl Fn(usize) -> WhiteSpace) -> Self {
        let mut new = Self {
            all_out: true,
            ..Self::default()
        };
        for (i, c) in text.char_indices() {
            if !c.is_whitespace() {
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
        let is_text = |c: Option<char>| c.is_some_and(|c| !c.is_whitespace());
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
            let trailing = Trailing::new(text, |i| all[i]);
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
        let trailing = Trailing::new("a  \nb ", |_| PreWrap);
        assert_eq!(trailing.last_hanging(1..4), Some(3));
        assert_eq!(trailing.last_hanging(1..2), Some(2));
        assert_eq!(trailing.last_hanging(3..5), None);
        assert_eq!(trailing.last_hanging(0..1), None);
    }

    #[test]
    fn a_no_break_space_is_no_space() {
        let text = "a \u{a0} ";
        let trailing = Trailing::new(text, |_| WhiteSpace::Normal);
        assert_eq!(trailing.start(text, 5), 4);
        assert_eq!(trailing.visible_end(4), 4);
        assert_eq!(trailing.trimmed_end(5), 1);
    }
}
