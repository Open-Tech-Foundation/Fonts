//! Decode hostile WOFF and WOFF2 files. Every outcome is an error or a font
//! that loads (or is refused) without panicking, within the size limit.
//!
//! Hardly any change to compressed data still decompresses, so changing whole
//! files tests little past that. Two kinds of input are packed here, after the
//! fuzzer has changed them, without compression:
//!
//! - an OpenType font, as a WOFF file;
//! - an unpacked WOFF2 file (`raw2`, see `scripts/make-woff-seeds.py`), as a
//!   WOFF2 file whose Brotli stream stores its data.
//!
//! Others are decoded as they are. If that fails, their last bytes say what to
//! change in one of the sound files of those two kinds. An input reaches the
//! target if one of its files decodes and the font loads.
#![no_main]

use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use otf_fonts_core::Font;
use otf_fonts_fuzz::record;
use otf_fonts_woff::{Options, decode_with};

/// The most data that is packed, and the most of one font table.
const MAX_DATA: usize = 1 << 20;

fuzz_target!(|data: &[u8]| {
    record(run(data));
});

fn run(data: &[u8]) -> bool {
    match pack(data) {
        Some(packed) => decode(&packed),
        None => {
            decode(data)
                || planned(data)
                    .and_then(|d| pack(&d))
                    .is_some_and(|d| decode(&d))
        }
    }
}

/// A font or an unpacked WOFF2 file, packed.
fn pack(data: &[u8]) -> Option<Vec<u8>> {
    match data.get(..4)? {
        [0, 1, 0, 0] | b"OTTO" | b"true" => pack_woff(data),
        b"raw2" => pack_woff2(data),
        _ => None,
    }
}

/// A sound file with up to three bytes changed, from the last of `data`.
fn planned(data: &[u8]) -> Option<Vec<u8>> {
    static FILES: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    let files = FILES.get_or_init(|| {
        [
            "fuzz/seeds/woff/cantarell.none.raw2",
            "fuzz/seeds/woff/noto-sans-vf.hmtx.raw2",
            "fuzz/seeds/woff/noto-sans.raw2",
            "fuzz/seeds/woff/tamil-hmetrics.hmtx-only.raw2",
            "corpus/fonts/NotoSansVF-Subset.ttf",
        ]
        .map(|path| std::fs::read(format!("{}/../{path}", env!("CARGO_MANIFEST_DIR"))).unwrap())
        .into()
    });
    let plan = &data[data.len().saturating_sub(10)..];
    let (&file, changes) = plan.split_first()?;
    let mut file = files[usize::from(file) % files.len()].clone();
    for change in changes.chunks_exact(3) {
        let at = usize::from(u16::from_be_bytes([change[0], change[1]]));
        let at = (at * file.len()) >> 16;
        file[at] = change[2];
    }
    Some(file)
}

fn decode(data: &[u8]) -> bool {
    // A small limit keeps each run fast; the limit itself is under test.
    let options = Options::new().max_size(16 << 20);
    let Ok(font) = decode_with(data, &options) else {
        return false;
    };
    assert!(font.len() <= 16 << 20);
    let font = Font::from_bytes(font.into(), 0);
    if let Ok(font) = &font {
        let _ = font.info();
        let _ = font.chars().count();
    }
    font.is_ok()
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// A font as a WOFF file with its tables stored, each cut at the font's end.
fn pack_woff(font: &[u8]) -> Option<Vec<u8>> {
    let count = u16_at(font, 4)?.min(64);
    let mut head = b"wOFF".to_vec();
    head.extend(&font[..4]);
    head.extend([0; 4]);
    head.extend(count.to_be_bytes());
    head.resize(44, 0);
    let data_start = head.len() + usize::from(count) * 20;
    let mut body = Vec::new();
    for i in 0..usize::from(count) {
        let record = font.get(12 + 16 * i..28 + 16 * i)?;
        let start = (u32_at(record, 8)? as usize).min(font.len());
        let length = (u32_at(record, 12)? as usize).min(MAX_DATA);
        let table = &font[start..font.len().min(start + length)];
        if body.len() + table.len() > 2 * MAX_DATA {
            return None;
        }
        let length = (table.len() as u32).to_be_bytes();
        head.extend(&record[..4]);
        head.extend(((data_start + body.len()) as u32).to_be_bytes());
        head.extend([length, length].concat());
        head.extend(&record[4..8]);
        body.extend(table);
        body.resize(body.len().next_multiple_of(4), 0);
    }
    head.extend(body);
    Some(head)
}

/// An unpacked WOFF2 file as a real one. Its data is cut or filled up to the
/// length that the tables have together.
fn pack_woff2(raw: &[u8]) -> Option<Vec<u8>> {
    let mut at = 48;
    let mut total = 0usize;
    for _ in 0..u16_at(raw, 12)? {
        let flags = *raw.get(at)?;
        at += if flags & 0x3f == 0x3f { 5 } else { 1 };
        let mut length = base128(raw, &mut at)?;
        // glyf and loca (10, 11) are transformed by version 0, others not.
        if (flags >> 6 == 0) == matches!(flags & 0x3f, 10 | 11) {
            length = base128(raw, &mut at)?;
        }
        total = total.checked_add(length).filter(|&t| t <= MAX_DATA)?;
    }
    let mut data = raw.get(at..)?.to_vec();
    data.resize(total, 0);
    let stream = stored(&data);
    let mut file = raw[..at].to_vec();
    file[..4].copy_from_slice(b"wOF2");
    file[20..24].copy_from_slice(&(stream.len() as u32).to_be_bytes());
    file.extend(stream);
    let length = file.len() as u32;
    file[8..12].copy_from_slice(&length.to_be_bytes());
    Some(file)
}

/// A UIntBase128, or as much of it as five bytes hold.
fn base128(data: &[u8], at: &mut usize) -> Option<usize> {
    let mut value = 0;
    for _ in 0..5 {
        let byte = *data.get(*at)?;
        *at += 1;
        value = value << 7 | usize::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            break;
        }
    }
    Some(value)
}

/// A Brotli stream that stores `data` (RFC 7932 §9.2): a window of 16 bits,
/// uncompressed meta-blocks, and an empty last one.
fn stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 1000 + 8);
    for (i, block) in data.chunks(1 << 16).enumerate() {
        // Low bits first: not the last, four nibbles of length, uncompressed.
        let header = ((block.len() as u32 - 1) << 3) | 1 << 19;
        // Before the first, a zero bit for the window.
        let header = if i == 0 { header << 1 } else { header };
        out.extend(&header.to_le_bytes()[..3]);
        out.extend(block);
    }
    // The last and empty; with the window's bit if nothing is before it.
    out.push(if data.is_empty() { 0b110 } else { 0b11 });
    out
}
