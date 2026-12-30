//! Lines of a paragraph that is shaped once (D40).

use core::ops::Range;
use std::collections::HashMap;

use otf_fonts_core::Tag;

use crate::bidi::BidiParagraphs;
use crate::itemize::Item;
use crate::shaper::{Runs, context};
use crate::text::itemize_segments;
use crate::unicode::{is_neutral_script, script, script_tag};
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
    /// The characters that start inside a grapheme cluster, in order.
    inside: Vec<usize>,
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
        Self::with(text, paragraph, bidi, segments, &mut ShapedPieces::new())
    }

    /// Shapes every paragraph of `bidi`, in order, as [`new`](Self::new) does
    /// each. For many short ones this is faster, as they share what it takes to
    /// set up a font.
    ///
    /// `segments` are those of the whole text. One can go on over the end of a
    /// paragraph; no text shapes across it.
    pub fn all(
        text: &str,
        bidi: &BidiParagraphs,
        segments: &[Segment<'_>],
    ) -> Result<Vec<Self>, Error> {
        let mut shared = ShapedPieces::new();
        let mut rest = segments;
        let mut own: Vec<Segment<'_>> = Vec::new();
        let paragraphs = bidi.paragraphs().map(|(range, _)| {
            let ended = rest.iter().take_while(|s| s.range.end <= range.start);
            rest = rest.get(ended.count()..).unwrap_or_default();
            let on = rest.iter().take_while(|s| s.range.start < range.end);
            own.clear();
            own.extend(on.map(|s| {
                let cut = s.range.start.max(range.start)..s.range.end.min(range.end);
                Segment::new(cut, s.stack, s.options)
            }));
            Self::with(text, range, bidi, &own, &mut shared)
        });
        paragraphs.collect()
    }

    /// [`new`](Self::new) with what other paragraphs left in `shared`.
    fn with<'a>(
        text: &str,
        paragraph: Range<usize>,
        bidi: &BidiParagraphs,
        segments: &[Segment<'a>],
        shared: &mut ShapedPieces<'a>,
    ) -> Result<Self, Error> {
        let shape =
            |item: &Item, shaper: &'a Shaper, options: &'a ShapeOptions| match item.range.len() {
                0..=SHORT_RUN => Ok(shared.shape(text, item, shaper, options)?.to_vec()),
                _ => shape_item(text, item, shaper, options, &mut shared.runs),
            };
        let (shaped, inside) = itemize_segments(text, paragraph, bidi, segments, shape)?;
        let clear = shaped
            .runs
            .iter()
            .map(|r| clear_places(&r.glyphs, r.level))
            .collect();
        Ok(Self {
            shaped,
            clear,
            inside,
        })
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
        let mut shared = Runs::default();
        let (shaped, _) = itemize_segments(text, line, bidi, segments, |item, shaper, options| {
            if let Some(glyphs) = self.reuse(item) {
                return Ok(glyphs);
            }
            *again += item.range.len();
            shape_item(text, item, shaper, options, &mut shared)
        })?;
        Ok(shaped)
    }

    /// The level and the glyphs of `line`, if [`line`](Self::line) is sure to
    /// give just one run for it. `None` says nothing about the line.
    ///
    /// This is much cheaper, as it does not split the line into runs, and
    /// does not copy glyphs of the paragraph. It is to measure many short
    /// pieces, of which `pieces` keeps those that had to be shaped again.
    /// `text` and `bidi` must be those given to [`new`](Self::new), and
    /// `segment` the one of the paragraph's that the line is in.
    pub fn piece<'p, 'a>(
        &'p self,
        text: &str,
        line: &Range<usize>,
        bidi: &BidiParagraphs,
        segment: &Segment<'a>,
        pieces: &'p mut ShapedPieces<'a>,
    ) -> Result<Option<(u8, &'p [Glyph])>, Error> {
        let runs = &self.shaped.runs;
        let i = runs.partition_point(|r| r.range.end <= line.start);
        let Some(run) = runs.get(i) else {
            return Ok(None);
        };
        let holds = |r: &Range<usize>| r.start <= line.start && line.end <= r.end;
        // On its own the line has the same grapheme clusters, at one level.
        let splits = |at: usize| self.inside.binary_search(&at).is_ok();
        let part = text.get(line.clone()).unwrap_or_default();
        if part.is_empty()
            || !holds(&run.range)
            || !holds(&segment.range)
            || splits(line.start)
            || splits(line.end)
            || !bidi.keeps_level(line, run.level)
        {
            return Ok(None);
        }
        // Neutral text takes the font of the text before it, so the first
        // cluster could get another here, but not where all of the run has the
        // first font of the stack.
        let first_real = part.starts_with(|c| !is_neutral_script(script(c)));
        if run.font != 0 && (!first_real || self.misses_in(line)) {
            return Ok(None);
        }
        let own_script = if first_real {
            run.script
        } else {
            match script_alone(part, run.script) {
                Some(script) => script,
                None => return Ok(None),
            }
        };
        if own_script == run.script
            && let Some(glyphs) = self.cut(i, line)
        {
            return Ok(Some((run.level, glyphs)));
        }
        let Some(shaper) = segment.stack.get(run.font) else {
            return Ok(None);
        };
        let item = Item {
            range: line.clone(),
            level: run.level,
            script: own_script,
            font: run.font,
            segment: 0,
        };
        let glyphs = pieces.shape(text, &item, shaper, segment.options)?;
        Ok(Some((run.level, glyphs)))
    }

    /// No font covers some of the text of `line`.
    fn misses_in(&self, line: &Range<usize>) -> bool {
        let missing = &self.shaped.missing;
        let i = missing.partition_point(|m| m.end <= line.start);
        missing.get(i).is_some_and(|m| m.start < line.end)
    }

    /// The glyphs of `item` from the paragraph's, if cutting it out of them
    /// changes nothing.
    fn reuse(&self, item: &Item) -> Option<Vec<Glyph>> {
        let runs = &self.shaped.runs;
        let i = runs.partition_point(|r| r.range.end <= item.range.start);
        let run = runs.get(i)?;
        let same = run.font == item.font
            && run.script == item.script
            && is_rtl(run.level) == is_rtl(item.level);
        same.then(|| self.cut(i, &item.range).map(<[Glyph]>::to_vec))?
    }

    /// The glyphs of `range`, which starts in the run `i`, if a break at its
    /// ends does not change them.
    fn cut(&self, i: usize, range: &Range<usize>) -> Option<&[Glyph]> {
        let (run, clear) = (self.shaped.runs.get(i)?, self.clear.get(i)?);
        if run.range == *range {
            return Some(&run.glyphs);
        }
        let Range { start, end } = *range;
        let from = clear.partition_point(|&at| at < start);
        let clear = clear.get(from..).unwrap_or_default();
        let cuts_clear = (start == run.range.start || clear.first() == Some(&start))
            && (end == run.range.end || clear.get(soon(clear, |&at| at < end)) == Some(&end));
        cuts_clear.then(|| glyphs_in(&run.glyphs, run.level, range.clone()))
    }
}

