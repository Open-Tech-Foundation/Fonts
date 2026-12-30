//! Bidirectional text (UAX #9) for whole paragraphs and single lines.

use core::ops::Range;

use icu_properties::{CodePointMapData, props::BidiClass};
use unicode_bidi::{BidiInfo, Level};

use crate::Direction;

/// The bidi analysis of a text: its paragraphs and every character's
/// embedding level before line breaking.
///
/// Levels depend on the whole paragraph (embeddings, isolates and bracket
/// pairs can span lines), so they are resolved once here. Rule L1, which
/// resets trailing whitespace and separators to the paragraph level, depends
/// on where lines end, so it is applied per line by
/// [`line_levels`](Self::line_levels). Uses ICU's Unicode data.
#[derive(Clone, Debug)]
pub struct BidiParagraphs {
    /// Per byte, before L1.
    levels: Vec<u8>,
    /// Per byte.
    classes: Vec<unicode_bidi::BidiClass>,
    paragraphs: Vec<(Range<usize>, u8)>,
}

impl BidiParagraphs {
    /// Analyses `text`. `base` forces every paragraph's direction; `None`
    /// takes each paragraph's from its first strong character (rules P2–P3),
    /// left to right if it has none.
    pub fn new(text: &str, base: Option<Direction>) -> Self {
        let data = CodePointMapData::<BidiClass>::new();
        let base = base.map(|d| match d {
            Direction::LeftToRight => Level::ltr(),
            Direction::RightToLeft => Level::rtl(),
        });
        let info = BidiInfo::new_with_data_source(&data, text, base);
        // UAX #9 ends a paragraph at every paragraph separator, so CR LF
        // would make an empty paragraph of its LF. One line break is one
        // paragraph end: fold the LF into the paragraph its CR ends.
        let mut paragraphs: Vec<(Range<usize>, u8)> = Vec::with_capacity(info.paragraphs.len());
        for p in &info.paragraphs {
            let mut range = p.range.clone();
            if let Some(prev) = paragraphs.last_mut()
                && prev.0.end == range.start
                && text.get(prev.0.clone()).is_some_and(|t| t.ends_with('\r'))
                && text.get(range.clone()).is_some_and(|t| t.starts_with('\n'))
            {
                prev.0.end += 1;
                range.start += 1;
            }
            if !range.is_empty() {
                paragraphs.push((range, p.level.number()));
            }
        }
        Self {
            levels: info.levels.iter().map(|l| l.number()).collect(),
            paragraphs,
            classes: info.original_classes,
        }
    }

    /// The paragraphs, as byte ranges with their direction. Each includes
    /// its terminating separator (`\n`, `\r\n`, U+2029), if any.
    pub fn paragraphs(&self) -> impl Iterator<Item = (Range<usize>, Direction)> + '_ {
        self.paragraphs
            .iter()
            .map(|(range, level)| (range.clone(), Direction::from_level(*level)))
    }

    /// The paragraph level (0 or 1) of the paragraph containing `byte`.
    pub fn paragraph_level(&self, byte: usize) -> u8 {
        // Paragraphs are sorted and contiguous: the last one starting at or
        // before `byte`.
        let i = self
            .paragraphs
            .partition_point(|(range, _)| range.start <= byte);
        self.paragraphs.get(i.saturating_sub(1)).map_or(0, |p| p.1)
    }

    /// Whether [`line_levels`](Self::line_levels) gives every byte of `line`
    /// the level `level`, which they all have in the paragraph as one line.
    pub(crate) fn keeps_level(&self, line: &Range<usize>, level: u8) -> bool {
        use unicode_bidi::BidiClass::{BN, FSI, LRE, LRI, LRO, PDF, PDI, RLE, RLI, RLO, WS};
        // Rule L1 only ever gives the paragraph's level. Where the line has
        // another, it starts with characters that take the level before them,
        // or ends with those that L1 resets.
        let class = |at: usize| self.classes.get(at);
        level == self.paragraph_level(line.start)
            || !(matches!(
                class(line.start),
                None | Some(BN | LRE | LRO | PDF | RLE | RLO)
            ) || matches!(
                class(line.end.saturating_sub(1)),
                None | Some(WS | FSI | LRI | RLI | PDI | BN | LRE | LRO | PDF | RLE | RLO)
            ))
    }

    /// The levels of the bytes of `line`, a range of `text` within one
    /// paragraph, with rule L1 applied for a line ending there. The result
    /// has one entry per byte of the line.
    pub fn line_levels(&self, text: &str, line: Range<usize>) -> Vec<u8> {
        let para_level = self.paragraph_level(line.start);
        let mut levels = self.levels.get(line.clone()).unwrap_or_default().to_vec();
        apply_l1(
            text.get(line.clone()).unwrap_or_default(),
            self.classes.get(line).unwrap_or_default(),
            &mut levels,
            para_level,
        );
        levels
    }
}

