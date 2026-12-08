//! Subsetting the fonts in `corpus/fonts`, checked by reading the result back
//! with `otf-fonts-core`. `scripts/check-subset.py` checks the same against
//! OTS, fontTools and hb-subset on a larger corpus.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use otf_fonts_core::{Font, GlyphId, OutlineFormat, Variations};
use otf_fonts_subset::{Error, GlyphSet, Subset, SubsetOptions, subset};

const FONTS: [&str; 4] = [
    "NotoSansTamil-Regular.ttf",
    "NotoSansArabic-Regular.ttf",
    "NotoSansHebrew-Regular.ttf",
    "Cantarell-VF.otf",
];

fn bytes(name: &str) -> Vec<u8> {
    let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn font(name: &str) -> Font {
    Font::from_bytes(bytes(name).into(), 0).unwrap()
}

/// Every glyph of the subset draws as its original and has its advance.
fn assert_same_glyphs(original: &Font, result: &Subset) {
    let sub = Font::from_bytes(result.data.clone().into(), 0).unwrap();
    let upem = f32::from(result.units_per_em);
    let a = original.instance(upem, &Variations::new()).unwrap();
    let b = sub.instance(upem, &Variations::new()).unwrap();
    for &(old, new) in result.glyph_map() {
        if old.0 == 0 {
            continue; // .notdef keeps its outline only when asked for
        }
        assert_eq!(a.path(old).unwrap(), b.path(new).unwrap(), "glyph {old:?}");
        assert_eq!(a.advance(old), b.advance(new));
        assert_eq!(Some(result.widths()[new.0 as usize]), a.advance(old));
    }
    assert_eq!(sub.info().glyph_count, result.glyph_count());
    assert_eq!(sub.info().outline_format, result.outline_format);
}

#[test]
fn subsets_draw_the_same_glyphs() {
    let text = "Invoice 1042 வணக்கம் مرحبا שלום";
    for name in FONTS {
        let original = font(name);
        let glyphs = GlyphSet::from_text(&original, text);
        assert!(!glyphs.is_empty(), "{name}");
        for options in [
            SubsetOptions::new(),
            SubsetOptions::new().hinting(false),
            SubsetOptions::new().layout(true),
            SubsetOptions::new().desubroutinize(true),
        ] {
            let result = subset(&original, &glyphs, &options).unwrap();
            assert!(
                result.data.len() < bytes(name).len() / 4,
                "{name} barely shrank"
            );
            for (glyph, _) in glyphs.iter() {
                assert!(
                    result.new_glyph(glyph).is_some(),
                    "{name}: {glyph:?} dropped"
                );
            }
            assert_same_glyphs(&original, &result);
        }
    }
}

#[test]
fn every_glyph_survives_a_full_subset() {
    for name in FONTS {
        let original = font(name);
        let all: GlyphSet = (0..original.info().glyph_count).map(GlyphId).collect();
        let result = subset(&original, &all, &SubsetOptions::new()).unwrap();
        assert_eq!(result.glyph_count(), original.info().glyph_count, "{name}");
        assert_same_glyphs(&original, &result);
    }
}

#[test]
fn notdef_is_kept_and_new_ids_are_dense() {
    let original = font("NotoSansTamil-Regular.ttf");
    let result = subset(&original, &GlyphSet::new(), &SubsetOptions::new()).unwrap();
    assert_eq!(result.glyph_map(), [(GlyphId(0), GlyphId(0))]);
    assert_eq!(result.glyph_count(), 1);
    assert_eq!(result.to_unicode().count(), 0);

    let glyphs = GlyphSet::from_text(&original, "தமிழ்");
    let result = subset(&original, &glyphs, &SubsetOptions::new()).unwrap();
    let new: Vec<u32> = result.glyph_map().iter().map(|m| m.1.0).collect();
    let mut sorted = new.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (0..new.len() as u32).collect::<Vec<_>>());
    // Original order is kept: new IDs rise with old ones.
    assert_eq!(new, sorted);
}

