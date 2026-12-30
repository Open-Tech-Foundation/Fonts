//! Loading and inspecting the fonts in `corpus/fonts`.
//!
//! Expected values come from fontTools 4.69.1 (`TTFont` name, OS/2, hhea,
//! post, maxp, cmap and fvar tables) on the same files.

// clippy.toml lets `#[test]` functions panic; the helpers below are test code
// too, where a panic is a failed fixture.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use otf_fonts_core::{EmbeddingPermission, Error, Font, GlyphId, OutlineFormat, Style, Tag};

fn corpus(name: &str) -> Arc<[u8]> {
    let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .into()
}

fn noto_hebrew() -> Font {
    Font::from_bytes(corpus("NotoSansHebrew-Regular.ttf"), 0).unwrap()
}

fn cantarell() -> Font {
    Font::from_bytes(corpus("Cantarell-VF.otf"), 0).unwrap()
}

/// Builds a TrueType collection from single fonts: a `ttcf` header, then each
/// font with its table offsets moved to be relative to the start of the file.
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
        out.extend_from_slice(font);
        let num_tables = u16::from_be_bytes([font[4], font[5]]) as usize;
        for t in 0..num_tables {
            let at = base + 12 + 16 * t + 8;
            let offset = u32::from_be_bytes(out[at..at + 4].try_into().unwrap());
            out[at..at + 4].copy_from_slice(&(offset + base as u32).to_be_bytes());
        }
    }
    out
}

#[test]
fn truetype_info_matches_fonttools() {
    let info = noto_hebrew().info();
    assert_eq!(info.family.as_deref(), Some("Noto Sans Hebrew"));
    assert_eq!(info.subfamily.as_deref(), Some("Regular"));
    assert_eq!(info.full_name.as_deref(), Some("Noto Sans Hebrew Regular"));
    assert_eq!(
        info.postscript_name.as_deref(),
        Some("NotoSansHebrew-Regular")
    );
    assert_eq!(info.units_per_em, 1000);
    assert_eq!(info.glyph_count, 149);
    assert_eq!(info.weight, 400.0);
    assert_eq!(info.stretch, 1.0);
    assert_eq!(info.style, Style::Normal);
    assert_eq!(info.outline_format, OutlineFormat::TrueType);
    assert!(!info.is_monospace);
    assert!(info.axes.is_empty());
    assert_eq!(info.bounds, Some([-210, -239, 814, 820]));

    let embedding = info.embedding.unwrap();
    assert_eq!(embedding.fs_type, 0);
    assert_eq!(embedding.permission, EmbeddingPermission::Installable);
    assert!(embedding.allows_subset_embedding());
}

#[test]
fn cff2_variable_info_matches_fonttools() {
    let info = cantarell().info();
    assert_eq!(info.family.as_deref(), Some("Cantarell"));
    assert_eq!(info.subfamily.as_deref(), Some("Regular"));
    assert_eq!(info.postscript_name.as_deref(), Some("Cantarell-Regular"));
    assert_eq!(info.units_per_em, 1000);
    assert_eq!(info.glyph_count, 1322);
    assert_eq!(info.outline_format, OutlineFormat::Cff2);
    assert_eq!(
        info.bounds,
        Some([-346, -256, 1309, 1099]),
        "the default instance's"
    );
    assert_eq!(info.axes.len(), 1);
    let wght = info.axes[0];
    assert_eq!(wght.tag, Tag::new(b"wght"));
    assert_eq!((wght.min, wght.default, wght.max), (100.0, 400.0, 800.0));
    assert!(!wght.hidden);
}

#[test]
fn metrics_match_fonttools() {
    // hhea is used: neither font sets USE_TYPO_METRICS and hhea is non-zero.
    let m = noto_hebrew().metrics(1000.0).unwrap();
    assert_eq!(m.units_per_em, 1000);
    assert_eq!((m.ascent, m.descent, m.line_gap), (1068.0, -292.0, 0.0));
    assert_eq!(m.x_height, Some(536.0));
    assert_eq!(m.cap_height, Some(714.0));
    assert_eq!(m.italic_angle, 0.0);
    assert_eq!(m.line_height(), 1360.0);
    let underline = m.underline.unwrap();
    assert_eq!((underline.offset, underline.thickness), (-100.0, 50.0));
    let strikeout = m.strikeout.unwrap();
    assert_eq!((strikeout.offset, strikeout.thickness), (322.0, 50.0));

    let m = cantarell().metrics(1000.0).unwrap();
    assert_eq!((m.ascent, m.descent, m.line_gap), (983.0, -217.0, 0.0));
    assert_eq!(m.x_height, Some(482.0));
    assert_eq!(m.cap_height, Some(694.0));
}

