//! Line break opportunities (UAX #14), from ICU4X.

use icu_locale_core::{LanguageIdentifier, langid};
use icu_properties::{CodePointMapData, props::LineBreak};
use icu_segmenter::LineSegmenter;
use icu_segmenter::options::{LineBreakOptions, LineBreakStrictness, LineBreakWordOption};

use crate::WordBreak;
use crate::trailing::Inserted;

/// The locale for ICU's Chinese and Japanese rules, which are the same.
static JAPANESE: LanguageIdentifier = langid!("ja");

/// The rules for the breaks of some text.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rules {
    /// The Chinese and Japanese rules.
    pub cj: bool,
    pub word_break: WordBreak,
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
/// dictionary with the `complex-scripts` feature.
///
/// `sets` are the rules in use, and `rules_at` gives those that decide the
/// break at a byte offset, if there is more than one. `word_break` tailors
/// breaks between letters as CSS `word-break` does.
///
/// The Chinese and Japanese rules are CSS's `line-break: normal`: lines may
/// also start with small kana, `ー`, `〜` and `゠`. Everything else keeps UAX
/// #14's default, which is CSS's `strict` (D39).
pub(crate) fn break_opportunities(
    text: &str,
    sets: &[Rules],
    rules_at: impl Fn(usize) -> Rules,
) -> Vec<Break> {
    let breaks = |rules| break_opportunities_with(text, cfg!(feature = "complex-scripts"), rules);
    if let &[rules] = sets {
        return breaks(rules);
    }
    // Each set over the whole text, so context crosses spans, then each place
    // from the set that decides it.
    let mut out = Vec::new();
    for &rules in sets {
        out.extend(
            breaks(rules)
                .into_iter()
                .filter(|b| rules_at(b.pos) == rules),
        );
    }
    out.sort_unstable_by_key(|b| b.pos);
    out
}

/// The breaks of [`WhiteSpace::BreakSpaces`](crate::WhiteSpace::BreakSpaces),
/// where `applies` says a character is under it: after every space, but not
/// between one and a hard break, which ends the line itself (CSS Text 3 §3).
pub(crate) fn breaks_after_spaces(
    text: &str,
    applies: impl Fn(usize) -> bool,
    inserted: &Inserted,
) -> impl Iterator<Item = Break> {
    text.char_indices().filter_map(move |(i, c)| {
        let pos = i + c.len_utf8();
        let next = text.get(inserted.past(pos)..)?.chars().next()?;
        (is_space(c) && !is_hard_break(next) && applies(i)).then_some(Break {
            pos,
            mandatory: false,
        })
    })
}

pub(crate) const NO_BREAK_SPACE: char = '\u{a0}';

/// White space or another space separator in the sense of CSS Text 3 §4: not a
/// hard break or a no-break space.
pub(crate) fn is_space(c: char) -> bool {
    c.is_whitespace() && c != NO_BREAK_SPACE && !is_hard_break(c)
}

/// A character that ends a line (UAX #14's BK, CR, LF and NL).
pub(crate) fn is_hard_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\u{B}' | '\u{C}' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// [`break_opportunities`] with the dictionary for complex scripts on or
/// off (off is plain UAX #14, which the conformance test checks exactly).
fn break_opportunities_with(text: &str, dictionary: bool, rules: Rules) -> Vec<Break> {
    let mut options = LineBreakOptions::default();
    if rules.cj {
        options.strictness = Some(LineBreakStrictness::Normal);
        options.content_locale = Some(&JAPANESE);
    }
    options.word_option = Some(match rules.word_break {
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

    fn rules(cj: bool) -> Rules {
        Rules {
            cj,
            word_break: WordBreak::Normal,
        }
    }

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
                break_opportunities_with(&text, dictionary, rules(false))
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
        let text = "ab cd\nef\r\ngh\u{2029}i";
        let b = break_opportunities_with(text, true, rules(false));
        let mandatory: Vec<usize> = b.iter().filter(|b| b.mandatory).map(|b| b.pos).collect();
        // After "\n" (6), after "\r\n" (10), after U+2029 (15); the end is not
        // a hard break.
        assert_eq!(mandatory, vec![6, 10, 15]);
        assert_eq!(b.first().map(|b| (b.pos, b.mandatory)), Some((3, false)));
        assert_eq!(b.last().map(|b| b.pos), Some(16));
    }

    fn positions(text: &str, word_break: WordBreak) -> Vec<usize> {
        let cj = false;
        break_opportunities_with(text, false, Rules { cj, word_break })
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

    fn places(breaks: &[Break]) -> Vec<usize> {
        breaks.iter().map(|b| b.pos).collect()
    }

    #[test]
    fn chinese_and_japanese_break_before_small_kana() {
        let by = |text: &str, cj| places(&break_opportunities_with(text, true, rules(cj)));
        // あ っ ー 〜 あ, three bytes each.
        let text = "あっー〜あ";
        assert_eq!(by(text, false), [12, 15]);
        assert_eq!(by(text, true), [3, 6, 9, 12, 15]);
        // Never before closing punctuation.
        assert_eq!(by("あ、。」", true), [12]);
    }

    #[test]
    fn mixed_rules_decide_each_place() {
        let both = [rules(false), rules(true)];
        let text = "あっあっ\nあっ";
        let breaks = break_opportunities(text, &both, |pos| rules((4..=9).contains(&pos)));
        assert_eq!(places(&breaks), [6, 9, 13, 19]);
        let mut breaks = break_opportunities(text, &both, |pos| rules(pos > 9));
        breaks.retain(|b| b.mandatory);
        assert_eq!(places(&breaks), [13]);
        assert!(break_opportunities("", &both, |_| rules(true)).is_empty());
        // Break-all up to byte 3.
        let of = |word_break| Rules {
            cj: false,
            word_break,
        };
        let sets = [WordBreak::Normal, WordBreak::BreakAll].map(of);
        let breaks = break_opportunities("abcdef g", &sets, |pos| sets[usize::from(pos <= 3)]);
        assert_eq!(places(&breaks), [1, 2, 3, 7, 8]);
    }

    #[test]
    fn every_space_ends_a_line_with_break_spaces() {
        let none = Inserted::default();
        let after = |text: &str| -> Vec<usize> {
            let breaks = breaks_after_spaces(text, |pos| pos < 6, &none);
            breaks.map(|b| b.pos).collect()
        };
        assert_eq!(after("a  b\tc  d"), [2, 3, 5]);
        // Not at the end, nor before a hard break or after a no-break space.
        assert_eq!(after("a \nb "), [0usize; 0]);
        assert_eq!(after("a\u{a0}b"), [0usize; 0]);
        assert_eq!(after("a\u{2003}b"), [4]);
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