#[test]
fn notdef_outline_only_when_asked_for() {
    let original = font("NotoSansHebrew-Regular.ttf");
    let upem = f32::from(original.info().units_per_em);
    let empty = |result: &Subset| {
        let sub = Font::from_bytes(result.data.clone().into(), 0).unwrap();
        let path = sub.instance(upem, &Variations::new()).unwrap();
        path.path(GlyphId(0)).unwrap().commands.is_empty()
    };
    let without = subset(&original, &GlyphSet::new(), &SubsetOptions::new()).unwrap();
    assert!(empty(&without));
    let with: GlyphSet = [GlyphId(0)].into_iter().collect();
    let with = subset(&original, &with, &SubsetOptions::new()).unwrap();
    assert!(!empty(&with));
    assert_same_glyphs(&original, &with);
}

#[test]
fn retain_gids_keeps_ids_and_leaves_gaps_empty() {
    let original = font("NotoSansArabic-Regular.ttf");
    let glyphs = GlyphSet::from_text(&original, "مرحبا");
    let result = subset(&original, &glyphs, &SubsetOptions::new().retain_gids(true)).unwrap();
    assert!(result.glyph_map().iter().all(|(old, new)| old == new));
    let highest = result.glyph_map().last().unwrap().0.0;
    assert_eq!(result.glyph_count(), highest + 1);
    let kept: Vec<u32> = result.glyph_map().iter().map(|m| m.0.0).collect();
    for (gid, width) in result.widths().iter().enumerate() {
        if !kept.contains(&(gid as u32)) {
            assert_eq!(*width, 0.0, "slot {gid}");
        }
    }
    assert_same_glyphs(&original, &result);
}

#[test]
fn cid_keyed_subsets_report_each_glyphs_cid() {
    // Its CIDs are Adobe-Japan1's, not its glyph IDs: 日 is glyph 15, CID
    // 20220 (fontTools: `cid20220`).
    let original = font("NotoSansJP-Subset.otf");
    let glyphs = GlyphSet::from_text(&original, "日本語A");
    for options in [
        SubsetOptions::new(),
        SubsetOptions::new().retain_gids(true),
        SubsetOptions::new().desubroutinize(true),
    ] {
        let result = subset(&original, &glyphs, &options).unwrap();
        assert!(result.is_cid_keyed());
        let cid = |ch: char| {
            let old = original.glyph_id(ch).unwrap();
            result.cid(result.new_glyph(old).unwrap())
        };
        assert_eq!(cid('日'), Some(20220));
        assert_eq!(cid('本'), Some(20758));
        assert_eq!(cid('語'), Some(37860));
        assert_eq!(cid('A'), Some(34));
        assert_eq!(result.cid(GlyphId(0)), Some(0), ".notdef");
        assert_eq!(result.cid(GlyphId(result.glyph_count())), None);
        assert_same_glyphs(&original, &result);
    }
}

#[test]
fn other_subsets_are_not_cid_keyed() {
    for name in ["NotoSansHebrew-Regular.ttf", "Cantarell-VF.otf"] {
        let original = font(name);
        let glyphs = GlyphSet::from_text(&original, "Aa");
        let result = subset(&original, &glyphs, &SubsetOptions::new()).unwrap();
        assert!(!result.is_cid_keyed(), "{name}");
        assert_eq!(result.cid(GlyphId(1)), None, "{name}");
    }
}

#[test]
fn bounds_come_from_the_subsets_head() {
    let original = font("NotoSansJP-Subset.otf");
    let glyphs = GlyphSet::from_text(&original, "日本");
    let result = subset(&original, &glyphs, &SubsetOptions::new()).unwrap();
    let sub = Font::from_bytes(result.data.clone().into(), 0).unwrap();
    assert_eq!(result.bounds(), sub.info().bounds);
    let [x_min, y_min, x_max, y_max] = result.bounds().unwrap();
    assert!(x_min < x_max && y_min < y_max);
}

#[test]
fn composite_components_come_along_without_text() {
    // Arabic letters with dots are composites in Noto Sans Arabic.
    let original = font("NotoSansArabic-Regular.ttf");
    let glyphs = GlyphSet::from_text(&original, "بتث");
    let result = subset(&original, &glyphs, &SubsetOptions::new()).unwrap();
    let extra: Vec<_> = result
        .glyph_map()
        .iter()
        .filter(|(old, _)| old.0 != 0 && !glyphs.contains(*old))
        .collect();
    assert!(!extra.is_empty(), "components were kept");
    let texts: Vec<_> = result.to_unicode().map(|(_, t)| t.to_owned()).collect();
    assert_eq!(texts.len(), 3, "only the requested glyphs carry text");
    assert_same_glyphs(&original, &result);
}

