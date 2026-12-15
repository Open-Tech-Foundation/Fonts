//! Shaping, itemization, bidi and fallback with the fonts in `corpus/fonts`.
//!
//! Exact glyph values come from HarfBuzz 15.0.0 (uharfbuzz 0.57) on the same
//! files. The wider comparison is `scripts/check-harfbuzz.py`
//! (`tsr harfbuzz`).

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use otf_fonts_core::{Font, GlyphId, Tag, Variations};
use otf_fonts_shape::{Direction, Error, ShapeOptions, ShapedText, Shaper, shape_text};

fn shaper(name: &str) -> Shaper {
    let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
    let font = Font::from_bytes(std::fs::read(&path).unwrap().into(), 0).unwrap();
    Shaper::new(&font, &Variations::new()).unwrap()
}

fn latin() -> Shaper {
    shaper("Cantarell-VF.otf")
}
fn tamil() -> Shaper {
    shaper("NotoSansTamil-Regular.ttf")
}
fn arabic() -> Shaper {
    shaper("NotoSansArabic-Regular.ttf")
}
fn hebrew() -> Shaper {
    shaper("NotoSansHebrew-Regular.ttf")
}

/// Glyphs as (id, cluster, x_advance) in design units.
fn simple(glyphs: &[otf_fonts_shape::Glyph]) -> Vec<(u32, u32, i32)> {
    glyphs
        .iter()
        .map(|g| (g.id.0, g.cluster, g.x_advance as i32))
        .collect()
}

fn runs_text<'a>(shaped: &ShapedText, text: &'a str) -> Vec<(usize, &'a str, u8)> {
    shaped
        .runs
        .iter()
        .map(|r| (r.font, &text[r.range.clone()], r.level))
        .collect()
}

#[test]
fn single_runs_match_harfbuzz() {
    let opts = ShapeOptions::new(1000.0);
    // Tamil: ஸ + ் + ர + ீ forms one ligature.
    assert_eq!(
        simple(&tamil().shape("ஸ்ரீ", &opts).unwrap()),
        [(163, 0, 1514)]
    );
    // Arabic lam-alef, right to left: glyphs in visual order. Clusters are
    // byte offsets (2 bytes per Arabic letter); HarfBuzz agrees given UTF-8.
    assert_eq!(
        simple(&arabic().shape("لا", &opts).unwrap()),
        [(10, 2, 363), (73, 0, 219)]
    );
    assert_eq!(
        simple(&arabic().shape("سلام", &opts).unwrap()),
        [(74, 6, 484), (11, 4, 379), (71, 2, 220), (37, 0, 784)]
    );
    // CFF2: the fi ligature, and turning it off.
    assert_eq!(
        simple(&latin().shape("fi AV", &opts).unwrap()),
        [(489, 0, 586), (1109, 2, 220), (1, 3, 626), (222, 4, 603)]
    );
    let no_liga = opts.clone().feature(Tag::new(b"liga"), 0);
    assert_eq!(
        simple(&latin().shape("fi AV", &no_liga).unwrap()),
        [
            (311, 0, 340),
            (324, 1, 246),
            (1109, 2, 220),
            (1, 3, 626),
            (222, 4, 603)
        ]
    );
}

#[test]
fn positions_scale_with_size() {
    let big = latin().shape("fi AV", &ShapeOptions::new(1000.0)).unwrap();
    let small = latin().shape("fi AV", &ShapeOptions::new(10.0)).unwrap();
    for (b, s) in big.iter().zip(&small) {
        assert_eq!(b.id, s.id);
        assert!((b.x_advance / 100.0 - s.x_advance).abs() < 1e-4);
    }
}

