//! Decoding the fixtures in `tests/fixtures` (made by
//! scripts/make-woff-fixtures.py) to fontTools' bytes, and damaged or
//! hostile containers to errors.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use otf_fonts_core::Font;
use otf_fonts_woff::{Error, Format, Options, decode, decode_with, format};

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn manifest() -> Vec<(String, String)> {
    let text = String::from_utf8(fixture("expected.txt")).unwrap();
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let (web, want) = l.split_once(' ').unwrap();
            (web.to_owned(), want.to_owned())
        })
        .collect()
}

#[test]
fn fixtures_decode_to_fonttools_bytes() {
    let fixtures = manifest();
    assert!(fixtures.len() >= 18, "{} fixtures", fixtures.len());
    for (web, want) in &fixtures {
        let data = fixture(web);
        let got = decode(&data).unwrap_or_else(|e| panic!("{web}: {e}"));
        assert!(got == fixture(want), "{web} does not decode to {want}");
        // The result is a font: it loads and maps text.
        let font = Font::from_bytes(got.into(), 0).unwrap_or_else(|e| panic!("{web}: {e}"));
        assert!(
            font.glyph_id('H').is_some() || web.starts_with("tamil"),
            "{web}"
        );
    }
}

#[test]
fn the_format_comes_from_the_signature() {
    assert_eq!(format(&fixture("noto-sans.woff")), Some(Format::Woff));
    assert_eq!(format(&fixture("noto-sans.woff2")), Some(Format::Woff2));
    assert_eq!(format(&fixture("noto-sans.woff.ttf")), None);
    assert_eq!(format(b"wOF"), None);
    assert_eq!(decode(&fixture("noto-sans.woff.ttf")), Err(Error::NotWoff));
    assert_eq!(decode(b""), Err(Error::NotWoff));
}

/// Every prefix of a valid file is an error, never a panic, and so is every
/// single-byte change in its first 400 bytes (header, directory, the start
/// of the data) unless it still decodes.
fn damage(name: &str) {
    let data = fixture(name);
    for len in 0..data.len() {
        assert!(decode(&data[..len]).is_err(), "{name} cut to {len} bytes");
    }
    for at in 0..data.len().min(400) {
        for bits in [0x01, 0x80, 0xFF] {
            let mut copy = data.clone();
            copy[at] ^= bits;
            let _ = decode(&copy);
        }
    }
}

#[test]
fn truncated_and_damaged_woff_files_are_errors() {
    damage("noto-sans.woff");
    damage("cantarell.woff");
}

#[test]
fn truncated_and_damaged_woff2_files_are_errors() {
    damage("noto-sans.woff2");
    damage("noto-sans-vf.hmtx.woff2");
    damage("tamil-hmetrics.hmtx-only.woff2");
}

/// A WOFF2 file: the header, `entries` (already encoded) and `compressed`.
fn woff2(flavor: &[u8; 4], num_tables: u16, entries: &[u8], compressed: &[u8]) -> Vec<u8> {
    let length = (48 + entries.len() + compressed.len()) as u32;
    let mut out = b"wOF2".to_vec();
    out.extend_from_slice(flavor);
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(&num_tables.to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&0u32.to_be_bytes()); // totalSfntSize
    out.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
    out.extend_from_slice(&[0; 2 + 2 + 4 * 5]);
    out.extend_from_slice(entries);
    out.extend_from_slice(compressed);
    out
}

/// Brotli streams of no bytes and of `abcd`.
const EMPTY: [u8; 1] = [59];
const ABCD: [u8; 8] = [139, 1, 128, 97, 98, 99, 100, 3];

#[test]
fn minimal_woff2_files_decode() {
    // No tables at all: just an sfnt header, with fontTools' searchRange
    // of 16 for no tables.
    let font = decode(&woff2(b"OTTO", 0, &[], &EMPTY)).unwrap();
    assert_eq!(font, b"OTTO\0\0\0\x10\0\0\0\0");
    // One unknown-tag table (flags 63, then the tag) of four bytes.
    let mut entry = vec![63];
    entry.extend_from_slice(b"zzzz");
    entry.push(4);
    let font = decode(&woff2(b"\0\x01\0\0", 1, &entry, &ABCD)).unwrap();
    assert_eq!(&font[12..16], b"zzzz");
    assert_eq!(&font[28..], b"abcd");
}

