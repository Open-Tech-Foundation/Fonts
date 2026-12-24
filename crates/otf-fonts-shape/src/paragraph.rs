//! Lines of a paragraph that is shaped once (D40).

use core::ops::Range;

use crate::bidi::BidiParagraphs;
use crate::itemize::Item;
use crate::text::itemize_segments;
use crate::{Direction, Error, Glyph, Segment, ShapeOptions, ShapedText, Shaper};

/// A paragraph shaped once, to take lines from.
///
/// [`line`](Self::line) gives what [`shape_segments`](crate::shape_segments)
/// gives for the same line, but copies the glyphs from the paragraph where
/// the line starts and ends at places the shaper calls safe to break, as it
/// nearly always does between words. Elsewhere (inside joined Arabic, a
/// ligature or a kerned pair) it shapes the line. The result is immutable,
/// and can be shared across threads.
#[derive(Clone, Debug)]
pub struct ShapedParagraph {
    shaped: ShapedText,
    /// For each run, where its text can be broken without changing it.
    clear: Vec<Vec<usize>>,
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
    /// The line is split into runs anew, as where it ends can change its bidi
    /// levels and scripts. A run is shaped again, whole and with the text
    /// around it as context, if a break at either of its ends is not safe,
    /// or if the paragraph has no such run (digits on a line of their own out
    /// of Arabic text). A rule of the font can reach any distance from the
    /// break, so shaping less than the run could be wrong.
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
            if let Some(glyphs) = self.reuse(item) {
                return Ok(glyphs);
            }
            *again += item.range.len();
            shape_item(text, item, shaper, options)
        })
    }

    /// The glyphs of `item` from the paragraph's, if cutting it out of them
    /// changes nothing.
    fn reuse(&self, item: &Item) -> Option<Vec<Glyph>> {
        let Range { start, end } = item.range;
        let runs = &self.shaped.runs;
        let i = runs.partition_point(|r| r.range.end <= start);
        let (run, clear) = (runs.get(i)?, self.clear.get(i)?);
        let same = run.font == item.font
            && run.script == item.script
            && is_rtl(run.level) == is_rtl(item.level);
        if !same {
            return None;
        }
        if run.range == item.range {
            return Some(run.glyphs.clone());
        }
        let is_clear = |at: usize| clear.binary_search(&at).is_ok();
        let cuts_clear = (start == run.range.start || is_clear(start))
            && (end == run.range.end || is_clear(end));
        cuts_clear.then(|| glyphs_in(&run.glyphs, run.level, item.range.clone()).to_vec())
    }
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

/// Shapes `item`, with the text around it as context.
pub(crate) fn shape_item(
    text: &str,
    item: &Item,
    shaper: &Shaper,
    options: &ShapeOptions,
) -> Result<Vec<Glyph>, Error> {
    shaper.shape_range(
        text,
        item.range.clone(),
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
    fn only_lines_cut_where_shaping_crosses_are_shaped_again() {
        let latin = "crates/otf-fonts-bundled/fonts/NotoSans-Regular.ttf";
        let text = "an office, an office. ".repeat(40);
        let line = 22 * 10;
        // Between words, and between most letters, nothing is.
        assert_eq!(again(latin, &text, 3..line), 0);
        assert_eq!(again(latin, &text, 1..line), 0);
        // Inside a ligature the line is, and no more than it.
        let inside = text.find("ffi").unwrap() + 1;
        assert_eq!(again(latin, &text, inside..line), line - inside);
        assert_eq!(again(latin, &text, 0..line + inside), line + inside);

        let arabic = "corpus/fonts/NotoSansArabic-Regular.ttf";
        let phrase = "السلام عليكم ورحمة الله ";
        let text = phrase.repeat(20);
        let word = text.find("عليكم").unwrap();
        let line = word + phrase.len() * 8;
        assert_eq!(again(arabic, &text, word..line), 0);
        assert_eq!(again(arabic, &text, word + 4..line), line - word - 4);
        assert_eq!(again(arabic, &text, word..line + 4), line + 4 - word);

        // Only the run that is cut there.
        let text = "شكرا office שלום, office";
        let cut = text.rfind("ffi").unwrap() + 1;
        assert_eq!(again(latin, text, 0..cut), "of".len());
    }
}