/// The script of `part` of a run of `script` on a line of its own, which starts
/// with a character without one. `None` if it has more than one.
fn script_alone(part: &str, script_of_run: Tag) -> Option<Tag> {
    if part.chars().any(|c| !is_neutral_script(script(c))) {
        return Some(script_of_run);
    }
    let first = part.chars().next().map(script)?;
    (part.chars().all(|c| script(c) == first)).then(|| script_tag(first))
}

/// Short pieces of text that [`ShapedParagraph::piece`] shaped again, so that
/// each is shaped once: a paragraph has the same letters many times. Use one
/// with many paragraphs and segments, as long as the segments' stacks and
/// options are borrowed.
#[derive(Default)]
pub struct ShapedPieces<'a> {
    /// With clusters from the start of the piece. The fonts and the options in
    /// keys are told apart by address, as they stay borrowed.
    known: HashMap<Vec<u8>, Vec<Glyph>>,
    /// The key and the glyphs of the last piece.
    key: Vec<u8>,
    glyphs: Vec<Glyph>,
    runs: Runs<'a>,
}

/// The longest piece that is kept, in bytes, and how many are. Longer ones and
/// those after that are unlikely to be there again.
const PIECE_LEN: usize = 32;
const PIECES: usize = 4096;

/// The longest run, in bytes, that is looked for among those shaped before: a
/// blank line, a bracket or a letter is there again more often than a word.
const SHORT_RUN: usize = 4;