#[test]
fn hostile_woff2_headers_are_errors() {
    let mut entry = vec![63];
    entry.extend_from_slice(b"zzzz");
    entry.push(4);
    // Wrong length in the header.
    let mut file = woff2(b"OTTO", 1, &entry, &ABCD);
    file.push(0);
    assert!(matches!(decode(&file), Err(Error::Malformed(_))));
    // Collections.
    let file = woff2(b"ttcf", 1, &entry, &ABCD);
    assert!(matches!(decode(&file), Err(Error::Unsupported(_))));
    // A table claiming more than the stream holds, or less.
    let mut long = entry.clone();
    *long.last_mut().unwrap() = 5;
    assert!(decode(&woff2(b"OTTO", 1, &long, &ABCD)).is_err());
    let mut short = entry.clone();
    *short.last_mut().unwrap() = 3;
    assert!(decode(&woff2(b"OTTO", 1, &short, &ABCD)).is_err());
    // A reserved transform: cmap (index 0) with version 1.
    let reserved = [0x40, 4, 4];
    assert!(matches!(
        decode(&woff2(b"OTTO", 1, &reserved, &ABCD)),
        Err(Error::Unsupported(_))
    ));
    // glyf (index 10) with version 1 or 2: reserved too.
    for version in [1u8, 2] {
        let glyf = [10 | version << 6, 4];
        assert!(matches!(
            decode(&woff2(b"\0\x01\0\0", 1, &glyf, &ABCD)),
            Err(Error::Unsupported(_))
        ));
    }
    // A transformed loca (index 11, version 0) with a non-zero length.
    let loca = [11, 4, 4];
    assert!(decode(&woff2(b"\0\x01\0\0", 1, &loca, &ABCD)).is_err());
    // The same tag twice.
    let mut twice = entry.clone();
    twice.extend_from_slice(&[63, b'z', b'z', b'z', b'z', 0]);
    assert!(decode(&woff2(b"OTTO", 2, &twice, &ABCD)).is_err());
    // The compressed size past the end of the file.
    let mut file = woff2(b"OTTO", 1, &entry, &ABCD);
    file[20..24].copy_from_slice(&100u32.to_be_bytes());
    assert!(decode(&file).is_err());
}

#[test]
fn decompression_bombs_are_refused_before_decompressing() {
    // A table claiming 2 MiB from eight bytes: over the 100:1 ratio.
    let mut entry = vec![63];
    entry.extend_from_slice(b"zzzz");
    entry.extend_from_slice(&[0x81, 0x80, 0x80, 0x00]); // 2^21
    let file = woff2(b"OTTO", 1, &entry, &ABCD);
    let Err(Error::Malformed(why)) = decode(&file) else {
        panic!("not refused");
    };
    assert!(why.contains("ratio"), "{why}");
    // Under a small limit, even a real font is too large.
    let options = Options::new().max_size(1000);
    for name in ["noto-sans.woff2", "noto-sans.woff"] {
        assert!(
            matches!(
                decode_with(&fixture(name), &options),
                Err(Error::TooLarge { limit: 1000, .. })
            ),
            "{name}"
        );
    }
}

/// A WOFF file with one table.
fn woff(flavor: &[u8; 4], offset: u32, comp: u32, orig: u32, data: &[u8]) -> Vec<u8> {
    let mut out = b"wOFF".to_vec();
    out.extend_from_slice(flavor);
    out.extend_from_slice(&((44 + 20 + data.len()) as u32).to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&[0; 2 + 4 + 4 + 4 * 5]);
    out.extend_from_slice(b"zzzz");
    for v in [offset, comp, orig, 0] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    out.extend_from_slice(data);
    out
}

#[test]
fn hostile_woff_files_are_errors() {
    // Stored (uncompressed) tables are copied.
    let font = decode(&woff(b"OTTO", 64, 4, 4, b"abcd")).unwrap();
    assert_eq!(&font[28..], b"abcd");
    // Outside the file, "compressed" to more than its size, bad zlib.
    assert!(decode(&woff(b"OTTO", 100, 4, 4, b"abcd")).is_err());
    assert!(decode(&woff(b"OTTO", u32::MAX, 4, 4, b"abcd")).is_err());
    assert!(decode(&woff(b"OTTO", 64, 8, 8, b"abcd")).is_err());
    assert!(decode(&woff(b"OTTO", 64, 4, 3, b"abcd")).is_err());
    assert!(decode(&woff(b"OTTO", 64, 4, 9, b"abcd")).is_err());
    // A flavor that is not a font, and collections.
    assert!(matches!(
        decode(&woff(b"abcd", 64, 4, 4, b"abcd")),
        Err(Error::Malformed(_))
    ));
    assert!(matches!(
        decode(&woff(b"ttcf", 64, 4, 4, b"abcd")),
        Err(Error::Unsupported(_))
    ));
}

#[test]
fn errors_read_well() {
    assert_eq!(Error::NotWoff.to_string(), "not a WOFF or WOFF2 font");
    let e = Error::TooLarge { size: 9, limit: 4 };
    assert_eq!(
        e.to_string(),
        "web font data of 9 bytes is over the 4-byte limit"
    );
    assert!(
        Error::Unsupported("x".into())
            .to_string()
            .starts_with("unsupported")
    );
}
