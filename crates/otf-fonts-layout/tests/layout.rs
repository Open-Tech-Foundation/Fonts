//! Properties every layout must have, and error cases.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use otf_fonts_core::{Font, Variations};
use otf_fonts_layout::{Align, Error, LayoutOptions, LineHeight, layout};
use otf_fonts_shape::Shaper;

fn stack() -> Vec<Shaper> {
    [
        "Cantarell-VF.otf",
        "NotoSansTamil-Regular.ttf",
        "NotoSansArabic-Regular.ttf",
        "NotoSansHebrew-Regular.ttf",
    ]
    .iter()
    .map(|name| {
        let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
        let font = Font::from_bytes(std::fs::read(&path).unwrap().into(), 0).unwrap();
        Shaper::new(&font, &Variations::new()).unwrap()
    })
    .collect()
}

const SAMPLES: [&str; 6] = [
    "The quick brown fox jumps over the lazy dog. Pack my box with five dozen liquor jugs!",
    "வணக்கம் உலகம். தமிழ் ஒரு திராவிட மொழி ஆகும்; இது இந்தியாவில் பேசப்படுகிறது.",
    "مرحبا بالعالم، هذه فقرة عربية طويلة مع English و ١٢٣ أرقام.",
    "שלום עולם (Hebrew) with English, 42 and עוד מילים.\nNew paragraph\twith a tab.",
    "Supercalifragilisticexpialidocious antidisestablishmentarianism",
    "a\n\nb\r\nc\u{2028}d   trailing spaces   \n",
];

#[test]
fn lines_tile_the_text_and_fit_the_width() {
    let stack = stack();
    for text in SAMPLES {
        for width in [60.0, 120.0, 250.0, 1000.0] {
            for align in [Align::Start, Align::End, Align::Center, Align::Justify] {
                let options = LayoutOptions::new(16.0).width(width).align(align);
                let block = layout(&stack, text, &options).unwrap();
                // Consecutive, gap-free, covering the whole text.
                let mut at = 0;
                for line in &block.lines {
                    assert_eq!(line.range.start, at, "{text:?} at {width}");
                    assert!(line.content.start == line.range.start);
                    assert!(line.content.end <= line.range.end);
                    at = line.range.end;
                }
                assert_eq!(at, text.len(), "{text:?} at {width}");
                for line in &block.lines {
                    let content = &text[line.content.clone()];
                    // A line over the width holds a single grapheme cluster
                    // (overflow_wrap keeps at least one per line).
                    if line.width > width + 0.01 {
                        assert!(
                            content.chars().count() <= 3,
                            "{content:?} is {} wide at {width}",
                            line.width
                        );
                    }
                    // Inside the box, glyphs advance left to right.
                    assert!(line.x >= -0.01 && line.x + line.width <= width.max(line.width) + 0.01);
                    if align == Align::Justify && line.range.end < text.len() {
                        let next_is_hard = text[line.range.clone()].ends_with('\n');
                        let has_space = content.contains(' ');
                        if !next_is_hard && has_space && line.width <= width {
                            assert!(
                                (line.width - width).abs() < 0.05,
                                "{content:?} not justified"
                            );
                        }
                    }
                }
                // Lines stack downwards without gaps.
                let mut top = 0.0;
                for line in &block.lines {
                    assert!((line.top - top).abs() < 1e-3);
                    assert!(
                        line.baseline > line.top && line.baseline < line.top + line.height + 1e-3
                    );
                    top += line.height;
                }
                assert!((block.height - top).abs() < 1e-3);
            }
        }
    }
}

#[test]
fn no_width_means_one_line_per_paragraph() {
    let block = layout(&stack(), SAMPLES[0], &LayoutOptions::new(16.0)).unwrap();
    assert_eq!(block.lines.len(), 1);
    let block = layout(&stack(), "a\nb\nc", &LayoutOptions::new(16.0)).unwrap();
    assert_eq!(block.lines.len(), 3);
}

