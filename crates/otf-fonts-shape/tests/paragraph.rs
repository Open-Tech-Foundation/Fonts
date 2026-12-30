//! Lines taken from a paragraph shaped once are the lines shaped whole.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::ops::Range;

use otf_fonts_core::{Font, Tag, Variations};
use otf_fonts_shape::{
    BidiParagraphs, Error, Segment, ShapeOptions, ShapedParagraph, ShapedPieces, ShapedText,
    Shaper, shape_segments,
};

fn load(path: &str) -> Shaper {
    let path = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
    let font = Font::from_bytes(std::fs::read(&path).unwrap().into(), 0).unwrap();
    Shaper::new(&font, &Variations::new()).unwrap()
}

fn stack() -> Vec<Shaper> {
    [
        "corpus/fonts/Cantarell-VF.otf",
        "corpus/fonts/NotoSansTamil-Regular.ttf",
        "corpus/fonts/NotoSansArabic-Regular.ttf",
        "corpus/fonts/NotoSansHebrew-Regular.ttf",
    ]
    .map(load)
    .to_vec()
}

/// Kerns, which Cantarell does not.
fn kerning() -> Vec<Shaper> {
    vec![load("crates/otf-fonts-bundled/fonts/NotoSans-Regular.ttf")]
}

/// `unsafe_to_break` describes the text a glyph was shaped in.
fn without_flags(mut shaped: ShapedText) -> ShapedText {
    for g in shaped.runs.iter_mut().flat_map(|r| &mut r.glyphs) {
        g.unsafe_to_break = false;
    }
    shaped
}

/// Checks every range of characters in every paragraph of `text`, in
/// segments cut at `cuts`.
fn check(text: &str, cuts: &[usize], stack: &[Shaper], options: &ShapeOptions) {
    let bidi = BidiParagraphs::new(text, options.direction);
    let segments = |line: &Range<usize>| -> Vec<Segment<'_>> {
        let starts = [0].into_iter().chain(cuts.iter().copied());
        let ends = cuts.iter().copied().chain([text.len()]);
        starts
            .zip(ends)
            .map(|(a, b)| a.max(line.start)..b.min(line.end))
            .filter(|r| r.start < r.end)
            .map(|r| Segment::new(r, stack, options))
            .collect()
    };
    for (para, _) in bidi.paragraphs() {
        let whole = ShapedParagraph::new(text, para.clone(), &bidi, &segments(&para)).unwrap();
        let mut pieces = ShapedPieces::new();
        let places: Vec<usize> = (para.start..=para.end)
            .filter(|&i| text.is_char_boundary(i))
            .collect();
        for (i, &a) in places.iter().enumerate() {
            for &b in &places[i + 1..] {
                let line = whole.line(text, a..b, &bidi, &segments(&(a..b))).unwrap();
                let want = shape_segments(text, a..b, &bidi, &segments(&(a..b))).unwrap();
                // Asked for as one piece they are the same, or it is not sure.
                let within = segments(&para);
                let within = within.iter().find(|s| s.range.end > a);
                for _ in 0..2 {
                    let within = Segment::new(within.unwrap().range.clone(), stack, options);
                    let piece = whole.piece(text, &(a..b), &bidi, &within, &mut pieces);
                    if let Some((level, glyphs)) = piece.unwrap() {
                        let mut got = want.clone();
                        got.runs[0].glyphs = glyphs.to_vec();
                        got.runs[0].level = level;
                        got.runs.truncate(1);
                        let (got, want) = (without_flags(got), without_flags(want.clone()));
                        assert_eq!(got, want, "{:?} of {text:?}", &text[a..b]);
                    }
                }
                assert_eq!(
                    without_flags(line),
                    without_flags(want),
                    "{:?} of {text:?}",
                    &text[a..b]
                );
            }
        }
    }
}

const TEXTS: [&str; 8] = [
    "office fjord waffle, difficult",
    "To AV, WAVE Ty. P.A. “LT” Yo",
    "السلام عليكم ورحمة الله",
    "خطّ عربيّ: لِلَّهِ ١٢٣ (لا)",
    "price מחיר 12.50 (שח) end",
    "vendor القائمة ABC فاتورة 42!",
    "ஸ்ரீ கொடுக்கப்பட்டுள்ளது",
    "a\u{301}e\u{308}fi\u{200d}fl\tx\u{200b}y\nשורה 2",
];

#[test]
fn every_cut_shapes_as_if_whole() {
    for text in TEXTS {
        let options = ShapeOptions::new(16.0);
        check(text, &[], &stack(), &options);
        check(text, &[], &kerning(), &options);
        let mut features = options.clone().feature(Tag::new(b"liga"), 0);
        features.language = Some("ur".to_owned());
        check(text, &[], &stack(), &features);
    }
}

