//! Lines of a paragraph that is shaped once (D40).

use core::ops::Range;

use crate::bidi::BidiParagraphs;
use crate::itemize::Item;
use crate::text::itemize_segments;
use crate::{Direction, Error, Glyph, GlyphRun, Segment, ShapeOptions, ShapedText, Shaper};

/// How much text, in bytes, a newly shaped end shares with the paragraph's
/// glyphs: it is shaped this far past the place where they are joined, and
/// must come out the same there.
///
/// The shaper says where a text can be broken, not where parts of two texts
/// can be joined. Its flag for that (HarfBuzz's `UNSAFE_TO_CONCAT`) also
/// counts every rule that was tried and did not apply, so in a font that
/// kerns the space it is on nearly every letter, and lines would be shaped
/// whole. What this check would miss is a rule that reaches over the join
/// and all of this text, and applies only because of where the line ends.
const OVERLAP: usize = 16;

/// A paragraph shaped once, to take lines from.
///
/// [`line`](Self::line) gives what [`shape_segments`](crate::shape_segments)
/// gives for the same line, but copies the glyphs from the paragraph where
/// it can. Only text at the ends of the line is shaped again, and only where
/// the shaper says that a break there changes it: inside joined Arabic, a
/// ligature or a kerned pair. The result is immutable, and can be shared
/// across threads.
#[derive(Clone, Debug)]
pub struct ShapedParagraph {
    shaped: ShapedText,
    /// For each run, where its text can be broken without changing it.
    clear: Vec<Vec<usize>>,
}

/// Shapes a part of an item.
type Shape<'f> = dyn FnMut(Range<usize>) -> Result<Vec<Glyph>, Error> + 'f;

/// One end of a line's item that is shaped again: the glyphs on the outside
/// of `at`. The paragraph's are right on the inside.
struct End {
    at: usize,
    glyphs: Vec<Glyph>,
}