#[test]
fn to_unicode_uses_given_text_then_cmap() {
    let original = font("NotoSansTamil-Regular.ttf");
    let ka = original.glyph_id('க').unwrap();
    let ta = original.glyph_id('த').unwrap();
    let virama = original.glyph_id('்').unwrap();
    let mut glyphs = GlyphSet::new();
    glyphs.insert_text(ka, "க்ஷ"); // a cluster drawn with several glyphs...
    glyphs.insert_text(virama, ""); // ...one of which carries no text
    glyphs.insert(ta); // text unknown: from cmap
    let result = subset(&original, &glyphs, &SubsetOptions::new()).unwrap();
    let map: Vec<(GlyphId, String)> = result
        .to_unicode()
        .map(|(g, t)| (g, t.to_owned()))
        .collect();
    let new = |g| result.new_glyph(g).unwrap();
    let mut want = vec![(new(ka), "க்ஷ".to_owned()), (new(ta), "த".to_owned())];
    want.sort();
    assert_eq!(map, want);
    assert!(result.new_glyph(virama).is_some());
}

#[test]
fn fs_type_is_honoured() {
    for (fs_type, allowed) in [
        (0x0000, true),  // installable
        (0x0002, false), // restricted
        (0x0004, true),  // preview and print
        (0x0008, true),  // editable
        (0x0104, false), // no subsetting
        (0x0204, false), // bitmap only
    ] {
        let data = with_fs_type(bytes("NotoSansHebrew-Regular.ttf"), fs_type);
        let original = Font::from_bytes(data.into(), 0).unwrap();
        let glyphs = GlyphSet::from_text(&original, "שלום");
        let result = subset(&original, &glyphs, &SubsetOptions::new());
        if allowed {
            assert!(result.is_ok(), "fsType {fs_type:#06x}");
        } else {
            let Err(Error::NotEmbeddable(embedding)) = result else {
                panic!("fsType {fs_type:#06x} was not refused");
            };
            assert_eq!(embedding.fs_type, fs_type);
            let mut options = SubsetOptions::new();
            options.ignore_embedding_permissions = true;
            assert!(subset(&original, &glyphs, &options).is_ok());
        }
    }
}

#[test]
fn invalid_requests_are_errors() {
    let original = font("NotoSansHebrew-Regular.ttf");
    let count = original.info().glyph_count;
    let glyphs: GlyphSet = [GlyphId(1), GlyphId(count)].into_iter().collect();
    assert_eq!(
        subset(&original, &glyphs, &SubsetOptions::new()),
        Err(Error::InvalidGlyph {
            glyph: GlyphId(count),
            count
        })
    );

    // A font without an outline table.
    let data = rename_table(bytes("NotoSansHebrew-Regular.ttf"), b"glyf", b"xglf");
    let original = Font::from_bytes(data.into(), 0).unwrap();
    assert_eq!(original.info().outline_format, OutlineFormat::None);
    let err = subset(&original, &GlyphSet::new(), &SubsetOptions::new()).unwrap_err();
    assert_eq!(err, Error::NoOutlines);
    assert!(err.to_string().contains("no glyph outlines"));
}

#[test]
fn damaged_fonts_never_panic() {
    // Zero a window at many places in each font: every result is a subset
    // or an error.
    for name in FONTS {
        let data = bytes(name);
        let step = data.len() / 23;
        for at in (64..data.len()).step_by(step) {
            let mut damaged = data.clone();
            let end = (at + 64).min(damaged.len());
            damaged[at..end].fill(0xff);
            let Ok(original) = Font::from_bytes(Arc::from(damaged), 0) else {
                continue;
            };
            let glyphs: GlyphSet = (0..20).map(GlyphId).collect();
            if let Err(e) = subset(&original, &glyphs, &SubsetOptions::new()) {
                assert!(
                    !otf_fonts_subset::is_internal_panic(&e),
                    "{name} at {at}: {e}"
                );
            }
        }
    }
}