#[test]
fn metrics_scale_with_size() {
    let m = noto_hebrew().metrics(16.0).unwrap();
    assert!((m.ascent - 1068.0 * 16.0 / 1000.0).abs() < 1e-4);
    assert!((m.descent - -292.0 * 16.0 / 1000.0).abs() < 1e-4);
}

#[test]
fn metrics_reject_invalid_sizes() {
    let font = noto_hebrew();
    for size in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(
            matches!(font.metrics(size), Err(Error::InvalidSize(_))),
            "{size}"
        );
    }
}

#[test]
fn cmap_matches_fonttools() {
    let font = noto_hebrew();
    assert_eq!(font.glyph_id('ש'), Some(GlyphId(96)));
    assert_eq!(font.glyph_id(' '), Some(GlyphId(106)));
    assert_eq!(font.glyph_id('A'), None);
    assert_eq!(font.chars().count(), 145);
    let chars: Vec<char> = font.chars().map(|(c, _)| c).collect();
    assert!(chars.windows(2).all(|w| w[0] < w[1]), "code point order");
    assert!(font.chars().all(|(c, g)| font.glyph_id(c) == Some(g)));

    let font = cantarell();
    assert_eq!(font.glyph_id('A'), Some(GlyphId(1)));
    assert_eq!(font.glyph_id('€'), Some(GlyphId(1119)));
    assert_eq!(font.chars().count(), 1223);
}

#[test]
fn single_font_has_one_index() {
    let data = corpus("NotoSansHebrew-Regular.ttf");
    assert_eq!(Font::count(&data).unwrap(), 1);
    assert_eq!(
        Font::from_bytes(data, 1).unwrap_err(),
        Error::InvalidIndex { index: 1, count: 1 }
    );
}

#[test]
fn collection_loads_each_font() {
    let hebrew = corpus("NotoSansHebrew-Regular.ttf");
    let cantarell = corpus("Cantarell-VF.otf");
    let ttc: Arc<[u8]> = build_ttc(&[&hebrew, &cantarell]).into();

    assert_eq!(Font::count(&ttc).unwrap(), 2);
    let first = Font::from_bytes(ttc.clone(), 0).unwrap();
    let second = Font::from_bytes(ttc.clone(), 1).unwrap();
    assert_eq!(first.index(), 0);
    assert_eq!(first.info().family.as_deref(), Some("Noto Sans Hebrew"));
    assert_eq!(second.info().family.as_deref(), Some("Cantarell"));
    assert_eq!(second.info().outline_format, OutlineFormat::Cff2);
    // The fonts share one buffer.
    assert!(std::ptr::eq(first.data(), second.data()));
    assert_eq!(
        Font::from_bytes(ttc, 2).unwrap_err(),
        Error::InvalidIndex { index: 2, count: 2 }
    );
}

#[test]
fn truncated_fonts_never_panic() {
    // Every prefix of a real font either loads or fails cleanly, and whatever
    // loads can be inspected.
    let data = corpus("NotoSansHebrew-Regular.ttf");
    for len in (0..data.len()).step_by(97) {
        let prefix: Arc<[u8]> = Arc::from(&data[..len]);
        if let Ok(font) = Font::from_bytes(prefix, 0) {
            let _ = font.info();
            let _ = font.metrics(12.0);
            let _ = font.chars().count();
            let _ = font.glyph_id('ש');
        }
    }
}

#[test]
fn errors_display() {
    assert_eq!(
        Error::InvalidIndex { index: 3, count: 2 }.to_string(),
        "font index 3 is out of range: the file holds 2"
    );
    assert_eq!(
        Error::MissingTable(Tag::new(b"head")).to_string(),
        "the font has no 'head' table"
    );
    assert_eq!(Error::InvalidSize(-1.0).to_string(), "invalid font size -1");
}

/// Rebuilds `font` keeping only the tables in `keep`, the way PDF producers
/// strip embedded subsets.
fn strip_to(font: &[u8], keep: &[&[u8; 4]]) -> Vec<u8> {
    let num_tables = u16::from_be_bytes([font[4], font[5]]) as usize;
    let tables: Vec<(&[u8], &[u8])> = (0..num_tables)
        .map(|t| {
            let rec = &font[12 + 16 * t..28 + 16 * t];
            let offset = u32::from_be_bytes(rec[8..12].try_into().unwrap()) as usize;
            let len = u32::from_be_bytes(rec[12..16].try_into().unwrap()) as usize;
            (&rec[..4], &font[offset..offset + len])
        })
        .filter(|(tag, _)| keep.iter().any(|k| k.as_slice() == *tag))
        .collect();
    let mut out = font[..4].to_vec();
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0; 6]); // searchRange etc.: unused by readers
    let mut offset = 12 + 16 * tables.len();
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&[0; 4]); // checksum: not verified
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += data.len().next_multiple_of(4);
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