#[test]
fn variations_change_advances() {
    let path = format!(
        "{}/../../corpus/fonts/Cantarell-VF.otf",
        env!("CARGO_MANIFEST_DIR")
    );
    let font = Font::from_bytes(std::fs::read(path).unwrap().into(), 0).unwrap();
    let regular = Shaper::new(&font, &Variations::new()).unwrap();
    let bold = Shaper::new(&font, &Variations::new().set(Tag::new(b"wght"), 800.0)).unwrap();
    let opts = ShapeOptions::new(1000.0);
    let w = |s: &Shaper| -> f32 {
        s.shape("Hamburg", &opts)
            .unwrap()
            .iter()
            .map(|g| g.x_advance)
            .sum()
    };
    assert!(w(&bold) > w(&regular), "{} vs {}", w(&bold), w(&regular));
}

#[test]
fn fallback_splits_by_font_and_keeps_punctuation_with_its_run() {
    let stack = [latin(), tamil(), arabic()];
    let text = "Invoice 1042 — வணக்கம் — مرحبا!";
    let shaped = shape_text(&stack, text, &ShapeOptions::new(12.0)).unwrap();
    assert!(shaped.missing.is_empty());
    let runs = runs_text(&shaped, text);
    assert_eq!(runs[0], (0, "Invoice 1042 — ", 0));
    // The dash and space after Tamil stay in the Tamil font, which has them.
    assert_eq!(runs[1], (1, "வணக்கம் — ", 0));
    assert_eq!(runs[2].0, 2);
    assert_eq!(runs[2].2, 1, "Arabic is right to left");
    assert_eq!(shaped.runs[1].script, Tag::new(b"Taml"));
    assert_eq!(shaped.runs[2].script, Tag::new(b"Arab"));
    // Every byte is in exactly one run, in order.
    let mut at = 0;
    for run in &shaped.runs {
        assert_eq!(run.range.start, at);
        at = run.range.end;
    }
    assert_eq!(at, text.len());
}

#[test]
fn clusters_are_offsets_into_the_whole_text() {
    let stack = [latin(), tamil()];
    let text = "ab வணக்கம்";
    let shaped = shape_text(&stack, text, &ShapeOptions::new(12.0)).unwrap();
    let tamil_run = &shaped.runs[1];
    let first = tamil_run.glyphs.first().unwrap().cluster as usize;
    assert_eq!(first, tamil_run.range.start);
    assert!(
        tamil_run
            .glyphs
            .iter()
            .all(|g| tamil_run.range.contains(&(g.cluster as usize)))
    );
    // Left to right: clusters never decrease.
    assert!(
        tamil_run
            .glyphs
            .windows(2)
            .all(|w| w[0].cluster <= w[1].cluster)
    );
}

#[test]
fn bidi_levels_and_visual_order() {
    let stack = [hebrew(), latin()];
    // A Hebrew paragraph (base RTL) with an English phrase inside.
    let text = "שלום abc עולם";
    let shaped = shape_text(&stack, text, &ShapeOptions::new(12.0)).unwrap();
    let logical: Vec<_> = runs_text(&shaped, text);
    assert_eq!(logical[0], (0, "שלום ", 1));
    assert_eq!(logical[1], (1, "abc", 2));
    assert_eq!(logical[2], (0, " עולם", 1));
    // Displayed right to left: the last Hebrew word comes first from the left.
    let visual: Vec<&str> = shaped
        .visual_runs()
        .iter()
        .map(|r| &text[r.range.clone()])
        .collect();
    assert_eq!(visual, [" עולם", "abc", "שלום "]);
    assert_eq!(shaped.runs[0].direction(), Direction::RightToLeft);
    assert_eq!(shaped.runs[1].direction(), Direction::LeftToRight);

    // An English paragraph keeps the Hebrew word in place.
    let text = "abc שלום def";
    let shaped = shape_text(&[latin(), hebrew()], text, &ShapeOptions::new(12.0)).unwrap();
    let visual: Vec<&str> = shaped
        .visual_runs()
        .iter()
        .map(|r| &text[r.range.clone()])
        .collect();
    assert_eq!(visual, ["abc ", "שלום", " def"]);
}