impl ShapedParagraph {
    /// Shapes `paragraph`, a byte range of `text` and one of the paragraphs
    /// of `bidi`, as one line. `segments` are as for
    /// [`shape_segments`](crate::shape_segments).
    pub fn new(
        text: &str,
        paragraph: Range<usize>,
        bidi: &BidiParagraphs,
        segments: &[Segment<'_>],
    ) -> Result<Self, Error> {
        let shaped = crate::shape_segments(text, paragraph, bidi, segments)?;
        let clear = shaped
            .runs
            .iter()
            .map(|r| clear_places(&r.glyphs, r.level))
            .collect();
        Ok(Self { shaped, clear })
    }

    /// The paragraph set as one line.
    pub fn shaped(&self) -> &ShapedText {
        &self.shaped
    }

    /// Shapes `line`, a byte range inside the paragraph, as
    /// [`shape_segments`](crate::shape_segments) does: the runs, glyphs and
    /// positions are the same. Only [`Glyph::unsafe_to_break`] may differ,
    /// as it describes the text the glyph was shaped in.
    ///
    /// `text` and `bidi` must be those given to [`new`](Self::new), and
    /// `segments` the paragraph's that are on the line, cut to it; with
    /// others the glyphs are a mix of both.
    ///
    /// The cost depends on the length of the line, not of the paragraph.
    /// The line is still split into runs anew, as where it ends can change
    /// its bidi levels and scripts; a run that the paragraph does not have
    /// (such as a line of only digits out of Arabic text) is shaped whole.
    pub fn line(
        &self,
        text: &str,
        line: Range<usize>,
        bidi: &BidiParagraphs,
        segments: &[Segment<'_>],
    ) -> Result<ShapedText, Error> {
        self.counted_line(text, line, bidi, segments, &mut 0)
    }

    /// [`line`](Self::line), adding the bytes of text shaped again to
    /// `again`.
    fn counted_line(
        &self,
        text: &str,
        line: Range<usize>,
        bidi: &BidiParagraphs,
        segments: &[Segment<'_>],
        again: &mut usize,
    ) -> Result<ShapedText, Error> {
        itemize_segments(text, line, bidi, segments, |item, shaper, options| {
            let mut shape = |range: Range<usize>| {
                *again += range.len();
                shape_item(text, range, item, shaper, options)
            };
            match self.reuse(item, &mut shape)? {
                Some(glyphs) => Ok(glyphs),
                None => shape(item.range.clone()),
            }
        })
    }

    /// The glyphs of `item` from the paragraph's, with `shape` for its ends;
    /// `None` if it has to be shaped whole.
    fn reuse(&self, item: &Item, shape: &mut Shape<'_>) -> Result<Option<Vec<Glyph>>, Error> {
        let Some((run, clear)) = self.run_for(item) else {
            return Ok(None);
        };
        if run.range == item.range {
            return Ok(Some(run.glyphs.clone()));
        }
        let Range { start, end } = item.range;
        let is_clear = |at: usize| clear.binary_search(&at).is_ok();

        let head = if start == run.range.start || is_clear(start) {
            End {
                at: start,
                glyphs: Vec::new(),
            }
        } else if let Some(head) = shape_head(run, clear, &item.range, shape)? {
            head
        } else {
            return Ok(None);
        };
        let tail = if end == run.range.end || is_clear(end) {
            End {
                at: end,
                glyphs: Vec::new(),
            }
        } else if let Some(tail) = shape_tail(run, clear, head.at..end, shape)? {
            tail
        } else {
            return Ok(None);
        };

        let middle = glyphs_in(&run.glyphs, run.level, head.at..tail.at);
        let mut parts = [&head.glyphs, middle, &tail.glyphs];
        if is_rtl(run.level) {
            parts.reverse();
        }
        Ok(Some(parts.concat()))
    }

    /// The paragraph's run that shares the most text with `item`, of those
    /// shaped in the same way, and where it can be broken.
    fn run_for(&self, item: &Item) -> Option<(&GlyphRun, &[usize])> {
        let runs = &self.shaped.runs;
        let first = runs.partition_point(|r| r.range.end <= item.range.start);
        let clear = self.clear.get(first..).unwrap_or_default();
        runs.get(first..)
            .unwrap_or_default()
            .iter()
            .zip(clear)
            .take_while(|(r, _)| r.range.start < item.range.end)
            .filter(|(r, _)| {
                r.font == item.font
                    && r.script == item.script
                    && is_rtl(r.level) == is_rtl(item.level)
            })
            .max_by_key(|(r, _)| {
                r.range.end.min(item.range.end) - r.range.start.max(item.range.start)
            })
            .map(|(r, clear)| (r, clear.as_slice()))
    }
}

/// Shapes the start of `item` up to a place from which the glyphs of `run`
/// are right, the first there is.
fn shape_head(
    run: &GlyphRun,
    clear: &[usize],
    item: &Range<usize>,
    shape: &mut Shape<'_>,
) -> Result<Option<End>, Error> {
    let first = clear.partition_point(|&c| c <= item.start.max(run.range.start));
    let mut step = 0;
    loop {
        let ends = clear.get(first + step).and_then(|&at| {
            let until = clear.partition_point(|&c| c < at + OVERLAP);
            Some((at, *clear.get(until)?))
        });
        let Some((at, until)) = ends.filter(|e| e.1 < item.end) else {
            return Ok(None);
        };
        let glyphs = shape(item.start..until)?;
        if joins(&glyphs, run, at, at..until) {
            return Ok(Some(End {
                at,
                glyphs: glyphs_in(&glyphs, run.level, item.start..at).to_vec(),
            }));
        }
        step = 2 * step + 1;
    }
}

/// Shapes the end of `within` from a place up to which the glyphs of `run`
/// are right, the last there is. They are right from the start of `within`.
fn shape_tail(
    run: &GlyphRun,
    clear: &[usize],
    within: Range<usize>,
    shape: &mut Shape<'_>,
) -> Result<Option<End>, Error> {
    let count = clear.partition_point(|&c| c < within.end.min(run.range.end));
    let mut step = 1;
    loop {
        let ends = count.checked_sub(step).and_then(|i| {
            let &at = clear.get(i)?;
            let since = clear.partition_point(|&c| c + OVERLAP <= at);
            Some((at, *clear.get(since.checked_sub(1)?)?))
        });
        let Some((at, since)) = ends.filter(|e| e.1 >= within.start) else {
            return Ok(None);
        };
        let glyphs = shape(since..within.end)?;
        if joins(&glyphs, run, at, since..at) {
            return Ok(Some(End {
                at,
                glyphs: glyphs_in(&glyphs, run.level, at..within.end).to_vec(),
            }));
        }
        step *= 2;
    }
}

/// `glyphs` can be joined to those of `run` at `at`: a break there changes
/// neither, and the text `both` have is the same in them.
fn joins(glyphs: &[Glyph], run: &GlyphRun, at: usize, both: Range<usize>) -> bool {
    let same = |a: &Glyph, b: &Glyph| {
        let unsafe_to_break = b.unsafe_to_break;
        Glyph {
            unsafe_to_break,
            ..*a
        } == *b
    };
    let a = glyphs_in(glyphs, run.level, both.clone());
    let b = glyphs_in(&run.glyphs, run.level, both);
    clear_places(glyphs, run.level).binary_search(&at).is_ok()
        && a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| same(a, b))
}

/// Where the clusters of `glyphs` start, in text order, without those that
/// a break before would change. Empty if the clusters are not in order.
fn clear_places(glyphs: &[Glyph], level: u8) -> Vec<usize> {
    let mut places: Vec<(usize, bool)> = Vec::new();
    for g in glyphs {
        let at = g.cluster as usize;
        match places.last_mut() {
            Some((last, clear)) if *last == at => *clear &= !g.unsafe_to_break,
            _ => places.push((at, !g.unsafe_to_break)),
        }
    }
    if is_rtl(level) {
        places.reverse();
    }
    if !places.is_sorted_by(|a, b| a.0 < b.0) {
        return Vec::new();
    }
    places
        .into_iter()
        .filter_map(|(at, clear)| clear.then_some(at))
        .collect()
}

/// The glyphs whose clusters start in `range`, of a run in visual order.
fn glyphs_in(glyphs: &[Glyph], level: u8, range: Range<usize>) -> &[Glyph] {
    let count =
        |before: &dyn Fn(usize) -> bool| glyphs.partition_point(|g| before(g.cluster as usize));
    let part = if is_rtl(level) {
        count(&|c| c >= range.end)..count(&|c| c >= range.start)
    } else {
        count(&|c| c < range.start)..count(&|c| c < range.end)
    };
    glyphs.get(part).unwrap_or_default()
}

fn is_rtl(level: u8) -> bool {
    Direction::from_level(level) == Direction::RightToLeft
}

/// Shapes `range`, a part of `item`, with the text around it as context.
pub(crate) fn shape_item(
    text: &str,
    range: Range<usize>,
    item: &Item,
    shaper: &Shaper,
    options: &ShapeOptions,
) -> Result<Vec<Glyph>, Error> {
    shaper.shape_range(
        text,
        range,
        Some(Direction::from_level(item.level)),
        Some(item.script),
        options,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use otf_fonts_core::{Font, Variations};

    /// The bytes shaped again for a line of `text`.
    fn again(font: &str, text: &str, line: Range<usize>) -> usize {
        let path = format!("{}/../../{font}", env!("CARGO_MANIFEST_DIR"));
        let font = Font::from_bytes(std::fs::read(path).unwrap().into(), 0).unwrap();
        let stack = [Shaper::new(&font, &Variations::new()).unwrap()];
        let options = ShapeOptions::new(16.0);
        let bidi = BidiParagraphs::new(text, None);
        let segment = |r| [Segment::new(r, &stack, &options)];
        let all = 0..text.len();
        let whole = ShapedParagraph::new(text, all.clone(), &bidi, &segment(all)).unwrap();
        let mut again = 0;
        whole
            .counted_line(text, line.clone(), &bidi, &segment(line), &mut again)
            .unwrap();
        again
    }

    #[test]
    fn only_unsafe_ends_are_shaped_again() {
        // It kerns, so many letters are unsafe to join.
        let latin = "crates/otf-fonts-bundled/fonts/NotoSans-Regular.ttf";
        let text = "an office, an office. ".repeat(40);
        let line = 22 * 10;
        // Between words nothing is.
        assert_eq!(again(latin, &text, 3..line), 0);
        // Inside a ligature, a few characters at that end are.
        let inside = text.find("ffi").unwrap() + 1;
        let few = 1..=OVERLAP + 8;
        assert!(few.contains(&again(latin, &text, inside..line)));
        assert!(few.contains(&again(latin, &text, 0..line + inside)));

        let arabic = "corpus/fonts/NotoSansArabic-Regular.ttf";
        let phrase = "السلام عليكم ورحمة الله ";
        let text = phrase.repeat(20);
        let word = text.find("عليكم").unwrap();
        let line = word + phrase.len() * 8;
        assert_eq!(again(arabic, &text, word..line), 0);
        // Inside a word, that word and the next.
        let few = 1..=OVERLAP + 24;
        assert!(few.contains(&again(arabic, &text, word + 4..line)));
        assert!(few.contains(&again(arabic, &text, word..line + 4)));
    }
}
