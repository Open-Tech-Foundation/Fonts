//! Splitting text into runs of one bidi level, one script and one font.

use core::ops::Range;

use icu_properties::props::Script;
use icu_segmenter::GraphemeClusterSegmenter;
use otf_fonts_core::Tag;

use crate::Shaper;
use crate::unicode::{is_ignorable_for_coverage, is_neutral_script, script, script_tag};

/// A maximal stretch of text with one bidi level, script, font and segment.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Item {
    pub range: Range<usize>,
    pub level: u8,
    pub script: Tag,
    /// Index into the segment's font stack.
    pub font: usize,
    /// Index of the segment the item belongs to.
    pub segment: usize,
}

/// The result of itemizing a text.
pub(crate) struct Itemized {
    pub items: Vec<Item>,
    /// Grapheme clusters no font in the stack covers.
    pub missing: Vec<Range<usize>>,
    /// The characters that start inside a grapheme cluster, in order.
    pub inside: Vec<usize>,
}

/// The first script in `text` that is not Common or Inherited.
pub(crate) fn first_script(text: &str) -> Option<Tag> {
    text.chars()
        .map(script)
        .find(|s| !is_neutral_script(*s))
        .map(script_tag)
}

/// Resolved script for every character (by byte offset). Common and
/// Inherited characters take the script before them when it is at the same
/// bidi level, and otherwise the first real script after them, so a space
/// between an embedded phrase and the text around it joins the text around
/// it. With no real script on either side they keep `Common`.
fn resolved_scripts(text: &str, levels: &[u8]) -> Vec<(usize, Script)> {
    let mut out: Vec<(usize, Script)> = Vec::with_capacity(text.len());
    out.extend(text.char_indices().map(|(i, c)| (i, script(c))));
    let level = |byte: usize| levels.get(byte).copied().unwrap_or(0);
    let mut prev: Option<(Script, u8)> = None;
    // The next real script at or after `i`, found as far as `searched`.
    let (mut next, mut searched) = (None, 0);
    for i in 0..out.len() {
        let Some(&(byte, s)) = out.get(i) else { break };
        let level = level(byte);
        let resolved = match prev {
            _ if !is_neutral_script(s) => s,
            Some((p, l)) if l == level => p,
            _ => {
                if searched <= i {
                    let rest = out.get(i..).unwrap_or_default();
                    let found = rest.iter().position(|e| !is_neutral_script(e.1));
                    next = found.and_then(|n| rest.get(n)).map(|e| e.1);
                    searched = found.map_or(usize::MAX, |n| i + n);
                }
                next.or(prev.map(|p| p.0)).unwrap_or(s)
            }
        };
        if !is_neutral_script(resolved) {
            prev = Some((resolved, level));
        }
        if let Some(slot) = out.get_mut(i) {
            slot.1 = resolved;
        }
    }
    out
}

/// Splits the `segments` of `line` (byte ranges of `text`, in order, inside
/// the line, each with its own font stack) into items, choosing for each
/// grapheme cluster the first font in its segment's stack that covers all of
/// it. Scripts are resolved over the whole line, so neutral characters at a
/// segment's edge see the text beyond it. `line_levels` has one bidi level
/// per byte of the line. Text outside every segment yields no items. Item
/// ranges are byte ranges of the whole `text`.
pub(crate) fn itemize(
    text: &str,
    line: Range<usize>,
    line_levels: &[u8],
    segments: &[(Range<usize>, &[Shaper])],
) -> Itemized {
    let offset = line.start;
    let text = text.get(line).unwrap_or_default();
    let levels = line_levels;
    let scripts = resolved_scripts(text, levels);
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
    let mut inside: Vec<usize> = Vec::new();
    let segmenter = GraphemeClusterSegmenter::new();
    // The tag of the last script, which is looked up by name.
    let mut tag: Option<(Script, Tag)> = None;
    for (segment, (range, stack)) in segments.iter().enumerate() {
        let base = range.start.saturating_sub(offset);
        let Some(segment_text) = text.get(base..range.end.saturating_sub(offset)) else {
            continue;
        };
        // Font preference does not cross segments: their stacks differ.
        let mut prev_font: Option<usize> = None;
        let mut prev_level: Option<u8> = None;
        let boundaries: Vec<usize> = segmenter.segment_str(segment_text).collect();
        for pair in boundaries.windows(2) {
            let (Some(&start), Some(&end)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            let Some(cluster) = segment_text.get(start..end) else {
                continue;
            };
            let (start, end) = (base + start, base + end);
            if cluster.len() > 1 {
                let later = cluster.char_indices().skip(1);
                inside.extend(later.map(|(i, _)| offset + start + i));
            }
            let cluster_script = script_at(start);
            let cluster_tag = match tag {
                Some((s, tag)) if s == cluster_script => tag,
                _ => script_tag(cluster_script),
            };
            tag = Some((cluster_script, cluster_tag));
            let level_here = levels.get(start).copied().unwrap_or(0);
            // Spaces and punctuation stay in the font of the run before
            // them, so they do not split it, but only within the same bidi
            // level: a space between an embedded English phrase and the
            // Hebrew around it belongs to the Hebrew.
            let raw_neutral = cluster.chars().all(|c| is_neutral_script(script(c)));
            let prefer = if raw_neutral && prev_level == Some(level_here) {
                prev_font
            } else {
                None
            };
            let font = match choose_font(cluster, stack, prefer) {
                Some(f) => f,
                None => {
                    if !cluster.chars().all(is_ignorable_for_coverage) {
                        match missing.last_mut() {
                            Some(last) if last.end == offset + start => last.end = offset + end,
                            _ => missing.push(offset + start..offset + end),
                        }
                    }
                    prev_font.unwrap_or(0)
                }
            };
            prev_font = Some(font);
            prev_level = Some(level_here);

            // A cluster can span bytes of different levels only in
            // degenerate input; split it at level changes so every item has
            // one level.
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
                        range: offset + piece_start..offset + piece_end,
                        level,
                        script: cluster_tag,
                        font,
                        segment,
                    },
                );
                piece_start = piece_end;
            }
        }
    }
    Itemized {
        items,
        missing,
        inside,
    }
}

fn push_item(items: &mut Vec<Item>, item: Item) {
    if let Some(last) = items.last_mut()
        && last.range.end == item.range.start
        && last.level == item.level
        && last.script == item.script
        && last.font == item.font
        && last.segment == item.segment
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
        let s = resolved_scripts(text, &vec![0; text.len()]);
        let tags: Vec<String> = s.iter().map(|e| script_tag(e.1).to_string()).collect();
        // Leading '(' takes Tamil from what follows; ") " stay Tamil; "!" is Latin.
        assert_eq!(tags.first().map(String::as_str), Some("Taml"));
        assert_eq!(tags.last().map(String::as_str), Some("Latn"));
        assert!(tags.iter().all(|t| t == "Taml" || t == "Latn"));
        assert_eq!(first_script("123 ש"), Some(Tag::new(b"Hebr")));
        assert_eq!(first_script("123"), None);
    }
}
