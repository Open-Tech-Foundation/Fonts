//! Font matching: the CSS Fonts 4 golden table (`tests/golden/matching.txt`)
//! and collections of the fonts in `corpus/fonts`.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use otf_fonts_core::{
    Collection, Descriptors, Error, FaceId, Font, FontData, FontSource, Generic, Query, Style, Tag,
};

fn bytes(name: &str) -> Arc<[u8]> {
    let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .into()
}

fn font(name: &str) -> Font {
    Font::from_bytes(bytes(name), 0).unwrap()
}

fn range(text: &str) -> (f32, f32) {
    match text.split_once('-').filter(|(a, _)| !a.is_empty()) {
        Some((a, b)) => (a.parse().unwrap(), b.parse().unwrap()),
        None => {
            let v = text.parse().unwrap();
            (v, v)
        }
    }
}

fn style(text: &str) -> Style {
    match text.split_once(':') {
        None if text == "normal" => Style::Normal,
        None if text == "italic" => Style::Italic,
        None if text == "oblique" => Style::Oblique { angle: None },
        Some(("oblique", a)) if !a.contains("..") => Style::Oblique {
            angle: Some(a.parse().unwrap()),
        },
        _ => panic!("bad style {text}"),
    }
}

fn descriptors(weight: &str, width: &str, style_text: &str) -> Descriptors {
    let (w0, w1) = range(weight);
    let (d0, d1) = range(width);
    let base = Descriptors::new(w0, d0, Style::Normal)
        .weight_range(w0, w1)
        .width_range(d0, d1);
    let span = |s: &str| {
        let (a, b) = s.split_once("..").unwrap();
        (a.parse::<f32>().unwrap(), b.parse::<f32>().unwrap())
    };
    match style_text.split_once(':') {
        Some(("oblique", r)) if r.contains("..") => base.oblique_range(Some(span(r))),
        Some(("ital", r)) => {
            let (a, b) = span(r);
            let upright = (a <= 0.0).then_some((0.0, 0.0));
            base.oblique_range(upright).italic_range(Some((a, b)))
        }
        _ => {
            let s = style(style_text);
            let d = Descriptors::new(w0, d0, s);
            base.oblique_range(d.oblique).italic_range(d.italic)
        }
    }
}

#[test]
fn css_fonts_4_golden_table() {
    let text = include_str!("golden/matching.txt");
    let filler = font("NotoSansHebrew-Regular.ttf");
    let mut families: HashMap<String, (Collection, Vec<String>)> = HashMap::new();
    let mut checked = 0;
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("faces ") {
            let (name, faces) = rest.split_once(':').unwrap();
            let mut collection = Collection::new();
            let mut labels = Vec::new();
            for face in faces.split(';') {
                let parts: Vec<&str> = face.split_whitespace().collect();
                let [label, weight, width, style_text] = parts[..] else {
                    panic!("line {}: bad face {face:?}", n + 1);
                };
                let d = descriptors(weight, width, style_text);
                collection.add_as(filler.clone(), name, d);
                labels.push(label.to_owned());
            }
            families.insert(name.to_owned(), (collection, labels));
            continue;
        }
        let (query, want) = line.split_once("=>").unwrap();
        let parts: Vec<&str> = query.split_whitespace().collect();
        let [name, weight, width, style_text] = parts[..] else {
            panic!("line {}: bad query {line:?}", n + 1);
        };
        let (collection, labels) = &families[name];
        let q = Query::family(name)
            .weight(weight.parse().unwrap())
            .width(width.parse().unwrap())
            .style(style(style_text));
        let got = collection.match_font(&q).unwrap().face;
        assert_eq!(
            labels[got.0],
            want.trim(),
            "line {}: {}",
            n + 1,
            query.trim()
        );
        checked += 1;
    }
    assert!(checked >= 60, "only {checked} expectations");
}

fn corpus() -> Collection {
    let mut c = Collection::new();
    for name in [
        "Cantarell-VF.otf",
        "NotoSansHebrew-Regular.ttf",
        "NotoSansTamil-Regular.ttf",
        "NotoSansArabic-Regular.ttf",
    ] {
        c.add(font(name));
    }
    c
}

#[test]
fn families_match_by_any_name_in_any_case() {
    let c = corpus();
    for name in ["Noto Sans Tamil", "noto sans tamil", "NOTO SANS TAMIL  "] {
        let m = c.match_font(&Query::family(name)).unwrap();
        assert_eq!(m.face, FaceId(2), "{name}");
    }
    assert!(c.has_family("Cantarell"));
    assert!(c.match_font(&Query::family("Helvetica")).is_none());
    // The first listed family that exists wins.
    let q = Query::family("Helvetica").or_family("Noto Sans Hebrew");
    assert_eq!(c.match_font(&q).unwrap().face, FaceId(1));
}

