//! Splitting text into runs of one bidi level, one script and one font.

use core::ops::Range;

use icu_properties::{CodePointMapData, props::BidiClass, props::Script};
use icu_segmenter::GraphemeClusterSegmenter;
use otf_fonts_core::Tag;
use unicode_bidi::{BidiInfo, Level};

use crate::unicode::{is_ignorable_for_coverage, is_neutral_script, script, script_tag};
use crate::{Direction, Shaper};

/// A maximal stretch of text with one bidi level, script and font.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Item {
    pub range: Range<usize>,
    pub level: u8,
    pub script: Tag,
    /// Index into the font stack.
    pub font: usize,
}

/// The result of itemizing a text.
pub(crate) struct Itemized {
    pub items: Vec<Item>,
    /// Grapheme clusters no font in the stack covers.
    pub missing: Vec<Range<usize>>,
}

/// The first script in `text` that is not Common or Inherited.
pub(crate) fn first_script(text: &str) -> Option<Tag> {
    text.chars()
        .map(script)
        .find(|s| !is_neutral_script(*s))
        .map(script_tag)
}

/// Bidi levels for every byte of `text`, with each paragraph treated as one
/// line: rule L1 resets segment separators (tab), paragraph separators and
/// the whitespace before them or at the paragraph's end to the paragraph
/// level. Line layout re-runs L1 per line.
pub(crate) fn bidi_levels(text: &str, base: Option<Direction>) -> Vec<u8> {
    let data = CodePointMapData::<BidiClass>::new();
    let base = base.map(|d| match d {
        Direction::LeftToRight => Level::ltr(),
        Direction::RightToLeft => Level::rtl(),
    });
    let info = BidiInfo::new_with_data_source(&data, text, base);
    let mut levels: Vec<u8> = info.levels.iter().map(|l| l.number()).collect();
    for para in &info.paragraphs {
        apply_l1(
            text,
            &info.original_classes,
            &mut levels,
            para.range.clone(),
            para.level.number(),
        );
    }
    levels
}

/// UAX #9 rule L1 on one line (`line`, a byte range of `text`): segment and
/// paragraph separators, and any whitespace or isolate controls before them
/// or at the end of the line, go back to the paragraph level. Explicit
/// formatting characters (removed by X9) take the level before them, as
/// unicode-bidi's own line reordering does. Linear in the line's length.
pub(crate) fn apply_l1(
    text: &str,
    classes: &[unicode_bidi::BidiClass],
    levels: &mut [u8],
    line: Range<usize>,
    para_level: u8,
) {
    use unicode_bidi::BidiClass::{B, BN, FSI, LRE, LRI, LRO, PDF, PDI, RLE, RLI, RLO, S, WS};
    let Some(line_text) = text.get(line.clone()) else {
        return;
    };
    let reset = |levels: &mut [u8], range: Range<usize>| {
        if let Some(slice) = levels.get_mut(range) {
            slice.fill(para_level);
        }
    };
    let mut reset_from: Option<usize> = None;
    let mut prev_level = para_level;
    for (offset, ch) in line_text.char_indices() {
        let i = line.start + offset;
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
        reset(levels, from..line.end);
    }
}

/// Resolved script for every character (by byte offset). Common and
/// Inherited characters take the script before them when it is at the same
/// bidi level, and otherwise the first real script after them, so a space
/// between an embedded phrase and the text around it joins the text around
/// it. With no real script on either side they keep `Common`.
fn resolved_scripts(text: &str, levels: &[u8]) -> Vec<(usize, Script)> {
    let raw: Vec<(usize, Script)> = text.char_indices().map(|(i, c)| (i, script(c))).collect();
    let level = |byte: usize| levels.get(byte).copied().unwrap_or(0);
    // The next real script at or after each position, scanning backwards.
    let mut next: Vec<Option<Script>> = vec![None; raw.len()];
    let mut ahead = None;
    for (i, entry) in raw.iter().enumerate().rev() {
        if !is_neutral_script(entry.1) {
            ahead = Some(entry.1);
        }
        if let Some(slot) = next.get_mut(i) {
            *slot = ahead;
        }
    }
    let mut out = Vec::with_capacity(raw.len());
    let mut prev: Option<(Script, u8)> = None;
    for (i, &(byte, s)) in raw.iter().enumerate() {
        let resolved = if is_neutral_script(s) {
            match prev {
                Some((p, l)) if l == level(byte) => p,
                _ => next
                    .get(i)
                    .copied()
                    .flatten()
                    .or(prev.map(|p| p.0))
                    .unwrap_or(s),
            }
        } else {
            s
        };
        if !is_neutral_script(resolved) {
            prev = Some((resolved, level(byte)));
        }
        out.push((byte, resolved));
    }
    out
}