/// Fonts that make skera 0.10 panic, found by fuzzing and kept as seeds of
/// the `subset` fuzz target (D20). Each must come back as a subset or an
/// error, with options chosen as that target chooses them.
#[test]
fn known_subsetter_panics_are_contained() {
    let dir = format!("{}/../../fuzz/seeds/subset", env!("CARGO_MANIFEST_DIR"));
    let mut seen = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if !path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("skera-")
        {
            continue;
        }
        seen += 1;
        let data = std::fs::read(&path).unwrap();
        let bits = data.len();
        let Ok(font) = Font::from_bytes(data.into(), 0) else {
            continue;
        };
        let mut glyphs = GlyphSet::from_text(&font, "Ag fi வணக்கம் مرحبا");
        glyphs.extend((0..font.info().glyph_count.min(24)).map(GlyphId));
        let mut options = SubsetOptions::new()
            .hinting(bits & 1 == 0)
            .layout(bits & 2 != 0)
            .retain_gids(bits & 4 != 0)
            .desubroutinize(bits & 8 != 0);
        options.ignore_embedding_permissions = true;
        // Reaching the next line at all is the test: nothing escaped.
        let result = subset(&font, &glyphs, &options);
        if path.ends_with("skera-maxp-missing") {
            // Caught before the subsetter runs.
            assert!(matches!(result, Err(Error::Font(_))), "{result:?}");
        }
    }
    assert_eq!(seen, 5, "reproducers in {dir}");
}

#[test]
fn fonts_in_a_collection() {
    let hebrew = bytes("NotoSansHebrew-Regular.ttf");
    let tamil = bytes("NotoSansTamil-Regular.ttf");
    let ttc: Arc<[u8]> = build_ttc(&[&hebrew, &tamil]).into();
    let original = Font::from_bytes(ttc, 1).unwrap();
    let glyphs = GlyphSet::from_text(&original, "வணக்கம்");
    let result = subset(&original, &glyphs, &SubsetOptions::new()).unwrap();
    // A single font comes out, the collection's second.
    assert_eq!(Font::count(&result.data).unwrap(), 1);
    assert_same_glyphs(&original, &result);
}

/// The offset of a table in a single font's directory record.
fn table_record(data: &[u8], tag: &[u8; 4]) -> usize {
    let num_tables = u16::from_be_bytes([data[4], data[5]]) as usize;
    (0..num_tables)
        .map(|i| 12 + 16 * i)
        .find(|&r| &data[r..r + 4] == tag)
        .unwrap()
}

fn with_fs_type(mut data: Vec<u8>, fs_type: u16) -> Vec<u8> {
    let record = table_record(&data, b"OS/2");
    let offset = u32::from_be_bytes(data[record + 8..record + 12].try_into().unwrap()) as usize;
    data[offset + 8..offset + 10].copy_from_slice(&fs_type.to_be_bytes());
    data
}

fn rename_table(mut data: Vec<u8>, from: &[u8; 4], to: &[u8; 4]) -> Vec<u8> {
    let record = table_record(&data, from);
    data[record..record + 4].copy_from_slice(to);
    data
}

/// A `ttcf` collection of single fonts, with table offsets made relative to
/// the start of the file.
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

/// Advances of `text`'s characters in a subset, by character.
fn widths_of(original: &Font, result: &Subset, text: &str) -> Vec<f32> {
    text.chars()
        .map(|ch| {
            let new = result.new_glyph(original.glyph_id(ch).unwrap()).unwrap();
            result.widths()[new.0 as usize]
        })
        .collect()
}

fn at(settings: &[(&[u8; 4], f32)]) -> Variations {
    settings.iter().map(|&(tag, v)| (tag, v)).collect()
}

