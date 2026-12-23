//! Line break opportunities (UAX #14), from ICU4X.

use icu_locale_core::{LanguageIdentifier, langid};
use icu_properties::{CodePointMapData, props::LineBreak};
use icu_segmenter::LineSegmenter;
use icu_segmenter::options::{LineBreakOptions, LineBreakStrictness, LineBreakWordOption};

use crate::WordBreak;

/// The locale for ICU's Chinese and Japanese rules, which are the same.
static JAPANESE: LanguageIdentifier = langid!("ja");

/// Which rules decide the breaks of a text, by its languages.
pub(crate) enum Rules<'f> {
    /// One set for the whole text: the Chinese and Japanese rules, or not.
    Uniform(bool),
    /// Both sets are in use: whether the Chinese and Japanese rules decide
    /// the break at a byte offset.
    Mixed(&'f dyn Fn(usize) -> bool),
}

/// A place a line may (or must) end: after byte `pos`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Break {
    /// Byte offset the next line would start at.
    pub pos: usize,
    /// A hard break (after a line feed, carriage return, next line, line
    /// or paragraph separator, or form feed).
    pub mandatory: bool,
}

/// Every break opportunity in `text`, in order, excluding the start and
/// including the end. Unicode 18 rules; Thai, Lao, Khmer and Myanmar by
/// dictionary with the `complex-scripts` feature; `word_break` tailors
/// breaks between letters as CSS `word-break` does, and `rules` says where
/// the Chinese and Japanese rules apply.
///
/// Those rules are CSS's `line-break: normal`: lines may also start with
/// small kana, `ー`, `〜` and `゠`. Everything else keeps UAX #14's default,
/// which is CSS's `strict` (D39).
pub(crate) fn break_opportunities(
    text: &str,
    word_break: WordBreak,
    rules: Rules<'_>,
) -> Vec<Break> {
    let breaks =
        |cj| break_opportunities_with(text, cfg!(feature = "complex-scripts"), word_break, cj);
    match rules {
        Rules::Uniform(cj) => breaks(cj),
        Rules::Mixed(cj_at) => {
            // Each set over the whole text, so context crosses spans, then
            // each place from the set that decides it.
            let mut out = breaks(false);
            out.retain(|b| !cj_at(b.pos));
            out.extend(breaks(true).into_iter().filter(|b| cj_at(b.pos)));
            out.sort_unstable_by_key(|b| b.pos);
            out
        }
    }
}