#[test]
fn variable_fonts_get_the_requested_values() {
    let c = corpus();
    // Cantarell's wght axis runs 100–800.
    let m = c
        .match_font(&Query::family("Cantarell").weight(650.0))
        .unwrap();
    assert_eq!(m.variations.settings(), [(Tag::new(b"wght"), 650.0)]);
    let m = c
        .match_font(&Query::family("Cantarell").weight(950.0))
        .unwrap();
    assert_eq!(m.variations.settings(), [(Tag::new(b"wght"), 800.0)]);
    // A static font needs no variations.
    let m = c
        .match_font(&Query::family("Noto Sans Tamil").weight(700.0))
        .unwrap();
    assert!(m.variations.settings().is_empty());
}

#[test]
fn generic_families_use_the_first_present_family() {
    let mut c = corpus();
    assert!(c.match_font(&Query::generic(Generic::SansSerif)).is_none());
    c.set_generic(
        Generic::SansSerif,
        &["Helvetica", "Cantarell", "Noto Sans Tamil"],
    );
    let m = c.match_font(&Query::generic(Generic::SansSerif)).unwrap();
    assert_eq!(m.face, FaceId(0));
    assert_eq!(c.generic(Generic::SansSerif).len(), 3);
}

#[test]
fn characters_fall_back_to_a_covering_font() {
    let c = corpus();
    let q = Query::family("Cantarell");
    assert_eq!(c.match_char(&q, 'A').unwrap().face, FaceId(0));
    assert_eq!(c.match_char(&q, 'வ').unwrap().face, FaceId(2));
    assert_eq!(c.match_char(&q, 'م').unwrap().face, FaceId(3));
    assert_eq!(c.match_char(&q, 'ש').unwrap().face, FaceId(1));
    assert!(c.match_char(&q, '日').is_none());
    // An unknown family still falls back.
    let q = Query::family("Nope");
    assert_eq!(c.match_char(&q, 'வ').unwrap().face, FaceId(2));
}

#[test]
fn stacks_cover_the_text() {
    let c = corpus();
    let q = Query::family("Cantarell");
    let stack = c.stack(&q, "Invoice 1042 — வணக்கம் مرحبا 日本");
    let faces: Vec<usize> = stack.iter().map(|m| m.face.0).collect();
    // Cantarell first, then Tamil and Arabic in order of appearance; the
    // em dash is in Cantarell; nothing covers 日本.
    assert_eq!(faces, [0, 2, 3]);
    assert!(c.stack(&q, "").len() == 1);
    assert!(Collection::new().stack(&q, "abc").is_empty());
}

#[test]
fn collections_of_files_add_every_face() {
    let mut c = Collection::new();
    let ids = c.add_data(bytes("NotoSansTamil-Regular.ttf")).unwrap();
    assert_eq!(ids, [FaceId(0)]);
    assert_eq!(
        c.add_data(Arc::from(&b"not a font"[..])),
        Err(Error::NotAFont)
    );
    assert_eq!(c.len(), 1);
    assert!(!c.is_empty());
    assert_eq!(c.faces().count(), 1);
    assert!(
        c.info(FaceId(0))
            .unwrap()
            .family_names
            .contains(&"Noto Sans Tamil".to_owned())
    );
    assert!(c.info(FaceId(9)).is_none());
}

/// A source that counts loads and can be made to fail.
#[derive(Debug)]
struct Counting {
    data: Option<Arc<[u8]>>,
    loads: Mutex<usize>,
}

impl FontSource for Counting {
    fn load(&self) -> Result<FontData, Error> {
        *self.loads.lock().unwrap() += 1;
        self.data
            .clone()
            .map(FontData::from)
            .ok_or_else(|| Error::Unavailable("gone".into()))
    }
}

#[test]
fn deferred_faces_load_once_and_failures_are_passed_over() {
    let tamil = font("NotoSansTamil-Regular.ttf");
    let good = Arc::new(Counting {
        data: Some(bytes("NotoSansTamil-Regular.ttf")),
        loads: Mutex::new(0),
    });
    let gone = Arc::new(Counting {
        data: None,
        loads: Mutex::new(0),
    });
    let mut c = Collection::new();
    // The failing face comes first and matches equally well.
    c.add_deferred(&tamil, gone.clone(), 0);
    c.add_deferred(&tamil, good.clone(), 0);
    assert_eq!(
        *good.loads.lock().unwrap(),
        0,
        "nothing loads until matched"
    );
    let q = Query::family("Noto Sans Tamil");
    for _ in 0..3 {
        let m = c.match_font(&q).unwrap();
        assert_eq!(m.face, FaceId(1));
        assert_eq!(m.font.glyph_id('வ'), tamil.glyph_id('வ'));
    }
    assert_eq!(*good.loads.lock().unwrap(), 1);
    assert_eq!(
        *gone.loads.lock().unwrap(),
        1,
        "a failed load is not retried"
    );
    // Clones share loaded faces.
    let copy = c.clone();
    copy.match_font(&q).unwrap();
    assert_eq!(*good.loads.lock().unwrap(), 1);
}

#[test]
fn collections_are_send_and_sync() {
    fn check<T: Send + Sync>() {}
    check::<Collection>();
    check::<Query>();
}
