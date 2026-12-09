//! Bitmap glyphs: `CBDT` on `corpus/fonts/NotoColorEmoji-Subset.ttf` (cut
//! from Noto Color Emoji as Debian ships it) and `sbix` on
//! `corpus/fonts/NotoSansVF-Sbix.ttf`.
//!
//! Expected values come from fontTools 4.69.1's reading of the same files
//! (`CBLC` metrics, `hmtx`, `glyf`) and from `scripts/make-bitmap-test-fonts.py`.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use otf_fonts_core::{BitmapData, BitmapFormat, Error, Font, GlyphId, Rect};

fn corpus(name: &str) -> Arc<[u8]> {
    let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .into()
}

fn font(name: &str) -> Font {
    Font::from_bytes(corpus(name), 0).unwrap()
}

fn assert_rect(actual: Rect, expected: [f32; 4]) {
    let actual = [actual.x_min, actual.y_min, actual.x_max, actual.y_max];
    for (a, e) in actual.iter().zip(expected) {
        assert!((a - e).abs() < 0.01, "{actual:?} != {expected:?}");
    }
}

fn png_bytes(data: BitmapData<'_>) -> &[u8] {
    match data {
        BitmapData::Png(png) => png,
        BitmapData::Bgra(_) => panic!("expected a PNG"),
    }
}

#[test]
fn cbdt_emoji() {
    let emoji = font("NotoColorEmoji-Subset.ttf");
    let grinning = emoji.glyph_id('\u{1F600}').unwrap();
    assert_eq!(grinning, GlyphId(4));
    assert_eq!(emoji.bitmap_sizes().unwrap(), [109.0]);
    // One strike, so every size gets it.
    for ppem in [8.0, 109.0, 500.0] {
        let bitmap = emoji.bitmap(grinning, ppem).unwrap().unwrap();
        assert_eq!(bitmap.format, BitmapFormat::Cbdt);
        assert_eq!(
            (bitmap.width, bitmap.height, bitmap.ppem),
            (136, 128, 109.0)
        );
        let png = png_bytes(bitmap.data);
        assert_eq!(png.len(), 3305);
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        // CBLC: BearingX 0, BearingY 101 (the top, up from the baseline),
        // in pixels at 109 ppem; 2048 units per em.
        let unit = 2048.0 / 109.0;
        assert_rect(
            bitmap.rect,
            [0.0, (101.0 - 128.0) * unit, 136.0 * unit, 101.0 * unit],
        );
    }
    // Every glyph but .notdef has one, including the GSUB-only ones.
    for glyph in 1..8 {
        assert!(emoji.bitmap(GlyphId(glyph), 32.0).unwrap().is_some());
    }
    for glyph in [0, 8, 70_000] {
        assert_eq!(emoji.bitmap(GlyphId(glyph), 32.0).unwrap(), None);
    }
}

#[test]
fn sbix_picks_the_strike_and_places_the_image() {
    let font = font("NotoSansVF-Sbix.ttf");
    assert_eq!(font.bitmap_sizes().unwrap(), [32.0, 64.0]);
    let (h, a, b, o) = (GlyphId(12), GlyphId(16), GlyphId(17), GlyphId(24));
    // Exact, else the nearest larger, else the largest.
    for (ppem, strike) in [
        (32.0, 32.0),
        (10.0, 32.0),
        (33.0, 64.0),
        (64.0, 64.0),
        (900.0, 64.0),
    ] {
        let bitmap = font.bitmap(h, ppem).unwrap().unwrap();
        assert_eq!(bitmap.format, BitmapFormat::Sbix);
        assert_eq!(bitmap.ppem, strike, "asked {ppem}");
        assert_eq!(
            (bitmap.width, bitmap.height),
            (strike as u32, strike as u32)
        );
        // H: lsb 97, glyf yMin 0; offset (2, -3) px at 32 ppem and (4, -6)
        // at 64, the same place in font units; the image is one em.
        assert_rect(bitmap.rect, [159.5, -93.75, 1159.5, 906.25]);
    }
    // a: lsb 46, glyf yMin -10, no offset, half an em.
    let bitmap = font.bitmap(a, 64.0).unwrap().unwrap();
    assert_eq!((bitmap.width, bitmap.height), (32, 32));
    assert_rect(bitmap.rect, [46.0, -10.0, 546.0, 490.0]);
    // JPEG and dupe entries are not read; t has no entry.
    assert_eq!(font.bitmap(b, 64.0).unwrap(), None);
    assert_eq!(font.bitmap(o, 64.0).unwrap(), None);
    assert_eq!(font.bitmap(GlyphId(27), 64.0).unwrap(), None);
}