#[test]
fn forced_base_direction() {
    let text = "abc";
    let rtl = ShapeOptions::new(12.0).direction(Direction::RightToLeft);
    let shaped = shape_text(&[latin()], text, &rtl).unwrap();
    assert_eq!(shaped.runs[0].level, 2, "LTR text in an RTL paragraph");
}

#[test]
fn uncovered_text_is_reported_not_dropped() {
    let text = "a ทดสอบ b";
    let shaped = shape_text(&[latin(), hebrew()], text, &ShapeOptions::new(12.0)).unwrap();
    let thai = text.find('ท').unwrap();
    let after = text.rfind(' ').unwrap();
    assert_eq!(shaped.missing, vec![thai..after]);
    let notdefs: usize = shaped
        .runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .filter(|g| g.id == GlyphId::NOTDEF)
        .count();
    assert!(notdefs >= 1, "missing text still produces glyphs");
}

#[test]
fn marks_fall_back_with_their_base() {
    // Hebrew letters with points: the Latin font lacks both; the whole
    // cluster goes to the Hebrew font.
    let text = "x שָׁ";
    let shaped = shape_text(&[latin(), hebrew()], text, &ShapeOptions::new(12.0)).unwrap();
    let hebrew_run = shaped.runs.iter().find(|r| r.font == 1).unwrap();
    assert_eq!(&text[hebrew_run.range.clone()], "שָׁ");
    assert!(shaped.missing.is_empty());
}

#[test]
fn empty_text_and_errors() {
    let shaped = shape_text(&[latin()], "", &ShapeOptions::new(12.0)).unwrap();
    assert!(shaped.runs.is_empty());
    assert_eq!(shaped.width(), 0.0);
    assert!(
        latin()
            .shape("", &ShapeOptions::new(12.0))
            .unwrap()
            .is_empty()
    );

    assert_eq!(
        shape_text(&[], "abc", &ShapeOptions::new(12.0)).unwrap_err(),
        Error::NoFonts
    );
    let mut opts = ShapeOptions::new(12.0);
    opts.max_len = 2;
    assert_eq!(
        latin().shape("abc", &opts).unwrap_err(),
        Error::TooLong { len: 3, max: 2 }
    );
    assert!(matches!(
        latin().shape("abc", &ShapeOptions::new(f32::NAN)),
        Err(Error::Font(otf_fonts_core::Error::InvalidSize(_)))
    ));
}

#[test]
fn width_is_the_sum_of_advances() {
    let stack = [latin(), tamil()];
    let shaped = shape_text(&stack, "ab வணக்கம்", &ShapeOptions::new(16.0)).unwrap();
    let sum: f32 = shaped
        .runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .map(|g| g.x_advance)
        .sum();
    assert!((shaped.width() - sum).abs() < 1e-3);
    assert!(shaped.width() > 0.0);
}

#[test]
fn shaper_is_send_sync_and_language_is_applied() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Shaper>();
    assert_send_sync::<ShapedText>();
    // An unknown language is ignored rather than an error.
    let opts = ShapeOptions::new(12.0).language("not a language!");
    assert!(latin().shape("abc", &opts).is_ok());
}

#[test]
fn hostile_text_never_panics() {
    let stack = [latin(), tamil(), arabic(), hebrew()];
    let samples = [
        "\u{202E}abc\u{202C}\u{2067}שלום\u{2069}",
        "\u{200D}\u{200C}\u{FE0F}\u{0301}",
        &"\u{0301}".repeat(500),
        &"\u{202B}".repeat(200),
        "\u{FFFF}\u{10FFFF}\u{E0001}",
        "a\nb\r\nc\u{2029}ש",
    ];
    for text in samples {
        let shaped = shape_text(&stack, text, &ShapeOptions::new(12.0)).unwrap();
        let covered: usize = shaped.runs.iter().map(|r| r.range.len()).sum();
        assert_eq!(covered, text.len(), "{text:?}");
    }
}

