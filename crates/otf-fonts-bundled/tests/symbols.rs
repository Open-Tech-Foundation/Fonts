//! The bundled fonts draw every symbol `symbols.txt` promises, the symbol
//! subsets hold nothing else, and fallback finds them for mixed text.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeSet;
use std::sync::Arc;

use otf_fonts_bundled::FONTS;
use otf_fonts_core::{Collection, Font, Generic, Query, Variations};
use otf_fonts_shape::{ShapeOptions, Shaper, shape_text};

const LIST: &str = include_str!("../symbols.txt");

/// Each listed character with the family it must come from: the source
/// column of a `U+` line, or Noto Sans for a `NotoSans:` line.
fn listed() -> Vec<(char, &'static str)> {
    let mut out = Vec::new();
    for line in LIST.lines() {
        if let Some(rest) = line.strip_prefix("NotoSans:") {
            out.extend(rest.split_whitespace().map(|c| {
                let mut chars = c.chars();
                let ch = chars.next().unwrap();
                assert!(chars.next().is_none(), "{c:?} is not one character");
                (ch, "Noto Sans")
            }));
        } else if line.starts_with("U+") {
            let fields: Vec<&str> = line.split('\t').collect();
            let code = u32::from_str_radix(&fields[0][2..], 16).unwrap();
            let ch = char::from_u32(code).unwrap();
            assert_eq!(fields[1], ch.to_string(), "{line}");
            let family = match fields[3] {
                "Symbols2" => "Noto Sans Symbols 2",
                "Math" => "Noto Sans Math",
                "Symbols" => "Noto Sans Symbols",
                other => panic!("unknown source {other} in {line}"),
            };
            out.push((ch, family));
        }
    }
    out
}

fn font(family: &str) -> Font {
    let f = FONTS.iter().find(|f| f.family == family).unwrap();
    Font::from_bytes(Arc::from(f.data), 0).unwrap()
}

#[test]
fn every_listed_symbol_draws_from_its_font() {
    let listed = listed();
    // 235 symbols copied from the symbol fonts, and the Noto Sans section.
    assert_eq!(
        listed.iter().filter(|(_, f)| *f != "Noto Sans").count(),
        235
    );
    assert!(listed.iter().any(|&(c, f)| c == '₹' && f == "Noto Sans"));
    for (ch, family) in listed {
        let font = font(family);
        let glyph = font
            .glyph_id(ch)
            .unwrap_or_else(|| panic!("{ch} (U+{:04X}) not in {family}", u32::from(ch)));
        let path = font
            .instance(16.0, &Variations::new())
            .unwrap()
            .path(glyph)
            .unwrap();
        assert!(!path.commands.is_empty(), "{ch} draws nothing in {family}");
    }
}

#[test]
fn symbol_subsets_hold_only_listed_symbols_noto_sans_lacks() {
    let listed = listed();
    let sans: BTreeSet<char> = font("Noto Sans").chars().map(|(c, _)| c).collect();
    for f in &FONTS[1..] {
        let want: BTreeSet<char> = listed
            .iter()
            .filter(|(_, family)| *family == f.family)
            .map(|&(c, _)| c)
            .collect();
        let has: BTreeSet<char> = font(f.family).chars().map(|(c, _)| c).collect();
        assert_eq!(has, want, "{}", f.family);
        assert!(has.is_disjoint(&sans), "{} repeats Noto Sans", f.family);
    }
}

#[test]
fn fallback_shapes_mixed_text_with_symbols() {
    let mut c = Collection::new();
    otf_fonts_bundled::add_to(&mut c);
    c.set_generic(Generic::SansSerif, &["Noto Sans"]);
    let query = Query::generic(Generic::SansSerif);
    // Noto Sans also covers Devanagari, with its shaping rules.
    let text = "Paid ₹1,250 ✓ — due ≤ 30 days → ⚠ ① ★ ⌘K ☐ ● नमस्ते क्षत्रिय";

    let stack = c.stack(&query, text);
    let families: Vec<_> = stack
        .iter()
        .map(|m| c.info(m.face).unwrap().family.clone().unwrap())
        .collect();
    assert_eq!(
        families,
        [
            "Noto Sans",
            "Noto Sans Symbols 2",
            "Noto Sans Math",
            "Noto Sans Symbols"
        ]
    );
    let shapers: Vec<Shaper> = stack
        .iter()
        .map(|m| Shaper::new(&m.font, &m.variations).unwrap())
        .collect();
    let shaped = shape_text(&shapers, text, &ShapeOptions::new(16.0)).unwrap();
    assert!(shaped.missing.is_empty(), "missing {:?}", shaped.missing);
    for run in &shaped.runs {
        assert!(run.glyphs.iter().all(|g| g.id.0 != 0), "notdef in {run:?}");
    }
}

#[test]
fn bundled_scripts_are_latin_greek_cyrillic_and_devanagari() {
    let mut c = Collection::new();
    otf_fonts_bundled::add_to(&mut c);
    let sans = Query::family("Noto Sans");
    let family = |ch| {
        c.match_char(&sans, ch)
            .map(|m| c.info(m.face).unwrap().family.clone().unwrap())
    };
    for ch in ['A', 'é', 'Ω', 'Ж', 'क', 'ॐ', '१'] {
        assert_eq!(family(ch).as_deref(), Some("Noto Sans"), "{ch}");
    }
    // Tamil, Arabic, Hebrew, Thai and CJK come from system fonts or fonts
    // the caller adds; the bundle leaves them uncovered.
    for ch in ['வ', 'ب', 'ש', 'ส', '日', '한'] {
        assert_eq!(family(ch), None, "{ch}");
    }
}