/// Splits `text` into items, choosing for each grapheme cluster the first
/// font in `stack` that covers all of it.
pub(crate) fn itemize(text: &str, stack: &[Shaper], base: Option<Direction>) -> Itemized {
    let levels = bidi_levels(text, base);
    let scripts = resolved_scripts(text, &levels);
    let script_at = |byte: usize| -> Script {
        match scripts.binary_search_by_key(&byte, |e| e.0) {
            Ok(i) => scripts.get(i).map_or(Script::Common, |e| e.1),
            Err(i) => scripts
                .get(i.saturating_sub(1))
                .map_or(Script::Common, |e| e.1),
        }
    };

    let mut items: Vec<Item> = Vec::new();
    let mut missing: Vec<Range<usize>> = Vec::new();
    let mut prev_font: Option<usize> = None;
    let mut prev_level: Option<u8> = None;

    let boundaries: Vec<usize> = GraphemeClusterSegmenter::new().segment_str(text).collect();
    for pair in boundaries.windows(2) {
        let (Some(&start), Some(&end)) = (pair.first(), pair.get(1)) else {
            continue;
        };
        let Some(cluster) = text.get(start..end) else {
            continue;
        };
        let cluster_script = script_at(start);
        let level_here = levels.get(start).copied().unwrap_or(0);
        // Spaces and punctuation stay in the font of the run before them, so
        // they do not split it, but only within the same bidi level: a space
        // between an embedded English phrase and the Hebrew around it belongs
        // to the Hebrew.
        let raw_neutral = cluster.chars().all(|c| is_neutral_script(script(c)));
        let prefer = if raw_neutral && prev_level == Some(level_here) {
            prev_font
        } else {
            None
        };
        let font = choose_font(cluster, stack, prefer);
        let font = match font {
            Some(f) => f,
            None => {
                if !cluster.chars().all(is_ignorable_for_coverage) {
                    match missing.last_mut() {
                        Some(last) if last.end == start => last.end = end,
                        _ => missing.push(start..end),
                    }
                }
                prev_font.unwrap_or(0)
            }
        };
        prev_font = Some(font);
        prev_level = Some(level_here);

        // A cluster can span bytes of different levels only in degenerate
        // input; split it at level changes so every item has one level.
        let mut piece_start = start;
        while piece_start < end {
            let level = levels.get(piece_start).copied().unwrap_or(0);
            let mut piece_end = piece_start;
            while piece_end < end && levels.get(piece_end).copied().unwrap_or(0) == level {
                piece_end += 1;
            }
            push_item(
                &mut items,
                Item {
                    range: piece_start..piece_end,
                    level,
                    script: script_tag(cluster_script),
                    font,
                },
            );
            piece_start = piece_end;
        }
    }
    Itemized { items, missing }
}

fn push_item(items: &mut Vec<Item>, item: Item) {
    if let Some(last) = items.last_mut()
        && last.range.end == item.range.start
        && last.level == item.level
        && last.script == item.script
        && last.font == item.font
    {
        last.range.end = item.range.end;
        return;
    }
    items.push(item);
}

/// The first font covering every visible character of `cluster`, trying
/// `prefer` first (used for punctuation and spaces, so they stay in the run
/// around them); failing that, the first font covering the cluster's first
/// character, so marks fall back with their base.
fn choose_font(cluster: &str, stack: &[Shaper], prefer: Option<usize>) -> Option<usize> {
    let covers_all = |shaper: &Shaper| {
        cluster
            .chars()
            .all(|c| is_ignorable_for_coverage(c) || shaper.covers(c))
    };
    if let Some(p) = prefer
        && stack.get(p).is_some_and(covers_all)
    {
        return Some(p);
    }
    if let Some(i) = stack.iter().position(covers_all) {
        return Some(i);
    }
    let first = cluster.chars().find(|c| !is_ignorable_for_coverage(*c))?;
    stack.iter().position(|s| s.covers(first))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_scripts_take_their_neighbours() {
        let text = "(வணக்கம்) abc!";
        let s = resolved_scripts(text, &bidi_levels(text, None));
        let tags: Vec<String> = s.iter().map(|e| script_tag(e.1).to_string()).collect();
        // Leading '(' takes Tamil from what follows; ") " stay Tamil; "!" is Latin.
        assert_eq!(tags.first().map(String::as_str), Some("Taml"));
        assert_eq!(tags.last().map(String::as_str), Some("Latn"));
        assert!(tags.iter().all(|t| t == "Taml" || t == "Latn"));
        assert_eq!(first_script("123 ש"), Some(Tag::new(b"Hebr")));
        assert_eq!(first_script("123"), None);
    }

    /// Every line of Unicode's BidiCharacterTest.txt, at the Unicode version
    /// of the ICU data, through the same path `shape_text` uses. Skipped
    /// when the file is not fetched (`tsr corpus:fetch`).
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
            let levels = bidi_levels(&text, base);
            let ours: Vec<u8> = text.char_indices().map(|(i, _)| levels[i]).collect();
            let ok = fields[3]
                .split_whitespace()
                .zip(&ours)
                .all(|(want, got)| want == "x" || want.parse::<u8>() == Ok(*got));
            checked += 1;
            if !ok {
                if failed.is_empty() {
                    eprintln!("line {}: want {:?}, got {ours:?}", n + 1, fields[3]);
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
    fn bidi_levels_for_mixed_text() {
        let text = "abc שלום def";
        let levels = bidi_levels(text, None);
        assert_eq!(levels.len(), text.len());
        assert_eq!(levels.first(), Some(&0));
        let hebrew = text.find('ש').unwrap();
        assert_eq!(levels.get(hebrew), Some(&1));
        let rtl = bidi_levels("abc", Some(Direction::RightToLeft));
        assert_eq!(rtl, vec![2, 2, 2]);
    }
}