/// Shaped together, paragraphs are as each on its own, whatever the ones
/// before left: other fonts, options, scripts, and runs of the same letters.
#[test]
fn paragraphs_shaped_together_are_as_each_alone() {
    let (stack, kerning) = (stack(), kerning());
    let sizes = [16.0, 9.0, 12.5, 30.0, 11.0, 16.0];
    let options = sizes.map(ShapeOptions::new);
    let mut text = TEXTS.join("\n");
    // Short runs, some of them again next to other text, and blank lines.
    text.push_str("\n\n\n}\n}\nأ\nأأ\n1\nא 1\na 1\n\n");
    let bidi = BidiParagraphs::new(&text, None);
    let whole = |i: usize| match i % 3 {
        0 => &kerning,
        _ => &stack,
    };
    for step in [3, 7, 40, 1000] {
        let mut cuts: Vec<usize> = (0..text.len())
            .step_by(step)
            .filter(|&i| text.is_char_boundary(i))
            .collect();
        cuts.push(text.len());
        let segments: Vec<Segment<'_>> = cuts
            .windows(2)
            .enumerate()
            // Some text is in none, as inline objects are.
            .filter(|(i, _)| step == 1000 || i % 11 != 10)
            .map(|(i, at)| Segment::new(at[0]..at[1], whole(i), &options[i % 6]))
            .collect();
        let all = ShapedParagraph::all(&text, &bidi, &segments).unwrap();
        assert_eq!(all.len(), bidi.paragraphs().count());
        for ((para, _), got) in bidi.paragraphs().zip(&all) {
            let own: Vec<Segment<'_>> = segments
                .iter()
                .map(|s| {
                    let cut = s.range.start.max(para.start)..s.range.end.min(para.end);
                    Segment::new(cut, s.stack, s.options)
                })
                .filter(|s| s.range.start < s.range.end)
                .collect();
            let want = shape_segments(&text, para.clone(), &bidi, &own).unwrap();
            assert_eq!(got.shaped(), &want, "{:?}", &text[para]);
        }
    }
    let none = ShapedParagraph::all("", &BidiParagraphs::new("", None), &[]);
    assert!(none.unwrap().is_empty());
    let no_fonts = [Segment::new(0..text.len(), &[], &options[0])];
    let error = ShapedParagraph::all(&text, &bidi, &no_fonts).unwrap_err();
    assert!(matches!(error, Error::NoFonts));
}

#[test]
fn a_piece_is_of_one_run() {
    let (stack, options) = (stack(), ShapeOptions::new(16.0));
    let count = |text: &str, line: Range<usize>| {
        let bidi = BidiParagraphs::new(text, None);
        let all = Segment::new(0..text.len(), &stack, &options);
        let whole = [all.clone()];
        let whole = ShapedParagraph::new(text, 0..text.len(), &bidi, &whole).unwrap();
        let mut pieces = ShapedPieces::new();
        let piece = whole.piece(text, &line, &bidi, &all, &mut pieces).unwrap();
        piece.map(|(level, glyphs)| (level, glyphs.len()))
    };
    // A part of a run in the first font, and in another.
    assert_eq!(count("two words", 4..9), Some((0, 5)));
    assert_eq!(count("אבג דהו", 7..13), Some((1, 3)));
    // Digits and marks take the script of the text before them; on a line of
    // their own they have none, and shape as such.
    assert_eq!(count("a 12", 2..4), Some((0, 2)));
    // Across two runs, past the text, inside a character, or of nothing.
    assert_eq!(count("two אבג", 0..10), None);
    assert_eq!(count("two", 0..4), None);
    assert_eq!(count("אבג", 1..4), None);
    assert_eq!(count("two", 1..1), None);
    // The space would have the first font, which has it too.
    assert_eq!(count("אבג דהו", 6..13), None);
    // Inside a grapheme cluster.
    assert_eq!(count("e\u{301}a", 1..4), None);
}

/// The advance of the first glyph of a piece, which is checked to be as on a
/// line.
fn advance<'a>(
    text: &str,
    line: Range<usize>,
    segment: &Segment<'a>,
    pieces: &mut ShapedPieces<'a>,
) -> f32 {
    let bidi = BidiParagraphs::new(text, None);
    let segments = [Segment::new(0..text.len(), segment.stack, segment.options)];
    let whole = ShapedParagraph::new(text, 0..text.len(), &bidi, &segments).unwrap();
    let piece = whole.piece(text, &line, &bidi, segment, pieces);
    let want = whole.line(text, line.clone(), &bidi, std::slice::from_ref(segment));
    let glyphs = piece.unwrap().unwrap().1.to_vec();
    assert_eq!(glyphs.len(), want.as_ref().unwrap().runs[0].glyphs.len());
    for (a, b) in glyphs.iter().zip(&want.unwrap().runs[0].glyphs) {
        assert_eq!(
            (a.id, a.cluster, a.x_advance),
            (b.id, b.cluster, b.x_advance)
        );
    }
    glyphs[0].x_advance
}

