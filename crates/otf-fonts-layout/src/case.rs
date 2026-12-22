//! Case mapping by language (D39), and reading language tags.

use core::ops::Range;

use icu_casemap::options::{TitlecaseOptions, TrailingCase};
use icu_casemap::{CaseMapper, TitlecaseMapper};
use icu_locale_core::LanguageIdentifier;
use icu_properties::CodePointMapData;
use icu_properties::props::{LineBreak, Script, WordBreak};
use icu_segmenter::WordSegmenter;

use crate::Error;

/// Characters of the word around the mapped range that are looked at, on
/// each side: enough for any real word, and a bound for hostile text.
const CONTEXT_CHARS: usize = 32;

/// A change of case (CSS `text-transform`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Case {
    /// Upper case (CSS `uppercase`): `ß` becomes `SS`.
    Upper,
    /// Lower case (CSS `lowercase`): a final `Σ` becomes `ς`.
    Lower,
    /// The first letter of each word in title case, the others as they are
    /// (CSS `capitalize`). Words are UAX #29's.
    Title,
}

/// `text[range]` in another case, by the rules of `language` (a BCP 47 tag;
/// `None` or an unknown tag uses the rules common to all languages).
///
/// Turkish and Azerbaijani pair `i` with `İ` and `ı` with `I`; Lithuanian
/// keeps the dot of an accented `i`; Greek capitals lose their accents;
/// Dutch title case takes `ij` whole.
///
/// Case mapping can change the length of text, so do it before laying the
/// text out: map each span's range with that span's language, join the
/// results, and give [`layout_spans`](crate::layout_spans) spans over the
/// joined text. The text around `range` is context only, so a word cut into
/// spans maps as one word: with `Title`, the `ello` of `h|ello` stays as it
/// is.
///
/// A range outside the text or splitting a character is
/// [`InvalidRange`](otf_fonts_shape::Error::InvalidRange).
///
/// ```
/// use otf_fonts_layout::{Case, change_case};
///
/// let text = "istanbul";
/// assert_eq!(change_case(text, 0..8, Case::Upper, Some("tr"))?, "İSTANBUL");
/// assert_eq!(change_case(text, 0..8, Case::Upper, None)?, "ISTANBUL");
/// # Ok::<(), otf_fonts_layout::Error>(())
/// ```
pub fn change_case(
    text: &str,
    range: Range<usize>,
    case: Case,
    language: Option<&str>,
) -> Result<String, Error> {
    let own = text
        .get(range.clone())
        .ok_or(otf_fonts_shape::Error::InvalidRange)?;
    let language = language_id(language);
    let mapper = CaseMapper::new();
    // The rest of the word on each side.
    let before = text.get(..range.start).unwrap_or_default();
    let start = before
        .char_indices()
        .rev()
        .take(CONTEXT_CHARS)
        .take_while(|(_, c)| !c.is_whitespace())
        .last()
        .map_or(range.start, |(i, _)| i);
    let before = text.get(start..range.start).unwrap_or_default();
    let after = text.get(range.end..).unwrap_or_default();
    let end = after
        .char_indices()
        .take(CONTEXT_CHARS)
        .take_while(|(_, c)| !c.is_whitespace())
        .last()
        .map_or(0, |(i, c)| i + c.len_utf8());
    let after = after.get(..end).unwrap_or_default();
    let word = text.get(start..range.end + end).unwrap_or(own);

    let in_context = |map: &dyn Fn(&str) -> String| {
        let alone = map(own);
        if before.is_empty() && after.is_empty() {
            return alone;
        }
        // Context picks between forms (`σ` or `ς`), so the range is cut out
        // of the mapped word. If the parts do not add up to the whole, a
        // mapping crossed the cut, and the range is mapped alone.
        let whole = map(word);
        let (from, tail) = (map(before).len(), map(after).len());
        let to = from + alone.len();
        if to + tail != whole.len() {
            return alone;
        }
        whole.get(from..to).map_or(alone, str::to_owned)
    };
    Ok(match case {
        Case::Upper => in_context(&|s| mapper.uppercase_to_string(s, &language).into_owned()),
        Case::Lower => in_context(&|s| mapper.lowercase_to_string(s, &language).into_owned()),
        Case::Title => {
            let mut options = TitlecaseOptions::default();
            options.trailing_case = Some(TrailingCase::Unchanged);
            let title = TitlecaseMapper::new();
            let mut out = String::with_capacity(own.len());
            let mut from = start;
            for to in word_ends(word).into_iter().map(|p| start + p) {
                let part = text
                    .get(from.max(range.start)..to.min(range.end))
                    .unwrap_or_default();
                if from >= range.start && !part.is_empty() {
                    out.push_str(&title.titlecase_segment_to_string(part, &language, options));
                } else {
                    out.push_str(part);
                }
                from = to;
            }
            out
        }
    })
}

