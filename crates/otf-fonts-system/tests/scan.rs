//! Scanning font directories: a tree built from `corpus/fonts` in a scratch
//! directory, an empty "container", and the machine running the tests.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use otf_fonts_core::{Collection, Generic, Query};
use otf_fonts_system::{ScanOptions, add_fonts_in, add_system_fonts, font_dirs};

fn corpus(name: &str) -> Vec<u8> {
    let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(path).unwrap()
}

/// A fresh scratch directory for one test, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("otf-fonts-system-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, rel: &str, data: &[u8]) -> PathBuf {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, data).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A two-font collection file: a `ttcf` header and each font with its table
/// offsets made relative to the start of the file.
fn build_ttc(fonts: &[&[u8]]) -> Vec<u8> {
    let header_len = 12 + 4 * fonts.len();
    let mut out = Vec::new();
    out.extend_from_slice(b"ttcf");
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&(fonts.len() as u32).to_be_bytes());
    out.resize(header_len, 0);
    for (i, font) in fonts.iter().enumerate() {
        while out.len() % 4 != 0 {
            out.push(0);
        }
        let base = out.len();
        out[12 + 4 * i..16 + 4 * i].copy_from_slice(&(base as u32).to_be_bytes());
        let mut copy = font.to_vec();
        let num_tables = u16::from_be_bytes([copy[4], copy[5]]) as usize;
        for t in 0..num_tables {
            let r = 12 + 16 * t + 8;
            let offset = u32::from_be_bytes(copy[r..r + 4].try_into().unwrap());
            copy[r..r + 4].copy_from_slice(&(offset + base as u32).to_be_bytes());
        }
        out.extend_from_slice(&copy);
    }
    out
}

fn scan(dir: &Path) -> (Collection, otf_fonts_system::Report) {
    let mut c = Collection::new();
    let report = add_fonts_in(&mut c, &ScanOptions::dirs([dir.to_owned()]));
    (c, report)
}

#[test]
fn a_font_tree_is_found_in_order_and_junk_is_reported() {
    let s = Scratch::new("tree");
    s.write(
        "b/NotoSansTamil-Regular.ttf",
        &corpus("NotoSansTamil-Regular.ttf"),
    );
    s.write("a/deep/er/Cantarell-VF.OTF", &corpus("Cantarell-VF.otf"));
    let hebrew = corpus("NotoSansHebrew-Regular.ttf");
    let arabic = corpus("NotoSansArabic-Regular.ttf");
    s.write("c/pair.ttc", &build_ttc(&[&hebrew, &arabic]));
    s.write("c/readme.txt", b"not a font, not a font extension");
    let junk = s.write("c/junk.ttf", b"this is not a font at all");
    let short = s.write("c/short.ttf", &hebrew[..100]);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&s.0, s.0.join("a/loop")).unwrap();

    let (c, report) = scan(&s.0);
    assert_eq!(report.files, 5, "{report:?}");
    assert_eq!(report.faces, 4);
    assert!(!report.truncated);
    let skipped: Vec<&PathBuf> = report.skipped.iter().map(|(p, _)| p).collect();
    assert_eq!(skipped, [&junk, &short]);
    // Directory order, then name order: a/, b/, c/ (both faces of the ttc).
    let families: Vec<&str> = c
        .faces()
        .map(|(_, info)| info.family.as_deref().unwrap())
        .collect();
    assert_eq!(
        families,
        [
            "Cantarell",
            "Noto Sans Tamil",
            "Noto Sans Hebrew",
            "Noto Sans Arabic"
        ]
    );
    // Faces load when matched, from the collection file too.
    let m = c.match_font(&Query::family("Noto Sans Arabic")).unwrap();
    assert!(m.font.glyph_id('م').is_some());
    assert_eq!(m.font.index(), 1);
    let m = c.match_char(&Query::family("Cantarell"), 'வ').unwrap();
    assert!(m.font.glyph_id('வ').is_some());
}