#[test]
fn pieces_are_kept_apart_by_font_options_and_what_is_around() {
    let (latin, arabic) = (kerning(), stack());
    let (small, big) = (ShapeOptions::new(10.0), ShapeOptions::new(20.0));
    let mut pieces = ShapedPieces::new();
    let v = |options| Segment::new(1..2, &latin, options);
    let first = advance("AV", 1..2, &v(&small), &mut pieces);
    assert_eq!(advance("AV", 1..2, &v(&small), &mut pieces), first);
    assert_eq!(advance("AV", 1..2, &v(&big), &mut pieces), 2.0 * first);
    // In another font, and the same letter joined on one side, the other, both.
    advance(
        "AV",
        1..2,
        &Segment::new(1..2, &arabic, &small),
        &mut pieces,
    );
    for text in ["بب", "ببب", "دبب", "دب", "بد"] {
        for i in 0..text.len() / 2 {
            let line = 2 * i..2 * i + 2;
            advance(
                text,
                line.clone(),
                &Segment::new(line, &arabic, &small),
                &mut pieces,
            );
        }
    }
}

#[test]
fn segments_shape_apart_in_lines_too() {
    check(
        "office office",
        &[2, 7, 9],
        &stack(),
        &ShapeOptions::new(9.0),
    );
    check("السلام عليكم", &[4, 13], &stack(), &ShapeOptions::new(9.0));
}

/// A font whose rules reach over 24 letters, and apply only where a line
/// starts or ends inside a ligature (`scripts/make-context-test-font.py`).
#[test]
fn a_rule_may_reach_any_distance_from_the_break() {
    let stack = [load("corpus/fonts/LongContext-Test.ttf")];
    let options = ShapeOptions::new(1000.0);
    let far = "b".repeat(24);
    let text = format!("b xa{far}b {far}bay b");
    let bidi = BidiParagraphs::new(&text, None);
    let segment = |r: Range<usize>| [Segment::new(r, &stack, &options)];
    let all = 0..text.len();
    let whole = ShapedParagraph::new(&text, all.clone(), &bidi, &segment(all)).unwrap();
    // The advance of the `a` at byte `at`: 500, or 700 and 800 by the rules.
    let a = |line: Range<usize>, at: usize| {
        let line = whole
            .line(&text, line.clone(), &bidi, &segment(line))
            .unwrap();
        let glyphs = &line.runs[0].glyphs;
        let glyph = glyphs.iter().find(|g| g.cluster as usize == at).unwrap();
        glyph.x_advance
    };
    let (first, last) = (3, text.len() - 4);
    assert_eq!(&text[first..first + 1], "a");
    assert_eq!(&text[last..last + 2], "ay");
    assert_eq!(a(first..text.len(), first), 700.0, "24 letters after it");
    assert_eq!(a(first..first + 24, first), 500.0, "23 on the line");
    assert_eq!(a(0..last + 1, last), 800.0, "24 letters before it");
    check(&text, &[], &stack, &options);
}

/// The fonts of the external corpus (`tsr corpus:fetch`): more scripts, and
/// longer rules.
#[test]
#[ignore = "needs corpus/external"]
fn external_fonts_shape_as_if_whole() {
    let noto = |n: &str| format!("corpus/external/noto/fonts/{n}/full/ttf/{n}-Regular.ttf");
    for (font, text) in [
        (noto("NotoSansDevanagari"), "क्षत्रिय र्कि श्रीमान् हिन्दी में लिखा"),
        (noto("NotoSansThai"), "ภาษาไทยน้ำใจที่นี่ กำลังทำ"),
        (noto("NotoSansArabic"), "بِسْمِ ٱللَّٰهِ ٱلرَّحْمَٰنِ لا إله"),
        (noto("NotoSans"), "To AV, fi ffl WAVE Ѓѓ 1⁄2 Ty"),
        (
            "corpus/external/source-sans/OTF/SourceSans3-Regular.otf".to_owned(),
            "To AV, fi ffl WAVE 1/2 3⁄4 Ty.",
        ),
        (
            "corpus/external/noto-cjk/Sans/SubsetOTF/JP/NotoSansJP-Regular.otf".to_owned(),
            "日本語、「かな」カナー。ABC AV",
        ),
    ] {
        let stack = [load(&font)];
        let options = ShapeOptions::new(1000.0);
        check(text, &[], &stack, &options);
        let more = [b"frac", b"dlig", b"palt", b"kern"]
            .into_iter()
            .fold(options, |o, tag| o.feature(Tag::new(tag), 1));
        check(text, &[], &stack, &more);
    }
}
