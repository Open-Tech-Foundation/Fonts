//! Lines taken from a paragraph shaped once are the lines shaped whole.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::ops::Range;

use otf_fonts_core::{Font, Tag, Variations};
use otf_fonts_shape::{
    BidiParagraphs, Segment, ShapeOptions, ShapedParagraph, ShapedText, Shaper, shape_segments,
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
        let places: Vec<usize> = (para.start..=para.end)
            .filter(|&i| text.is_char_boundary(i))
            .collect();
        for (i, &a) in places.iter().enumerate() {
            for &b in &places[i + 1..] {
                let line = whole.line(text, a..b, &bidi, &segments(&(a..b))).unwrap();
                let want = shape_segments(text, a..b, &bidi, &segments(&(a..b))).unwrap();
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