/// The subset is static, and each kept glyph draws as the original does
/// at `location`, to within the rounding of its points.
fn assert_instance_of(original: &Font, result: &Subset, location: &Variations, tolerance: f32) {
    let sub = Font::from_bytes(result.data.clone().into(), 0).unwrap();
    assert!(sub.info().axes.is_empty(), "still variable");
    let upem = f32::from(result.units_per_em);
    let want = original.instance(upem, location).unwrap();
    let got = sub.instance(upem, &Variations::new()).unwrap();
    for &(old, new) in result.glyph_map() {
        if old.0 == 0 {
            continue;
        }
        let (a, b) = (want.path(old).unwrap(), got.path(new).unwrap());
        assert_eq!(a.commands.len(), b.commands.len(), "glyph {old:?}");
        for (x, y) in a.commands.iter().zip(&b.commands) {
            let (x, y) = (format!("{x:?}"), format!("{y:?}"));
            let nums = |s: &str| -> Vec<f32> {
                s.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
                    .filter_map(|n| n.parse().ok())
                    .collect()
            };
            for (p, q) in nums(&x).iter().zip(nums(&y)) {
                assert!((p - q).abs() <= tolerance, "glyph {old:?}: {x} vs {y}");
            }
        }
        // The advance is the rounded advance at the location.
        let w = result.widths()[new.0 as usize];
        assert_eq!(Some(w), got.advance(new));
        assert!(
            (w - want.advance(old).unwrap()).abs() <= 0.5 + 1e-3,
            "glyph {old:?}"
        );
    }
}

#[test]
fn truetype_instances_match_fonttools() {
    let original = font("NotoSansVF-Subset.ttf");
    let glyphs = GlyphSet::from_text(&original, "Hamé");
    // fontTools' instancer: advances of H, a, m, é; weight and width class.
    for (location, widths, weight, stretch) in [
        (
            at(&[(b"wght", 700.0)]),
            [765.0, 599.0, 975.0, 597.0],
            700.0,
            1.0,
        ),
        // Between masters on both axes, through avar.
        (
            at(&[(b"wght", 543.2), (b"wdth", 81.7)]),
            [650.0, 504.0, 826.0, 504.0],
            543.0,
            0.875,
        ),
        (
            at(&[(b"wght", 900.0), (b"wdth", 100.0)]),
            [766.0, 623.0, 1000.0, 618.0],
            900.0,
            1.0,
        ),
    ] {
        let result = subset(
            &original,
            &glyphs,
            &SubsetOptions::new().instance(&location),
        )
        .unwrap();
        assert_eq!(result.outline_format, OutlineFormat::TrueType);
        assert_eq!(
            widths_of(&original, &result, "Hamé"),
            widths,
            "{location:?}"
        );
        let info = Font::from_bytes(result.data.clone().into(), 0)
            .unwrap()
            .info();
        assert_eq!(
            (info.weight, info.stretch),
            (weight, stretch),
            "{location:?}"
        );
        assert_instance_of(&original, &result, &location, 0.5 + 1e-3);
        assert!(!result.is_cid_keyed());
    }
}

#[test]
fn instances_carry_mvar_metrics() {
    let original = font("NotoSansVF-Subset.ttf");
    let glyphs = GlyphSet::from_text(&original, "x");
    let bold = at(&[(b"wght", 700.0)]);
    let result = subset(&original, &glyphs, &SubsetOptions::new().instance(&bold)).unwrap();
    let sub = Font::from_bytes(result.data.clone().into(), 0).unwrap();
    // fontTools: OS/2 sxHeight 536 at the default, 546 at wght 700.
    assert_eq!(sub.metrics(1000.0).unwrap().x_height, Some(546.0));
    let varied = original.instance(1000.0, &bold).unwrap().metrics().unwrap();
    assert_eq!(varied.x_height.map(f32::round), Some(546.0));
}

#[test]
fn cff2_instances_become_cid_keyed_cff() {
    let original = font("Cantarell-VF.otf");
    let glyphs = GlyphSet::from_text(&original, "Hamé");
    for (location, widths) in [
        (at(&[(b"wght", 700.0)]), [742.0, 531.0, 898.0, 537.0]),
        (at(&[(b"wght", 100.0)]), [728.0, 501.0, 880.0, 520.0]),
    ] {
        for options in [SubsetOptions::new(), SubsetOptions::new().retain_gids(true)] {
            let result = subset(&original, &glyphs, &options.instance(&location)).unwrap();
            assert_eq!(result.outline_format, OutlineFormat::Cff);
            assert_eq!(
                widths_of(&original, &result, "Hamé"),
                widths,
                "{location:?}"
            );
            // CID = glyph ID, so PDF can address it either way.
            assert!(result.is_cid_keyed());
            for g in 0..result.glyph_count() {
                assert_eq!(result.cid(GlyphId(g)), Some(g));
            }
            // skrifa draws CFF at whole units (DECISIONS.md D10).
            assert_instance_of(&original, &result, &location, 1.0);
        }
    }
}