#[test]
fn stripped_font_with_only_cmap_still_maps() {
    // PDF text extraction reads the cmap of embedded subsets, which often
    // lack `head`, `maxp`, `name` and `OS/2`.
    let full = noto_hebrew();
    let stripped = Font::from_bytes(
        strip_to(&corpus("NotoSansHebrew-Regular.ttf"), &[b"cmap"]).into(),
        0,
    )
    .unwrap();
    assert!(full.chars().eq(stripped.chars()));
    assert_eq!(stripped.glyph_id('ש'), Some(GlyphId(96)));

    let info = stripped.info();
    assert_eq!(info.family, None);
    assert_eq!(info.embedding, None);
    assert_eq!(
        stripped.metrics(12.0).unwrap_err(),
        Error::MissingTable(Tag::new(b"head"))
    );
}

#[test]
fn stripped_font_with_head_has_metrics() {
    let data = strip_to(
        &corpus("NotoSansHebrew-Regular.ttf"),
        &[b"cmap", b"head", b"hhea", b"maxp"],
    );
    let font = Font::from_bytes(data.into(), 0).unwrap();
    let m = font.metrics(1000.0).unwrap();
    assert_eq!((m.ascent, m.descent), (1068.0, -292.0));
    assert_eq!(m.x_height, None, "no OS/2");
    assert_eq!(font.info().glyph_count, 149);
    assert_eq!(font.info().bounds, Some([-210, -239, 814, 820]));
}

#[test]
fn stripped_font_without_head_has_no_bounds() {
    let data = strip_to(&corpus("NotoSansHebrew-Regular.ttf"), &[b"cmap", b"maxp"]);
    let font = Font::from_bytes(data.into(), 0).unwrap();
    assert_eq!(font.info().bounds, None);
}

/// Fingerprints of fixed files. These pin the algorithm (64-bit FNV-1a over
/// the whole file): if one changes, the algorithm changed, which needs a
/// minor version bump and a changelog entry, since saved scenes store it.
#[test]
fn fingerprint_test_vectors() {
    assert_eq!(noto_hebrew().fingerprint(), 0xf3f4_cfb9_7f5a_71e9);
    assert_eq!(cantarell().fingerprint(), 0x5408_4b03_1f0b_39a8);
    let empty: Arc<[u8]> = Arc::from(&[0u8, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][..]);
    assert_eq!(
        Font::from_bytes(empty, 0).unwrap().fingerprint(),
        0x23ae_4ee1_fbe6_228a
    );
}

#[test]
fn fingerprint_follows_the_bytes() {
    // The same bytes loaded twice, into separate buffers, agree.
    let once = Font::from_bytes(corpus("NotoSansHebrew-Regular.ttf"), 0).unwrap();
    let twice = Font::from_bytes(corpus("NotoSansHebrew-Regular.ttf"), 0).unwrap();
    assert!(!std::ptr::eq(once.data(), twice.data()));
    assert_eq!(once.fingerprint(), twice.fingerprint());
    // Asking again gives the same value.
    assert_eq!(once.fingerprint(), once.fingerprint());

    // Different files differ, including a one-byte change.
    let names = [
        "NotoSansHebrew-Regular.ttf",
        "NotoSansArabic-Regular.ttf",
        "NotoSansTamil-Regular.ttf",
        "Cantarell-VF.otf",
        "NotoSansVF-Subset.ttf",
        "NotoSansJP-Subset.otf",
    ];
    let mut prints: Vec<u64> = names
        .iter()
        .map(|n| Font::from_bytes(corpus(n), 0).unwrap().fingerprint())
        .collect();
    let mut edited = corpus("NotoSansHebrew-Regular.ttf").to_vec();
    *edited.last_mut().unwrap() ^= 1;
    prints.push(Font::from_bytes(edited.into(), 0).unwrap().fingerprint());
    let count = prints.len();
    prints.sort_unstable();
    prints.dedup();
    assert_eq!(prints.len(), count);
}

/// The fingerprint covers the whole file, so every font of a collection
/// has the file's fingerprint, not its own font's.
#[test]
fn collection_fonts_have_the_file_fingerprint() {
    let hebrew = corpus("NotoSansHebrew-Regular.ttf");
    let cantarell_bytes = corpus("Cantarell-VF.otf");
    let ttc: Arc<[u8]> = build_ttc(&[&hebrew, &cantarell_bytes]).into();
    let first = Font::from_bytes(ttc.clone(), 0).unwrap();
    let second = Font::from_bytes(ttc, 1).unwrap();
    assert_eq!(first.fingerprint(), second.fingerprint());
    assert_ne!(first.fingerprint(), noto_hebrew().fingerprint());
    assert_ne!(first.fingerprint(), cantarell().fingerprint());
}