/// UAX #9 rule L1 on one line: segment and paragraph separators, and any
/// whitespace or isolate controls before them or at the end of the line, go
/// back to the paragraph level. Explicit formatting characters (removed by
/// X9) take the level before them, as unicode-bidi's own line reordering
/// does. `classes` and `levels` are per byte of `line_text`. Linear.
fn apply_l1(
    line_text: &str,
    classes: &[unicode_bidi::BidiClass],
    levels: &mut [u8],
    para_level: u8,
) {
    use unicode_bidi::BidiClass::{B, BN, FSI, LRE, LRI, LRO, PDF, PDI, RLE, RLI, RLO, S, WS};
    let reset = |levels: &mut [u8], range: Range<usize>| {
        if let Some(slice) = levels.get_mut(range) {
            slice.fill(para_level);
        }
    };
    let mut reset_from: Option<usize> = None;
    let mut prev_level = para_level;
    for (i, ch) in line_text.char_indices() {
        let end = i + ch.len_utf8();
        match classes.get(i) {
            Some(B | S) => {
                reset(levels, reset_from.unwrap_or(i)..end);
                reset_from = None;
            }
            Some(WS | FSI | LRI | RLI | PDI) => {
                reset_from.get_or_insert(i);
            }
            Some(RLE | LRE | RLO | LRO | PDF | BN) => {
                reset_from.get_or_insert(i);
                if let Some(slice) = levels.get_mut(i..end) {
                    slice.fill(prev_level);
                }
            }
            _ => reset_from = None,
        }
        prev_level = levels.get(i).copied().unwrap_or(para_level);
    }
    if let Some(from) = reset_from {
        reset(levels, from..line_text.len());
    }
}