#[test]
fn instancing_at_the_default_keeps_the_default_widths() {
    for name in ["NotoSansVF-Subset.ttf", "Cantarell-VF.otf"] {
        let original = font(name);
        let glyphs = GlyphSet::from_text(&original, "Hamé");
        let plain = subset(&original, &glyphs, &SubsetOptions::new()).unwrap();
        let pinned = subset(
            &original,
            &glyphs,
            &SubsetOptions::new().instance(&Variations::new()),
        )
        .unwrap();
        assert_eq!(plain.widths(), pinned.widths(), "{name}");
        assert_eq!(plain.glyph_map(), pinned.glyph_map(), "{name}");
        assert_instance_of(&original, &pinned, &Variations::new(), 1.0);
    }
}

#[test]
fn instance_values_are_clamped_to_the_axis() {
    let original = font("NotoSansVF-Subset.ttf");
    let glyphs = GlyphSet::from_text(&original, "Hamé");
    let max = subset(
        &original,
        &glyphs,
        &SubsetOptions::new().instance(&at(&[(b"wght", 900.0)])),
    )
    .unwrap();
    let beyond = subset(
        &original,
        &glyphs,
        &SubsetOptions::new().instance(&at(&[(b"wght", 5000.0)])),
    )
    .unwrap();
    assert_eq!(max.data, beyond.data);
}

#[test]
fn instancing_refuses_what_it_cannot_pin() {
    let cantarell = font("Cantarell-VF.otf");
    let glyphs = GlyphSet::from_text(&cantarell, "a");
    let wdth = at(&[(b"wdth", 75.0)]);
    assert_eq!(
        subset(&cantarell, &glyphs, &SubsetOptions::new().instance(&wdth)).unwrap_err(),
        Error::UnknownAxis(otf_fonts_core::Tag::new(b"wdth"))
    );
    // A static font has no axes to pin, but pinning none is a no-op.
    let hebrew = font("NotoSansHebrew-Regular.ttf");
    let glyphs = GlyphSet::from_text(&hebrew, "שלום");
    let err = subset(
        &hebrew,
        &glyphs,
        &SubsetOptions::new().instance(&at(&[(b"wght", 700.0)])),
    );
    assert_eq!(
        err.unwrap_err(),
        Error::UnknownAxis(otf_fonts_core::Tag::new(b"wght"))
    );
    let plain = subset(&hebrew, &glyphs, &SubsetOptions::new()).unwrap();
    let pinned = subset(
        &hebrew,
        &glyphs,
        &SubsetOptions::new().instance(&Variations::new()),
    )
    .unwrap();
    assert_eq!(plain, pinned);
    // Not a number.
    let nan = at(&[(b"wght", f32::NAN)]);
    let glyphs = GlyphSet::from_text(&cantarell, "a");
    assert!(matches!(
        subset(&cantarell, &glyphs, &SubsetOptions::new().instance(&nan)),
        Err(Error::Instance(_))
    ));
    // Kept layout tables whose positions vary (GDEF's variation store,
    // which hb-subset prunes when no kept glyph's positions vary: so all).
    let bold = SubsetOptions::new()
        .layout(true)
        .instance(&at(&[(b"wght", 700.0)]));
    assert!(
        subset(&cantarell, &glyphs, &bold).is_ok(),
        "nothing varies for `a`"
    );
    let all: GlyphSet = (0..cantarell.info().glyph_count).map(GlyphId).collect();
    let err = subset(&cantarell, &all, &bold).unwrap_err();
    assert!(
        matches!(&err, Error::Instance(why) if why.contains("GDEF")),
        "{err}"
    );
    assert_eq!(
        err.to_string(),
        "instancing failed: the GDEF table varies; instance without keeping the layout tables"
    );
}