#[test]
fn limits_bound_the_scan() {
    let s = Scratch::new("limits");
    let tamil = corpus("NotoSansTamil-Regular.ttf");
    for i in 0..5 {
        s.write(&format!("f{i}.ttf"), &tamil);
    }
    s.write("1/2/3/deep.ttf", &tamil);
    let mut options = ScanOptions::dirs([s.0.clone()]);
    options.max_files = 3;
    let mut c = Collection::new();
    let report = add_fonts_in(&mut c, &options);
    assert!(report.truncated);
    assert_eq!((report.files, c.len()), (3, 3));

    let mut options = ScanOptions::dirs([s.0.clone()]);
    options.max_depth = 2;
    let report = add_fonts_in(&mut Collection::new(), &options);
    assert_eq!(report.files, 5, "1/2/3 is below the depth limit");

    let mut options = ScanOptions::dirs([s.0.clone()]);
    options.max_file_size = 1000;
    let report = add_fonts_in(&mut Collection::new(), &options);
    assert_eq!((report.faces, report.skipped.len()), (0, 6));
}

#[test]
fn a_font_removed_after_the_scan_is_passed_over() {
    let s = Scratch::new("removed");
    let first = s.write("a.ttf", &corpus("NotoSansTamil-Regular.ttf"));
    s.write("b.ttf", &corpus("NotoSansTamil-Regular.ttf"));
    let (c, _) = scan(&s.0);
    std::fs::remove_file(first).unwrap();
    let m = c.match_font(&Query::family("Noto Sans Tamil")).unwrap();
    assert_eq!(m.face.0, 1, "the second copy");
}

#[test]
fn missing_and_empty_directories_add_nothing() {
    let s = Scratch::new("empty");
    let (c, report) = scan(&s.0);
    assert!(c.is_empty());
    assert_eq!(report, otf_fonts_system::Report::default());
    let (c, report) = scan(&s.0.join("does-not-exist"));
    assert!(c.is_empty() && report.files == 0);
}

#[cfg(feature = "bundled-fallback")]
#[test]
fn an_empty_container_still_has_text_fonts() {
    // What add_system_fonts does, over no directories.
    let mut c = Collection::new();
    add_fonts_in(&mut c, &ScanOptions::dirs([]));
    otf_fonts_system::set_generic_families(&mut c);
    assert!(c.is_empty());
    otf_fonts_bundled::add_to(&mut c);
    for generic in [
        Generic::SansSerif,
        Generic::Serif,
        Generic::Monospace,
        Generic::SystemUi,
    ] {
        let m = c.match_font(&Query::generic(generic)).unwrap();
        assert!(m.font.glyph_id('A').is_some(), "{generic:?}");
    }
    // Noto Sans for the text (Devanagari included), a symbol font for ✓
    // and one for →; Tamil is not bundled, so no face covers it.
    let q = Query::generic(Generic::SansSerif);
    let stack = c.stack(&q, "Invoice 1042 ₹1,250 ✓ → नमस्ते வணக்கம்");
    let families: Vec<_> = stack
        .iter()
        .map(|m| c.info(m.face).unwrap().family.clone().unwrap())
        .collect();
    assert_eq!(
        families,
        ["Noto Sans", "Noto Sans Symbols 2", "Noto Sans Math"]
    );
    assert!(c.match_char(&q, 'வ').is_none());
}

#[test]
fn this_machine() {
    let mut c = Collection::new();
    let report = add_system_fonts(&mut c);
    eprintln!(
        "{} faces from {} files ({} skipped, {} bundled) in {:?}",
        report.faces,
        report.files,
        report.skipped.len(),
        report.bundled,
        font_dirs()
    );
    assert_eq!(c.len(), report.faces + report.bundled);
    // CI declares what the machine has: runners for Linux, macOS and
    // Windows come with fonts; the empty-container job has none.
    match std::env::var("OTF_FONTS_EXPECT").as_deref() {
        Ok("system") => {
            assert!(report.faces > 0, "no system fonts in {:?}", font_dirs());
            for generic in [Generic::SansSerif, Generic::Serif, Generic::Monospace] {
                let m = c.match_font(&Query::generic(generic));
                assert!(m.is_some(), "{generic:?}");
            }
        }
        Ok("none") => {
            assert_eq!(report.faces, 0, "fonts found in {:?}", font_dirs());
            if cfg!(feature = "bundled-fallback") {
                let m = c.match_font(&Query::generic(Generic::SansSerif)).unwrap();
                assert_eq!(c.info(m.face).unwrap().family.as_deref(), Some("Noto Sans"));
            }
        }
        _ => {}
    }
}