/// [`break_opportunities`] with the dictionary for complex scripts on or
/// off (off is plain UAX #14, which the conformance test checks exactly).
fn break_opportunities_with(
    text: &str,
    dictionary: bool,
    word_break: WordBreak,
    chinese_or_japanese: bool,
) -> Vec<Break> {
    let mut options = LineBreakOptions::default();
    if chinese_or_japanese {
        options.strictness = Some(LineBreakStrictness::Normal);
        options.content_locale = Some(&JAPANESE);
    }
    options.word_option = Some(match word_break {
        WordBreak::Normal => LineBreakWordOption::Normal,
        WordBreak::BreakAll => LineBreakWordOption::BreakAll,
        WordBreak::KeepAll => LineBreakWordOption::KeepAll,
    });
    // The `neo` segmenter implements UAX #14 for the Unicode version of the
    // data (18.0); ICU's default constructors still follow 15.1 (D19).
    let mut segmenter = LineSegmenter::new_neo_for_non_complex_scripts(options);
    #[cfg(feature = "complex-scripts")]
    if dictionary {
        segmenter.load_dictionary();
    }
    #[cfg(not(feature = "complex-scripts"))]
    let _ = (dictionary, &mut segmenter);
    let classes = CodePointMapData::<LineBreak>::new();
    segmenter
        .segment_str(text)
        .filter(|&pos| pos > 0)
        .map(|pos| Break {
            pos,
            mandatory: text
                .get(..pos)
                .and_then(|s| s.chars().next_back())
                .is_some_and(|c| {
                    matches!(
                        classes.get(c),
                        LineBreak::MandatoryBreak
                            | LineBreak::CarriageReturn
                            | LineBreak::LineFeed
                            | LineBreak::NextLine
                    )
                }),
        })
        .collect()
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

    /// Unicode's LineBreakTest.txt at the Unicode version of the ICU data
    /// (18.0). Plain UAX #14 must match every line. With the dictionary,
    /// only lines of complex-script (SA) characters may differ: UAX #14
    /// leaves those to dictionaries, and the test file's rule-based answer
    /// for them is not the intended one. Skipped when not fetched
    /// (`tsr corpus:fetch`).
    #[test]
    fn line_break_test_conformance() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../corpus/external/unicode/LineBreakTest.txt"
        );
        let Ok(data) = std::fs::read_to_string(path) else {
            eprintln!("skipped: {path} not fetched");
            return;
        };
        let (mut checked, mut rule_failures, mut dictionary_sa, mut dictionary_other) =
            (0, Vec::new(), 0, Vec::new());
        for (n, raw) in data.lines().enumerate() {
            let (line, description) = raw.split_once('#').unwrap_or((raw, ""));
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let mut text = String::new();
            let mut want = Vec::new();
            for token in line.split_whitespace() {
                match token {
                    "÷" => want.push(text.len()),
                    "×" => {}
                    hex => {
                        text.push(char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap())
                    }
                }
            }
            want.retain(|&p| p > 0);
            checked += 1;
            let positions = |dictionary| -> Vec<usize> {
                break_opportunities_with(&text, dictionary, WordBreak::Normal, false)
                    .iter()
                    .map(|b| b.pos)
                    .collect()
            };
            if positions(false) != want {
                rule_failures.push(format!("line {}: {line}", n + 1));
            }
            if cfg!(feature = "complex-scripts") && positions(true) != want {
                if description.contains("(SA") {
                    dictionary_sa += 1;
                } else {
                    dictionary_other.push(format!("line {}: {line}", n + 1));
                }
            }
        }
        assert!(checked > 19_000, "{checked} lines");
        assert!(
            rule_failures.is_empty(),
            "UAX #14 differences:\n{}",
            rule_failures.join("\n")
        );
        assert!(
            dictionary_other.is_empty(),
            "dictionary differences outside SA:\n{}",
            dictionary_other.join("\n")
        );
        assert!(
            dictionary_sa <= 2,
            "{dictionary_sa} SA lines differ with the dictionary"
        );
    }

    #[test]
    fn mandatory_breaks() {
        let b = break_opportunities(
            "ab cd\nef\r\ngh\u{2029}i",
            WordBreak::Normal,
            Rules::Uniform(false),
        );
        let mandatory: Vec<usize> = b.iter().filter(|b| b.mandatory).map(|b| b.pos).collect();
        // After "\n" (6), after "\r\n" (10), after U+2029 (15); the end is not
        // a hard break.
        assert_eq!(mandatory, vec![6, 10, 15]);
        assert_eq!(b.first().map(|b| (b.pos, b.mandatory)), Some((3, false)));
        assert_eq!(b.last().map(|b| b.pos), Some(16));
    }

    fn positions(text: &str, word_break: WordBreak) -> Vec<usize> {
        break_opportunities_with(text, false, word_break, false)
            .iter()
            .map(|b| b.pos)
            .collect()
    }

    #[test]
    fn word_break_modes() {
        // Latin: break-all opens every letter; keep-all changes nothing.
        let latin = "ab cd";
        assert_eq!(positions(latin, WordBreak::Normal), [3, 5]);
        assert_eq!(positions(latin, WordBreak::KeepAll), [3, 5]);
        assert_eq!(positions(latin, WordBreak::BreakAll), [1, 3, 4, 5]);
        // Korean words: normal breaks between syllables (as UAX #14 does
        // for Hangul); keep-all only at the space.
        let korean = "한국어 문장";
        assert_eq!(positions(korean, WordBreak::Normal), [3, 6, 10, 13, 16]);
        assert_eq!(positions(korean, WordBreak::KeepAll), [10, 16]);
        // Chinese: keep-all keeps the run of ideographs whole, but still
        // breaks after the ideographic comma.
        let chinese = "中文，汉字";
        assert_eq!(positions(chinese, WordBreak::KeepAll), [9, 15]);
        assert_eq!(positions(chinese, WordBreak::Normal), [3, 9, 12, 15]);
        // Break-all never splits a grapheme cluster: e + combining acute.
        assert_eq!(positions("e\u{301}x", WordBreak::BreakAll), [3, 4]);
    }

    fn by(text: &str, rules: Rules<'_>) -> Vec<usize> {
        break_opportunities(text, WordBreak::Normal, rules)
            .iter()
            .map(|b| b.pos)
            .collect()
    }

    #[test]
    fn chinese_and_japanese_break_before_small_kana() {
        // あ っ ー 〜 あ, three bytes each.
        let text = "あっー〜あ";
        assert_eq!(by(text, Rules::Uniform(false)), [12, 15]);
        assert_eq!(by(text, Rules::Uniform(true)), [3, 6, 9, 12, 15]);
        // Never before closing punctuation.
        assert_eq!(by("あ、。」", Rules::Uniform(true)), [12]);
    }

    #[test]
    fn mixed_rules_decide_each_place() {
        let text = "あっあっ\nあっ";
        let cj_at = |pos: usize| (4..=9).contains(&pos);
        assert_eq!(by(text, Rules::Mixed(&cj_at)), [6, 9, 13, 19]);
        let mandatory: Vec<usize> =
            break_opportunities(text, WordBreak::Normal, Rules::Mixed(&|p| p > 9))
                .iter()
                .filter(|b| b.mandatory)
                .map(|b| b.pos)
                .collect();
        assert_eq!(mandatory, [13]);
        assert!(by("", Rules::Mixed(&|_| true)).is_empty());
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