#[test]
fn damaged_variable_fonts_never_panic_when_instanced() {
    // Byte runs scrambled across a variable font, pinned: errors or fonts,
    // never a panic (the instancer is not behind the subsetter's guard).
    let location = at(&[(b"wght", 650.0), (b"wdth", 90.0)]);
    for name in ["NotoSansVF-Subset.ttf", "Cantarell-VF.otf"] {
        let data = bytes(name);
        for step in 0..48 {
            let mut damaged = data.clone();
            let at_byte = (step * 7919 + 13) % damaged.len();
            for b in damaged.iter_mut().skip(at_byte).take(16) {
                *b = b.wrapping_mul(31).wrapping_add(step as u8);
            }
            let Ok(font) = Font::from_bytes(damaged.into(), 0) else {
                continue;
            };
            let all: GlyphSet = (0..font.info().glyph_count.min(64)).map(GlyphId).collect();
            let _ = subset(&font, &all, &SubsetOptions::new().instance(&location));
        }
    }
}

/// The `CFF ` table of an OpenType file, found through its table directory.
fn cff_table(data: &[u8]) -> Option<&[u8]> {
    let be32 = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
    let tables = u16::from_be_bytes([data[4], data[5]]) as usize;
    (0..tables).map(|i| 12 + 16 * i).find_map(|record| {
        (&data[record..record + 4] == b"CFF ")
            .then(|| &data[be32(record + 8)..be32(record + 8) + be32(record + 12)])
    })
}

#[test]
fn cff_subsets_give_their_bare_cff() {
    let jp = font("NotoSansJP-Subset.otf");
    let cantarell = font("Cantarell-VF.otf");
    let bold = Variations::from_iter([(b"wght", 700.0)]);
    for (original, text, options) in [
        (&jp, "日本語のテキスト", SubsetOptions::new()),
        (
            &jp,
            "日本語のテキスト",
            SubsetOptions::new().retain_gids(true),
        ),
        (
            &jp,
            "日本語のテキスト",
            SubsetOptions::new().desubroutinize(true),
        ),
        (&cantarell, "Hamburg", SubsetOptions::new().instance(&bold)),
    ] {
        let result = subset(original, &GlyphSet::from_text(original, text), &options).unwrap();
        let cff = result.cff().expect("a CFF subset has a CFF table");
        assert_eq!(Some(cff), cff_table(&result.data));
        // A whole CFF font program on its own: header version 1, then the
        // header size, and one glyph per subset glyph.
        assert_eq!(cff[0], 1);
        assert!(usize::from(cff[2]) >= 4 && usize::from(cff[2]) < cff.len());
        let program = read_fonts::ps::cff::CffFontRef::new_cff(cff, 0, None).unwrap();
        assert_eq!(program.is_cid(), result.is_cid_keyed());
        assert_eq!(program.num_glyphs(), result.glyph_count());
    }
}

#[test]
fn only_cff_subsets_have_bare_cff() {
    // TrueType, and CFF2 left variable (PDF cannot embed CFF2).
    for name in [
        "NotoSansHebrew-Regular.ttf",
        "NotoSansVF-Subset.ttf",
        "Cantarell-VF.otf",
    ] {
        let original = font(name);
        let glyphs = GlyphSet::from_text(&original, "a");
        let result = subset(&original, &glyphs, &SubsetOptions::new()).unwrap();
        assert_eq!(result.cff(), None, "{name}");
    }
    // A TrueType instance is still TrueType.
    let vf = font("NotoSansVF-Subset.ttf");
    let bold = Variations::from_iter([(b"wght", 700.0)]);
    let pinned = subset(
        &vf,
        &GlyphSet::from_text(&vf, "a"),
        &SubsetOptions::new().instance(&bold),
    );
    assert_eq!(pinned.unwrap().cff(), None);
}

#[test]
fn bare_cff_follows_the_data() {
    // `cff` reads `data` when called, so it never describes stale bytes.
    let jp = font("NotoSansJP-Subset.otf");
    let mut result = subset(&jp, &GlyphSet::from_text(&jp, "日"), &SubsetOptions::new()).unwrap();
    result.data.truncate(20);
    assert_eq!(result.cff(), None);
    result.data.clear();
    assert_eq!(result.cff(), None);
}
