//! Line break opportunities (UAX #14), from ICU4X.

use icu_properties::{CodePointMapData, props::LineBreak};
use icu_segmenter::LineSegmenter;
use icu_segmenter::options::LineBreakOptions;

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
pub(crate) fn break_opportunities(text: &str) -> Vec<Break> {
    break_opportunities_with(text, cfg!(feature = "complex-scripts"))
}

/// [`break_opportunities`] with the dictionary for complex scripts on or
/// off (off is plain UAX #14, which the conformance test checks exactly).
fn break_opportunities_with(text: &str, dictionary: bool) -> Vec<Break> {
    // The `neo` segmenter implements UAX #14 for the Unicode version of the
    // data (18.0); ICU's default constructors still follow 15.1 (D19).
    let mut segmenter = LineSegmenter::new_neo_for_non_complex_scripts(LineBreakOptions::default());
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
                break_opportunities_with(&text, dictionary)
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
        let b = break_opportunities("ab cd\nef\r\ngh\u{2029}i");
        let mandatory: Vec<usize> = b.iter().filter(|b| b.mandatory).map(|b| b.pos).collect();
        // After "\n" (6), after "\r\n" (10), after U+2029 (15); the end is not
        // a hard break.
        assert_eq!(mandatory, vec![6, 10, 15]);
        assert_eq!(b.first().map(|b| (b.pos, b.mandatory)), Some((3, false)));
        assert_eq!(b.last().map(|b| b.pos), Some(16));
    }
}