/// Visual order for items with the given levels (UAX #9 rule L2): from the
/// highest level down to the lowest odd one, reverse every maximal sequence
/// at or above that level. Returns indices into `levels`.
pub fn visual_order(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let level_of = |i: &usize| levels.get(*i).copied().unwrap_or(0);
    let max = levels.iter().copied().max().unwrap_or(0);
    let min_odd = levels
        .iter()
        .copied()
        .filter(|l| l % 2 == 1)
        .min()
        .unwrap_or(u8::MAX);
    let mut level = max;
    while level >= min_odd && level > 0 {
        let mut i = 0;
        while i < order.len() {
            if order.get(i).is_some_and(|x| level_of(x) >= level) {
                let start = i;
                while order.get(i).is_some_and(|x| level_of(x) >= level) {
                    i += 1;
                }
                if let Some(slice) = order.get_mut(start..i) {
                    slice.reverse();
                }
            } else {
                i += 1;
            }
        }
        level -= 1;
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Levels for every byte, each paragraph treated as one line.
    fn levels(text: &str, base: Option<Direction>) -> Vec<u8> {
        let bidi = BidiParagraphs::new(text, base);
        let mut out = Vec::new();
        for (range, _) in bidi.paragraphs() {
            out.extend(bidi.line_levels(text, range));
        }
        out
    }

    /// Every line of Unicode's BidiCharacterTest.txt, at the Unicode version
    /// of the ICU data. Skipped when the file is not fetched
    /// (`tsr corpus:fetch`).
    #[test]
    fn bidi_character_test_conformance() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../corpus/external/unicode/BidiCharacterTest.txt"
        );
        let Ok(data) = std::fs::read_to_string(path) else {
            eprintln!("skipped: {path} not fetched");
            return;
        };
        let (mut checked, mut failed) = (0, Vec::new());
        for (n, line) in data.lines().enumerate() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let fields: Vec<&str> = line.split(';').collect();
            let text: String = fields[0]
                .split_whitespace()
                .map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap())
                .collect();
            let base = match fields[1] {
                "0" => Some(Direction::LeftToRight),
                "1" => Some(Direction::RightToLeft),
                _ => None,
            };
            let by_byte = levels(&text, base);
            let ours: Vec<u8> = text.char_indices().map(|(i, _)| by_byte[i]).collect();
            let ok = fields[3]
                .split_whitespace()
                .zip(&ours)
                .all(|(want, got)| want == "x" || want.parse::<u8>() == Ok(*got));
            // The visual order (field 4) lists the characters that are not
            // removed by X9, left to right.
            let kept: Vec<usize> = fields[3]
                .split_whitespace()
                .enumerate()
                .filter(|(_, l)| *l != "x")
                .map(|(i, _)| i)
                .collect();
            let kept_levels: Vec<u8> = kept.iter().map(|&i| ours[i]).collect();
            let visual: Vec<String> = visual_order(&kept_levels)
                .iter()
                .map(|&k| kept[k].to_string())
                .collect();
            let order_ok = visual.join(" ") == fields[4].trim();
            checked += 1;
            if !(ok && order_ok) {
                if failed.is_empty() {
                    eprintln!(
                        "line {}: want {:?} / {:?}, got {ours:?} / {visual:?}",
                        n + 1,
                        fields[3],
                        fields[4]
                    );
                }
                failed.push(n + 1);
            }
        }
        assert!(checked > 90_000, "{checked} lines");
        assert!(
            failed.is_empty(),
            "{} of {checked} lines differ, first at lines {:?}",
            failed.len(),
            &failed[..failed.len().min(10)]
        );
    }

    #[test]
    fn levels_for_mixed_text() {
        let text = "abc שלום def";
        let l = levels(text, None);
        assert_eq!(l.len(), text.len());
        assert_eq!(l.first(), Some(&0));
        assert_eq!(l.get(text.find('ש').unwrap()), Some(&1));
        assert_eq!(levels("abc", Some(Direction::RightToLeft)), vec![2, 2, 2]);
    }

    #[test]
    fn l1_is_per_line() {
        // In an RTL paragraph, "abc " has the space at level 2 mid-paragraph
        // but at the paragraph level when the line ends after it.
        let text = "שלום abc def";
        let bidi = BidiParagraphs::new(text, None);
        let space = text.find(" def").unwrap();
        let whole = bidi.line_levels(text, 0..text.len());
        assert_eq!(whole[space], 2);
        let first_line = bidi.line_levels(text, 0..space + 1);
        assert_eq!(first_line[space], 1);
    }

    #[test]
    fn paragraphs_split_at_separators() {
        let text = "abc\nשלום\u{2029}x";
        let bidi = BidiParagraphs::new(text, None);
        let paras: Vec<_> = bidi.paragraphs().collect();
        assert_eq!(paras.len(), 3);
        assert_eq!(paras[0], (0..4, Direction::LeftToRight));
        assert_eq!(paras[1].1, Direction::RightToLeft);
    }

    #[test]
    fn crlf_is_one_paragraph_break() {
        let text = "ab\r\ncd\re\nf";
        let paras: Vec<_> = BidiParagraphs::new(text, None)
            .paragraphs()
            .map(|(r, _)| &text[r])
            .collect();
        assert_eq!(paras, ["ab\r\n", "cd\r", "e\n", "f"]);
    }

    #[test]
    fn visual_order_reverses_rtl_sequences() {
        assert_eq!(visual_order(&[0, 1, 1, 0]), vec![0, 2, 1, 3]);
        assert_eq!(visual_order(&[1, 2, 2, 1]), vec![3, 1, 2, 0]);
        assert_eq!(visual_order(&[]), Vec::<usize>::new());
    }
}