#[test]
fn many_paragraphs_stay_linear() {
    // Bidi rule L1 runs per paragraph; it must not touch the whole text each
    // time (that was quadratic).
    let text = "a ש\n".repeat(40_000);
    let start = std::time::Instant::now();
    let shaped = shape_text(&[latin(), hebrew()], &text, &ShapeOptions::new(12.0)).unwrap();
    assert!(!shaped.runs.is_empty());
    assert!(
        start.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn plan_cache_never_mixes_settings() {
    // One shaper, alternating features and directions: each result must
    // match a fresh shaper's.
    let shared = latin();
    let on = ShapeOptions::new(1000.0);
    let off = on.clone().feature(Tag::new(b"liga"), 0);
    let rtl = on.clone().direction(Direction::RightToLeft);
    for _ in 0..3 {
        for opts in [&on, &off, &rtl] {
            assert_eq!(
                shared.shape("fi AV", opts).unwrap(),
                latin().shape("fi AV", opts).unwrap()
            );
        }
    }
    // More combinations than the cache holds still shape correctly.
    for value in 0..40u32 {
        let opts = on.clone().feature(Tag::new(b"salt"), value);
        assert_eq!(
            shared.shape("fi", &opts).unwrap(),
            latin().shape("fi", &opts).unwrap()
        );
    }
}

#[test]
fn visual_order_stays_within_paragraphs() {
    // An RTL paragraph, then an LTR one: reordering must not mix them.
    let text = "שלום abc\nxyz עולם";
    let shaped = shape_text(&[hebrew(), latin()], text, &ShapeOptions::new(12.0)).unwrap();
    assert_eq!(shaped.paragraphs.len(), 2);
    let visual: Vec<&str> = shaped
        .visual_runs()
        .iter()
        .map(|r| text[r.range.clone()].trim())
        .filter(|s| !s.is_empty())
        .collect();
    assert_eq!(visual, ["abc", "שלום", "xyz", "עולם"]);
}

#[test]
fn shape_line_applies_l1_at_the_line_end() {
    use otf_fonts_shape::{BidiParagraphs, shape_line};
    // "abc " inside a Hebrew paragraph: as a whole line the trailing space
    // goes back to the paragraph level (1).
    let text = "שלום abc def";
    let bidi = BidiParagraphs::new(text, None);
    let end = text.find("def").unwrap();
    let line = shape_line(
        &[hebrew(), latin()],
        text,
        0..end,
        &bidi,
        &ShapeOptions::new(12.0),
    )
    .unwrap();
    let last = line.runs.last().unwrap();
    assert_eq!(&text[last.range.clone()], " ");
    assert_eq!(last.level, 1);
    assert_eq!(line.paragraphs, vec![0..end]);
}

#[test]
fn shapers_refuse_non_finite_variation_values() {
    let path = format!(
        "{}/../../corpus/fonts/Cantarell-VF.otf",
        env!("CARGO_MANIFEST_DIR")
    );
    let font = Font::from_bytes(std::fs::read(&path).unwrap().into(), 0).unwrap();
    let wght = Tag::new(b"wght");
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let err = Shaper::new(&font, &Variations::new().set(wght, value))
            .err()
            .unwrap();
        assert!(
            matches!(&err, Error::Font(otf_fonts_core::Error::InvalidCoordinate { axis, .. })
                if *axis == wght),
            "{value}: {err}"
        );
    }
    // A finite value outside the axis still clamps and shapes.
    assert!(Shaper::new(&font, &Variations::new().set(wght, 5000.0)).is_ok());
}

#[test]
fn emoji_shape_to_glyphs_with_bitmaps() {
    // The flag of India is two regional indicators that the emoji font's
    // GSUB joins into one glyph; that glyph and the plain emoji each have a
    // CBDT bitmap, so a renderer can draw what shaping returns.
    let emoji = shaper("NotoColorEmoji-Subset.ttf");
    let opts = ShapeOptions::new(2048.0);
    let flag = emoji.shape("\u{1F1EE}\u{1F1F3}", &opts).unwrap();
    assert_eq!(flag.len(), 1, "{flag:?}");
    let text = emoji.shape("\u{1F600}\u{1F44D}", &opts).unwrap();
    assert_eq!(simple(&text), [(4, 0, 2550), (3, 4, 2550)]);
    for glyph in flag.iter().chain(&text) {
        let bitmap = emoji.font().bitmap(glyph.id, 64.0).unwrap().unwrap();
        assert_eq!((bitmap.width, bitmap.height), (136, 128));
    }
    assert!(
        flag[0].id.0 > 4,
        "the flag is a GSUB ligature, not a cmap glyph"
    );
}

#[test]
fn segments_shape_with_their_own_fonts_and_options() {
    use otf_fonts_shape::{BidiParagraphs, Segment, shape_line, shape_segments};
    let one = [latin(), hebrew()];
    let other = [hebrew(), latin()];
    let small = ShapeOptions::new(10.0);
    let big = ShapeOptions::new(30.0);
    let text = "office שלום done";
    let bidi = BidiParagraphs::new(text, None);
    let line = 0..text.len();
    let he = text.find('ש').unwrap();

    // One segment over the line is shape_line.
    let whole = shape_segments(
        text,
        line.clone(),
        &bidi,
        &[Segment::new(line.clone(), &one, &small)],
    )
    .unwrap();
    assert_eq!(
        whole,
        shape_line(&one, text, line.clone(), &bidi, &small).unwrap()
    );

    // Two segments: the second in its own stack and size. No run crosses
    // the boundary, and fonts index each segment's stack.
    let shaped = shape_segments(
        text,
        line.clone(),
        &bidi,
        &[
            Segment::new(0..3, &one, &small),
            Segment::new(3..text.len(), &other, &big),
        ],
    )
    .unwrap();
    assert!(
        shaped
            .runs
            .iter()
            .all(|r| r.range.end <= 3 || r.range.start >= 3)
    );
    let hebrew_run = shaped.runs.iter().find(|r| r.range.start == he).unwrap();
    assert_eq!((hebrew_run.font, hebrew_run.level), (0, 1));
    let tail = shaped.runs.last().unwrap();
    assert_eq!(tail.font, 1, "Latin in the second stack is its font 1");
    let first = &shaped.runs[0];
    assert_eq!(&text[first.range.clone()], "off");
    // 'f' then 'f' at size 10, the "fi" ligature not formed across segments.
    assert_eq!(first.glyphs.len(), 3);
    assert!(tail.width() > 2.0 * whole.runs.last().unwrap().width());

    // Gaps are left unshaped (layout puts inline objects there).
    let gappy = shape_segments(
        text,
        line.clone(),
        &bidi,
        &[
            Segment::new(0..3, &one, &small),
            Segment::new(6..text.len(), &one, &small),
        ],
    )
    .unwrap();
    assert!(
        gappy
            .runs
            .iter()
            .all(|r| r.range.start >= 6 || r.range.end <= 3)
    );
    assert!(
        shape_segments(text, line.clone(), &bidi, &[])
            .unwrap()
            .runs
            .is_empty()
    );

    // Out of order, outside the line, splitting a character: errors.
    let bad = |segments: &[Segment<'_>]| shape_segments(text, line.clone(), &bidi, segments);
    assert_eq!(
        bad(&[
            Segment::new(4..6, &one, &small),
            Segment::new(0..3, &one, &small)
        ]),
        Err(Error::InvalidRange)
    );
    assert_eq!(
        bad(&[Segment::new(0..99, &one, &small)]),
        Err(Error::InvalidRange)
    );
    assert_eq!(
        bad(&[Segment::new(0..he + 1, &one, &small)]),
        Err(Error::InvalidRange)
    );
    assert_eq!(bad(&[Segment::new(0..3, &[], &small)]), Err(Error::NoFonts));
    assert!(matches!(
        bad(&[Segment::new(0..3, &one, &ShapeOptions::new(f32::NAN))]),
        Err(Error::Font(_))
    ));
    assert_eq!(
        shape_segments(text, 0..99, &bidi, &[]),
        Err(Error::InvalidRange)
    );
}