#[test]
fn max_lines_cuts_and_marks() {
    let options = LayoutOptions::new(16.0).width(120.0).max_lines(2, "…");
    let block = layout(&stack(), SAMPLES[0], &options).unwrap();
    assert_eq!(block.lines.len(), 2);
    assert!(block.truncated);
    let last = &block.lines[1];
    assert!(last.ellipsis);
    assert!(last.width <= 120.0 + 0.01);
    assert!(
        last.runs.last().unwrap().ellipsis,
        "ellipsis at the end of an LTR line"
    );
    // Not cut, no ellipsis.
    let options = LayoutOptions::new(16.0).width(2000.0).max_lines(2, "…");
    let block = layout(&stack(), SAMPLES[0], &options).unwrap();
    assert!(!block.truncated && !block.lines[0].ellipsis);
}

#[test]
fn trailing_spaces_hang() {
    let block = layout(
        &stack(),
        "word      ",
        &LayoutOptions::new(16.0).width(100.0),
    )
    .unwrap();
    assert_eq!(block.lines.len(), 1);
    let line = &block.lines[0];
    assert_eq!(line.content, 0..4);
    let word = layout(&stack(), "word", &LayoutOptions::new(16.0)).unwrap();
    assert!((line.width - word.width).abs() < 1e-3);
    // Right alignment puts the word, not the spaces, at the edge.
    let right = layout(
        &stack(),
        "word      ",
        &LayoutOptions::new(16.0).width(100.0).align(Align::Right),
    )
    .unwrap();
    assert!((right.lines[0].x + right.lines[0].width - 100.0).abs() < 1e-3);
}

#[test]
fn empty_text_has_no_lines() {
    let block = layout(&stack(), "", &LayoutOptions::new(16.0).width(100.0)).unwrap();
    assert!(block.lines.is_empty());
    assert_eq!(block.height, 0.0);
}

#[test]
fn line_height_modes() {
    let text = "a";
    let normal = layout(&stack(), text, &LayoutOptions::new(20.0)).unwrap();
    let relative = layout(
        &stack(),
        text,
        &LayoutOptions::new(20.0).line_height(LineHeight::Relative(2.0)),
    )
    .unwrap();
    let fixed = layout(
        &stack(),
        text,
        &LayoutOptions::new(20.0).line_height(LineHeight::Fixed(10.0)),
    )
    .unwrap();
    assert!(normal.height > 20.0 && normal.height < 40.0);
    assert!((relative.height - 40.0).abs() < 1e-3);
    assert!((fixed.height - 10.0).abs() < 1e-3);
    // The extra space is shared above and below the glyphs (CSS half-leading).
    let l = &relative.lines[0];
    let above = l.baseline - l.top - l.ascent;
    let below = l.top + l.height - l.baseline - l.descent;
    assert!((above - below).abs() < 1e-3);
}

#[test]
fn invalid_options_are_errors() {
    let s = stack();
    let width = |w: f32| layout(&s, "a", &LayoutOptions::new(16.0).width(w));
    assert!(matches!(width(f32::NAN), Err(Error::InvalidWidth(_))));
    assert!(matches!(width(-1.0), Err(Error::InvalidWidth(_))));
    assert!(matches!(width(f32::INFINITY), Err(Error::InvalidWidth(_))));
    assert!(width(0.0).is_ok(), "zero width wraps every grapheme");

    let height = |h| layout(&s, "a", &LayoutOptions::new(16.0).line_height(h));
    assert!(matches!(
        height(LineHeight::Fixed(-1.0)),
        Err(Error::InvalidSpacing(_))
    ));
    assert!(matches!(
        height(LineHeight::Relative(f32::NAN)),
        Err(Error::InvalidSpacing(_))
    ));

    let mut tabs = LayoutOptions::new(16.0);
    tabs.tab_size = -2.0;
    assert!(matches!(
        layout(&s, "a", &tabs),
        Err(Error::InvalidSpacing(_))
    ));

    assert!(matches!(
        layout(&[], "a", &LayoutOptions::new(16.0)),
        Err(Error::Shape(otf_fonts_shape::Error::NoFonts))
    ));
    assert!(matches!(
        layout(&s, "a", &LayoutOptions::new(0.0)),
        Err(Error::Shape(_))
    ));
}

