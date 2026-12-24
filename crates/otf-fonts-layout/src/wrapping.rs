//! Where lines may break, by the settings of the text there: CSS
//! `white-space`, `word-break` and `overflow-wrap`, which are inherited and
//! so can differ inside a paragraph (D40).

use crate::boxes::Boxes;
use crate::breaks::is_space;
use crate::spans::{Prepared, Span, Style};
use crate::{LayoutOptions, OverflowWrap, WhiteSpace, WordBreak};

/// The settings of some text.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wrapping {
    pub white_space: WhiteSpace,
    pub word_break: WordBreak,
    pub overflow_wrap: OverflowWrap,
}

impl Wrapping {
    /// The settings of `style`, with those it leaves out from `self`.
    fn with(self, style: &Style<'_>) -> Self {
        Self {
            white_space: style.white_space.unwrap_or(self.white_space),
            word_break: style.word_break.unwrap_or(self.word_break),
            overflow_wrap: style.overflow_wrap.unwrap_or(self.overflow_wrap),
        }
    }
}

/// The settings all over a paragraph's text.
#[derive(Clone, Debug)]
pub(crate) struct Wrappings {
    /// Those of the paragraph: the base style's, else the options'.
    pub paragraph: Wrapping,
    /// Stretches of text with the same, each with where it ends. Inline
    /// objects have the paragraph's.
    stretches: Vec<(usize, Wrapping)>,
}

impl Wrappings {
    pub fn new(base: &Style<'_>, spans: &[Span<'_>], options: &LayoutOptions) -> Self {
        let paragraph = Wrapping {
            white_space: options.white_space,
            word_break: options.word_break,
            overflow_wrap: options.overflow_wrap,
        };
        let paragraph = paragraph.with(base);
        let mut stretches: Vec<(usize, Wrapping)> = Vec::new();
        for span in spans {
            let own = span.style().map_or(paragraph, |s| paragraph.with(s));
            match stretches.last_mut() {
                Some((end, last)) if *last == own => *end = span.range.end,
                _ => stretches.push((span.range.end, own)),
            }
        }
        Self {
            paragraph,
            stretches,
        }
    }

    /// The settings of the character at `pos`.
    pub fn at(&self, pos: usize) -> Wrapping {
        let i = match self.stretches.len() {
            0 | 1 => 0,
            _ => self.stretches.partition_point(|s| s.0 <= pos),
        };
        self.stretches.get(i).map_or(self.paragraph, |s| s.1)
    }

    /// Every setting in use, some more than once.
    pub fn all(&self) -> impl Iterator<Item = Wrapping> {
        let own = self.stretches.iter().map(|s| s.1);
        let none = self.stretches.is_empty().then_some(self.paragraph);
        own.chain(none)
    }

    /// Whether a line can wrap before the character at `pos`, if there is an
    /// opportunity.
    ///
    /// CSS Text 3 §5.1: after a space, which disappears at the end of a line,
    /// the `white-space` of the space decides, and between two other
    /// characters that of the nearest element that has both. Spans say which
    /// text is alike, not which element holds it. So a box that has both and
    /// says its `white-space` decides, and where one that says it starts or
    /// ends, what is around it. Without such a box, spans that agree decide,
    /// and between others the paragraph does.
    pub fn wraps_at(&self, text: &str, pos: usize, prep: &Prepared<'_>, boxes: &Boxes) -> bool {
        let paragraph = self.paragraph.white_space;
        if self.stretches.len() <= 1 && !boxes.have_white_space() {
            return self.at(pos).white_space.wraps();
        }
        let before = text.get(..pos).and_then(|t| t.chars().next_back());
        let before_at = pos - before.map_or(0, char::len_utf8);
        let (a, b) = (self.at(before_at), self.at(pos));
        if before.is_some_and(is_space) {
            return a.white_space.wraps();
        }
        let around = boxes.white_space_at(pos);
        let decides = match around.of_box {
            _ if !around.at_an_end && prep.span_at(before_at) == prep.span_at(pos) => a.white_space,
            Some(white_space) => white_space,
            None if !around.at_an_end && a.white_space == b.white_space => a.white_space,
            None => paragraph,
        };
        decides.wraps()
    }
}
