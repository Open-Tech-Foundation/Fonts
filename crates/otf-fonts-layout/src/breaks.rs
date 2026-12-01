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
/// including the end.
pub(crate) fn break_opportunities(text: &str) -> Vec<Break> {
    let options = LineBreakOptions::default();
    #[cfg(feature = "complex-scripts")]
    let segmenter = LineSegmenter::new_dictionary(options);
    #[cfg(not(feature = "complex-scripts"))]
    let segmenter = LineSegmenter::new_for_non_complex_scripts(options);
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

    /// Rules added to UAX #14 after Unicode 15.1, which ICU4X 2.2 (pinned
    /// for ES-Runtime, D12) does not implement; 2.3 does, and this list
    /// goes when ICU is bumped (D16). A test line that differs must name one
    /// of these markers in its description.
    const KNOWN_DIFFERENCES: [(&str, &str); 16] = [
        ("(AK)", "LB28a Brahmic orthographic syllables"),
        ("(AP)", "LB28a Brahmic orthographic syllables"),
        ("(AS)", "LB28a Brahmic orthographic syllables"),
        ("(VF)", "LB28a Brahmic orthographic syllables"),
        ("(VI)", "LB28a Brahmic orthographic syllables"),
        ("(HH)", "LB20.1 Hebrew maqaf"),
        (
            "ExtPictUnassigned",
            "unassigned Extended_Pictographic code points",
        ),
        ("(SA_M", "LB1: SA marks after a non-SA base count as CM"),
        ("(QU_P", "LB19a East Asian quotation marks"),
        ("[15.3]", "LB15c: SP ÷ IS NU"),
        ("[25.", "LB25 numeric expressions"),
        ("(PO", "LB25 (Unicode 16): CL/CP ÷ PO/PR and PO/PR ÷ OP"),
        ("(PR", "LB25 (Unicode 16): CL/CP ÷ PO/PR and PO/PR ÷ OP"),
        ("(SY)", "LB25 (Unicode 16): SY ÷ NU"),
        (
            "[20.1]",
            "LB20.1: a word-initial hyphen stays with the next letter",
        ),
        ("(HL)", "LB21a (Unicode 16): HL HY ÷ HL"),
    ];
    /// The number of differing lines with ICU4X 2.2; it may only shrink.
    const MAX_KNOWN_DIFFERENCES: usize = 321;

    /// Unicode's LineBreakTest.txt at the Unicode version of the ICU data
    /// (17.0). Skipped when not fetched (`tsr corpus:fetch`).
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
        let (mut checked, mut known, mut unknown) = (0, 0, Vec::new());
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
            let got: Vec<usize> = break_opportunities(&text).iter().map(|b| b.pos).collect();
            checked += 1;
            if got == want {
                continue;
            }
            if KNOWN_DIFFERENCES
                .iter()
                .any(|(marker, _)| description.contains(marker))
            {
                known += 1;
            } else {
                unknown.push(format!(
                    "line {}: {line}\n  want {want:?}\n  got  {got:?}",
                    n + 1
                ));
            }
        }
        assert!(checked > 19_000, "{checked} lines");
        assert!(
            unknown.is_empty(),
            "unexplained differences:\n{}",
            unknown.join("\n")
        );
        assert!(
            known <= MAX_KNOWN_DIFFERENCES,
            "{known} known differences, more than the {MAX_KNOWN_DIFFERENCES} recorded"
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