#[test]
fn zero_width_puts_each_grapheme_on_its_own_line() {
    let block = layout(&stack(), "abc வண", &LayoutOptions::new(16.0).width(0.0)).unwrap();
    let contents: Vec<&str> = block
        .lines
        .iter()
        .map(|l| &"abc வண"[l.content.clone()])
        .collect();
    assert_eq!(contents, ["a", "b", "c", "வ", "ண"]);
}

#[cfg(feature = "complex-scripts")]
#[test]
fn thai_breaks_between_words_without_spaces() {
    // Thai has no spaces between words; the dictionary finds the breaks.
    // Cantarell has no Thai, so widths are .notdef boxes, which is fine for
    // where the lines break.
    let text = "ภาษาไทยเป็นภาษาที่ไม่มีการเว้นวรรคระหว่างคำ";
    let block = layout(&stack(), text, &LayoutOptions::new(16.0).width(100.0)).unwrap();
    let lines: Vec<&str> = block.lines.iter().map(|l| &text[l.range.clone()]).collect();
    // "Thai language is | a language with no | spacing | between words":
    // every line ends at a word boundary.
    assert_eq!(lines, ["ภาษาไทยเป็น", "ภาษาที่ไม่มี", "การเว้นวรรค", "ระหว่างคำ"]);
}

#[test]
fn glyph_texts_spell_out_each_line() {
    let stack = stack();
    for text in SAMPLES {
        for width in [80.0, 250.0] {
            let block = layout(&stack, text, &LayoutOptions::new(16.0).width(width)).unwrap();
            let mut glyphs = block.glyph_texts(text);
            for line in &block.lines {
                // The non-empty texts, in logical order, are the line's
                // content less its tabs.
                let mut pieces: Vec<(u32, &str)> = Vec::new();
                for run in &line.runs {
                    for g in &run.glyphs {
                        let (font, id, piece) = glyphs.next().unwrap();
                        assert_eq!((font, id), (run.font, g.id));
                        if let Some(piece) = piece.filter(|p| !p.is_empty()) {
                            pieces.push((g.cluster, piece));
                        }
                    }
                }
                pieces.sort_by_key(|p| p.0);
                let joined: String = pieces.iter().map(|p| p.1).collect();
                let want: String = text[line.content.clone()].replace('\t', "");
                assert_eq!(joined, want, "{text:?} at {width}");
            }
            assert!(glyphs.next().is_none());
        }
    }
}

#[test]
fn glyph_texts_of_clusters_and_ellipsis() {
    let stack = stack();
    // Tamil "கொ" is one cluster drawn with two glyphs (ெ before க, then ா):
    // one carries the text, the other carries none.
    let block = layout(&stack, "கொ", &LayoutOptions::new(16.0)).unwrap();
    let texts: Vec<Option<&str>> = block.glyph_texts("கொ").map(|g| g.2).collect();
    assert_eq!(texts.len(), 3, "{texts:?}");
    assert_eq!(texts.iter().filter(|t| **t == Some("கொ")).count(), 1);
    assert_eq!(texts.iter().filter(|t| **t == Some("")).count(), 2);

    // The ellipsis has no text of its own in the paragraph.
    let options = LayoutOptions::new(16.0).width(60.0).no_wrap("…");
    let text = "A line that is too long";
    let block = layout(&stack, text, &options).unwrap();
    let last = block.glyph_texts(text).last().unwrap();
    assert_eq!(last.2, None);
    assert!(block.lines[0].ellipsis);
}