/// Where each word of `text` ends, by UAX #29. Characters of scripts that
/// need a dictionary to find words (Chinese, Japanese, Thai, Lao, Khmer,
/// Burmese) have no case, so each counts as a word and no dictionary is
/// built in.
///
/// ICU also asks for a dictionary at Hangul syllables, which UAX #29 joins
/// to letters like any other. A Hangul jamo, a letter of the same length in
/// UTF-8, stands in for them.
fn word_ends(text: &str) -> Vec<usize> {
    let scripts = CodePointMapData::<Script>::new();
    let classes = CodePointMapData::<LineBreak>::new();
    let words = CodePointMapData::<WordBreak>::new();
    let text: String = text
        .chars()
        .map(|c| match c {
            '\u{AC00}'..='\u{D7A3}' => '\u{1100}',
            _ => c,
        })
        .collect();
    let needs_dictionary = |c: char| {
        classes.get(c) == LineBreak::ComplexContext
            || words.get(c) == WordBreak::Katakana
            || matches!(scripts.get(c), Script::Han | Script::Hiragana)
    };
    let segmenter = WordSegmenter::new_neo_for_non_complex_scripts(Default::default());
    let mut out = Vec::new();
    let mut at = 0;
    for piece in text.split_inclusive(needs_dictionary) {
        let body = piece.trim_end_matches(needs_dictionary);
        out.extend(segmenter.segment_str(body).skip(1).map(|p| at + p));
        at += piece.len();
        if body.len() < piece.len() {
            out.push(at);
        }
    }
    out
}

/// A BCP 47 tag's language, script and region; an unknown language if it
/// does not parse.
fn language_id(language: Option<&str>) -> LanguageIdentifier {
    language
        .and_then(|l| LanguageIdentifier::try_from_locale_bytes(l.as_bytes()).ok())
        .unwrap_or(LanguageIdentifier::UNKNOWN)
}