/// Scripts whose text shapes the same whatever is around it. In others, such as
/// Arabic, letters join those around them.
const APART: [Tag; 4] = [
    Tag::new(b"Latn"),
    Tag::new(b"Grek"),
    Tag::new(b"Cyrl"),
    Tag::new(b"Zyyy"),
];

impl core::fmt::Debug for ShapedPieces<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut s = f.debug_struct("ShapedPieces");
        s.field("known", &self.known.len()).finish_non_exhaustive()
    }
}

impl<'a> ShapedPieces<'a> {
    /// None yet.
    pub fn new() -> Self {
        Self::default()
    }

    fn shape(
        &mut self,
        text: &str,
        item: &Item,
        shaper: &'a Shaper,
        options: &'a ShapeOptions,
    ) -> Result<&[Glyph], Error> {
        let Range { start, end } = item.range;
        if item.range.len() > PIECE_LEN {
            self.glyphs = shape_item(text, item, shaper, options, &mut self.runs)?;
            return Ok(&self.glyphs);
        }
        let (before, after) = match APART.contains(&item.script) {
            true => ("", ""),
            false => context(text, &item.range),
        };
        self.key.clear();
        let addresses = [
            core::ptr::from_ref(shaper).addr(),
            core::ptr::from_ref(options).addr(),
        ];
        for address in addresses {
            self.key.extend(address.to_ne_bytes());
        }
        self.key.extend(item.script.0);
        // Two lengths, each of a few characters, tell the three parts apart.
        self.key.extend([
            u8::from(is_rtl(item.level)),
            before.len() as u8,
            after.len() as u8,
        ]);
        for part in [before, text.get(start..end).unwrap_or_default(), after] {
            self.key.extend(part.as_bytes());
        }
        self.glyphs.clear();
        let offset = start as u32;
        if let Some(known) = self.known.get(&self.key) {
            self.glyphs.extend(known.iter().map(|g| Glyph {
                cluster: g.cluster + offset,
                ..*g
            }));
            return Ok(&self.glyphs);
        }
        self.glyphs = shape_item(text, item, shaper, options, &mut self.runs)?;
        if self.known.len() < PIECES {
            let glyphs = self.glyphs.iter().map(|g| Glyph {
                cluster: g.cluster - offset,
                ..*g
            });
            self.known.insert(self.key.clone(), glyphs.collect());
        }
        Ok(&self.glyphs)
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
    let at = |g: &Glyph| g.cluster as usize;
    let (from, to) = (range.start, range.end);
    let rtl = is_rtl(level);
    let first = match rtl {
        true => glyphs.partition_point(|g| at(g) >= to),
        false => glyphs.partition_point(|g| at(g) < from),
    };
    let rest = glyphs.get(first..).unwrap_or_default();
    let count = match rtl {
        true => soon(rest, |g| at(g) >= from),
        false => soon(rest, |g| at(g) < to),
    };
    rest.get(..count).unwrap_or_default()
}

/// [`partition_point`](slice::partition_point), faster where that is near the
/// start: a line is much shorter than its paragraph.
fn soon<T>(of: &[T], before: impl Fn(&T) -> bool) -> usize {
    let mut end = 1;
    while of.get(end - 1).is_some_and(&before) {
        end *= 2;
    }
    let near = of.get(..end).unwrap_or(of);
    near.partition_point(before)
}

fn is_rtl(level: u8) -> bool {
    Direction::from_level(level) == Direction::RightToLeft
}

/// Shapes `item`, with the text around it as context.
pub(crate) fn shape_item<'a>(
    text: &str,
    item: &Item,
    shaper: &'a Shaper,
    options: &'a ShapeOptions,
    shared: &mut Runs<'a>,
) -> Result<Vec<Glyph>, Error> {
    shared.shape(
        shaper,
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
    fn the_near_search_finds_what_the_full_one_does() {
        for len in 0..40 {
            let of: Vec<usize> = (0..len).collect();
            for at in 0..=len {
                assert_eq!(soon(&of, |&i| i < at), at);
            }
        }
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