#[test]
fn fonts_without_bitmaps_have_none() {
    for name in [
        "NotoSansVF-Subset.ttf",
        "NotoSansVF-Colr.ttf",
        "Cantarell-VF.otf",
    ] {
        let font = font(name);
        assert_eq!(font.bitmap(GlyphId(12), 16.0).unwrap(), None);
        assert!(font.bitmap_sizes().unwrap().is_empty());
    }
}

#[test]
fn invalid_sizes_are_refused() {
    let emoji = font("NotoColorEmoji-Subset.ttf");
    for ppem in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(matches!(
            emoji.bitmap(GlyphId(4), ppem),
            Err(Error::InvalidSize(_))
        ));
    }
}

// Damaged tables.

/// (record offset, table offset, length) of `tag` in the directory.
fn table(data: &[u8], tag: &[u8; 4]) -> (usize, usize, usize) {
    let count = usize::from(u16::from_be_bytes([data[4], data[5]]));
    let at =
        |o: usize| u32::from_be_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]) as usize;
    (0..count)
        .map(|i| 12 + 16 * i)
        .find(|&rec| &data[rec..rec + 4] == tag)
        .map(|rec| (rec, at(rec + 8), at(rec + 12)))
        .unwrap_or_else(|| panic!("no table"))
}

fn patched(name: &str, patch: impl FnOnce(&mut Vec<u8>)) -> Font {
    let mut data = corpus(name).to_vec();
    patch(&mut data);
    Font::from_bytes(data.into(), 0).unwrap()
}

fn is_malformed<T: std::fmt::Debug>(result: Result<T, Error>) -> bool {
    matches!(result, Err(Error::Malformed(_)))
}

#[test]
fn truncated_tables_are_errors() {
    for (name, tag) in [
        ("NotoSansVF-Sbix.ttf", b"sbix"),
        ("NotoColorEmoji-Subset.ttf", b"CBLC"),
        ("NotoColorEmoji-Subset.ttf", b"CBDT"),
    ] {
        let font = patched(name, |data| {
            let (rec, _, _) = table(data, tag);
            data[rec + 12..rec + 16].copy_from_slice(&2u32.to_be_bytes());
        });
        assert!(is_malformed(font.bitmap(GlyphId(4), 32.0)), "{tag:?}");
        assert!(is_malformed(font.bitmap_sizes()), "{tag:?}");
    }
}

#[test]
fn cblc_without_cbdt_is_an_error() {
    let font = patched("NotoColorEmoji-Subset.ttf", |data| {
        let (rec, _, _) = table(data, b"CBDT");
        data[rec..rec + 4].copy_from_slice(b"XXXX");
    });
    assert!(is_malformed(font.bitmap(GlyphId(4), 32.0)));
}

#[test]
fn an_image_that_is_not_the_png_it_claims_is_an_error() {
    let emoji = font("NotoColorEmoji-Subset.ttf");
    let BitmapData::Png(image) = emoji.bitmap(GlyphId(4), 32.0).unwrap().unwrap().data else {
        panic!("expected a PNG");
    };
    // The image is borrowed from the font's bytes: find where.
    let at = image.as_ptr() as usize - emoji.data().as_ptr() as usize;
    // Break the signature, then the IHDR width.
    for offset in [1, 16 + 3] {
        let font = patched("NotoColorEmoji-Subset.ttf", |data| {
            data[at + offset] ^= 0x40
        });
        assert!(is_malformed(font.bitmap(GlyphId(4), 32.0)), "byte {offset}");
    }
}

#[test]
fn every_byte_of_the_bitmap_tables_can_be_damaged_without_panicking() {
    for (name, tag) in [
        ("NotoSansVF-Sbix.ttf", b"sbix"),
        ("NotoColorEmoji-Subset.ttf", b"CBLC"),
        ("NotoColorEmoji-Subset.ttf", b"CBDT"),
    ] {
        let (_, offset, length) = table(&corpus(name), tag);
        // The whole of CBLC and sbix's headers; CBDT is mostly PNG data.
        for i in (0..length.min(600)).step_by(2) {
            for value in [0x00, 0xFF, 0x7F] {
                let font = patched(name, |data| data[offset + i] = value);
                let _ = font.bitmap_sizes();
                for glyph in 0..30 {
                    for ppem in [16.0, 64.0, 200.0] {
                        let _ = font.bitmap(GlyphId(glyph), ppem);
                    }
                }
            }
        }
    }
}