/// The language is Chinese or Japanese, whose line breaking is less strict.
pub(crate) fn is_chinese_or_japanese(language: Option<&str>) -> bool {
    matches!(language_id(language).language.as_str(), "zh" | "ja")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str, case: Case, language: &str) -> String {
        change_case(text, 0..text.len(), case, Some(language)).unwrap()
    }

    #[test]
    fn languages_have_their_own_rules() {
        for turkic in ["tr", "az", "TR", "tr-TR", "az-Latn", "tr-u-nu-latn"] {
            assert_eq!(all("diı", Case::Upper, turkic), "DİI", "{turkic}");
            assert_eq!(all("Iİ", Case::Lower, turkic), "ıi", "{turkic}");
            assert_eq!(all("izmir ili", Case::Title, turkic), "İzmir İli");
        }
        assert_eq!(all("diı", Case::Upper, "en"), "DII");
        assert_eq!(all("ijsland", Case::Title, "nl"), "IJsland");
        assert_eq!(all("ijsland", Case::Title, "en"), "Ijsland");
        assert_eq!(all("άνθρωπος", Case::Upper, "el"), "ΑΝΘΡΩΠΟΣ");
        assert_eq!(all("άνθρωπος", Case::Upper, "en"), "ΆΝΘΡΩΠΟΣ");
    }

    #[test]
    fn unknown_languages_use_the_common_rules() {
        for language in [None, Some(""), Some("not a language!"), Some("und")] {
            assert_eq!(
                change_case("iß", 0..3, Case::Upper, language).unwrap(),
                "ISS"
            );
        }
    }

    #[test]
    fn title_case_leaves_the_rest_of_each_word() {
        assert_eq!(
            all("hello big-world «iOS» don't 3rd", Case::Title, "en"),
            "Hello Big-World «IOS» Don't 3rd"
        );
        assert_eq!(
            all("中hello你好world ไทยabc カタab", Case::Title, "en"),
            "中Hello你好World ไทยAbc カタAb"
        );
        // One word, whose first letter has no case.
        assert_eq!(all("한abc abc", Case::Title, "en"), "한abc Abc");
        assert_eq!(all("", Case::Title, "en"), "");
        assert_eq!(all(" \n", Case::Title, "en"), " \n");
    }

    #[test]
    fn words_end_where_uax_29_says() {
        assert_eq!(word_ends("ab c-d"), [2, 3, 4, 5, 6]);
        assert_eq!(word_ends("a中b"), [1, 4, 5]);
        assert_eq!(word_ends("中文"), [3, 6]);
        assert_eq!(word_ends("カーa゛"), [3, 6, 7, 10]);
        // Hangul is made of letters, so it joins them.
        assert_eq!(word_ends("한국a 어"), [7, 8, 11]);
        assert!(word_ends("").is_empty());
    }

    #[test]
    fn a_word_cut_into_ranges_maps_as_one_word() {
        let map = |text: &str, cut: usize, case| {
            let part = |r| change_case(text, r, case, None).unwrap();
            format!("{}|{}", part(0..cut), part(cut..text.len()))
        };
        assert_eq!(map("hello you", 1, Case::Title), "H|ello You");
        assert_eq!(map("say hello", 4, Case::Title), "Say |Hello");
        // Final sigma: only at the end of the word, not of the range.
        assert_eq!(map("ΣΑΣΑΣ", 6, Case::Lower), "σασ|ας");
        assert_eq!(map("ΣΑΣ", 4, Case::Lower), "σα|ς");
        assert_eq!(map("ΣΑΣ ΣΑ", 6, Case::Lower), "σας| σα");
    }

    #[test]
    fn a_mapping_across_the_cut_falls_back_to_the_range() {
        // Turkish `I` + combining dot is one `i`; cut apart, each part maps
        // alone and nothing is lost or panics.
        let text = "I\u{307}";
        let part = |r| change_case(text, r, Case::Lower, Some("tr")).unwrap();
        assert_eq!(part(0..3), "i");
        assert_eq!(part(0..1), "ı");
        assert_eq!(part(1..3), "\u{307}");
    }

    #[test]
    #[allow(clippy::reversed_empty_ranges)]
    fn bad_ranges_are_errors() {
        for range in [0..9, 1..2, 3..1] {
            for case in [Case::Upper, Case::Lower, Case::Title] {
                assert_eq!(
                    change_case("éa", range.clone(), case, None),
                    Err(Error::Shape(otf_fonts_shape::Error::InvalidRange))
                );
            }
        }
        assert_eq!(change_case("éa", 2..2, Case::Upper, None).unwrap(), "");
    }

    #[test]
    fn chinese_and_japanese_tags() {
        for yes in ["ja", "JA-JP", "zh", "zh-Hant-TW", "ja-u-ca-japanese"] {
            assert!(is_chinese_or_japanese(Some(yes)), "{yes}");
        }
        for no in ["ko", "en", "", "zhx", "not a language!"] {
            assert!(!is_chinese_or_japanese(Some(no)), "{no}");
        }
        assert!(!is_chinese_or_japanese(None));
    }
}
