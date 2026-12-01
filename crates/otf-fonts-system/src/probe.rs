//! Describing a font file from a few of its tables, without reading it all.
//!
//! A system can hold gigabytes of fonts. To describe a face, matching needs
//! its names, weight, width, style, axes and character coverage, which live
//! in a handful of small tables. This reads the table directory, then only
//! those tables, and rebuilds them into a small font that
//! [`Font::from_bytes`] can read. Other tables keep their directory entry
//! with no data, so the outline format still shows.

use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use otf_fonts_core::{Error, Font};

/// Tables read in full: what `FontInfo` and coverage need.
const WANTED: [&[u8; 4]; 8] = [
    b"cmap", b"fvar", b"head", b"hhea", b"maxp", b"name", b"OS/2", b"post",
];

/// The most faces read from one collection file.
const MAX_FACES: u32 = 256;
/// The most tables in one face's directory (OpenType fonts have ~30).
const MAX_TABLES: u16 = 512;
/// The largest single table read: a CJK font's `cmap` is about 1 MB.
const MAX_TABLE_LEN: u32 = 16 << 20;

/// Small fonts describing each face in a font file read from `reader`,
/// which holds `len` bytes. One for a single font, one per face of a
/// collection.
pub fn probe_faces<R: Read + Seek>(reader: &mut R, len: u64) -> Result<Vec<Font>, Error> {
    let header = read_at(reader, len, 0, 12)?;
    let tag = be32(&header, 0)?;
    let offsets: Vec<u32> = if tag == u32::from_be_bytes(*b"ttcf") {
        let count = be32(&header, 8)?;
        if count == 0 || count > MAX_FACES {
            return Err(malformed("collection face count"));
        }
        let table = read_at(reader, len, 12, count as usize * 4)?;
        (0..count as usize)
            .map(|i| be32(&table, i * 4))
            .collect::<Result<_, _>>()?
    } else {
        vec![0]
    };
    offsets
        .into_iter()
        .map(|offset| probe_face(reader, len, u64::from(offset)))
        .collect()
}

fn probe_face<R: Read + Seek>(reader: &mut R, len: u64, offset: u64) -> Result<Font, Error> {
    let header = read_at(reader, len, offset, 12)?;
    let version = be32(&header, 0)?;
    let num_tables = be16(&header, 4)?;
    if num_tables > MAX_TABLES {
        return Err(malformed("table count"));
    }
    let records = read_at(reader, len, offset + 12, usize::from(num_tables) * 16)?;

    // (tag, data): data only for wanted tables.
    let mut tables: Vec<([u8; 4], Vec<u8>)> = Vec::with_capacity(usize::from(num_tables));
    for i in 0..usize::from(num_tables) {
        let r = records
            .get(i * 16..i * 16 + 16)
            .ok_or_else(|| malformed("table record"))?;
        let tag: [u8; 4] = r
            .get(..4)
            .and_then(|t| t.try_into().ok())
            .unwrap_or_default();
        if tables.iter().any(|(t, _)| *t == tag) {
            continue;
        }
        let data = if WANTED.contains(&&tag) {
            let table_offset = be32(r, 8)?;
            let table_len = be32(r, 12)?;
            if table_len > MAX_TABLE_LEN {
                return Err(malformed("table length"));
            }
            read_at(reader, len, u64::from(table_offset), table_len as usize)?
        } else {
            Vec::new()
        };
        tables.push((tag, data));
    }
    tables.sort_by_key(|(tag, _)| *tag);
    Font::from_bytes(Arc::from(build(version, &tables)?), 0)
}

/// An sfnt with `tables`, each 4-byte aligned, in tag order.
fn build(version: u32, tables: &[([u8; 4], Vec<u8>)]) -> Result<Vec<u8>, Error> {
    let n = u16::try_from(tables.len()).map_err(|_| malformed("table count"))?;
    let mut entry_selector = 0u16;
    while (2u32 << entry_selector) <= u32::from(n) {
        entry_selector += 1;
    }
    let search_range = (1u16 << entry_selector).saturating_mul(16);
    let mut out = Vec::new();
    out.extend_from_slice(&version.to_be_bytes());
    out.extend_from_slice(&n.to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&(n.saturating_mul(16).saturating_sub(search_range)).to_be_bytes());
    let offset = 12 + 16 * tables.len();
    let mut data = Vec::new();
    for (tag, bytes) in tables {
        let start = offset + data.len();
        out.extend_from_slice(tag);
        out.extend_from_slice(&0u32.to_be_bytes()); // checksum: not checked
        out.extend_from_slice(
            &u32::try_from(start)
                .map_err(|_| malformed("size"))?
                .to_be_bytes(),
        );
        out.extend_from_slice(
            &u32::try_from(bytes.len())
                .map_err(|_| malformed("size"))?
                .to_be_bytes(),
        );
        data.extend_from_slice(bytes);
        while data.len() % 4 != 0 {
            data.push(0);
        }
    }
    out.extend_from_slice(&data);
    Ok(out)
}

/// Reads `n` bytes at `offset`, refusing ranges past the end of the file.
fn read_at<R: Read + Seek>(
    reader: &mut R,
    len: u64,
    offset: u64,
    n: usize,
) -> Result<Vec<u8>, Error> {
    let end = offset
        .checked_add(n as u64)
        .ok_or_else(|| malformed("offset"))?;
    if end > len {
        return Err(malformed("table past the end of the file"));
    }
    reader
        .seek(SeekFrom::Start(offset))
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    let mut buf = vec![0; n];
    reader
        .read_exact(&mut buf)
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    Ok(buf)
}

fn be32(b: &[u8], at: usize) -> Result<u32, Error> {
    b.get(at..at + 4)
        .and_then(|s| s.try_into().ok())
        .map(u32::from_be_bytes)
        .ok_or_else(|| malformed("truncated"))
}

fn be16(b: &[u8], at: usize) -> Result<u16, Error> {
    b.get(at..at + 2)
        .and_then(|s| s.try_into().ok())
        .map(u16::from_be_bytes)
        .ok_or_else(|| malformed("truncated"))
}

fn malformed(what: &str) -> Error {
    Error::Malformed(format!("font directory: {what}"))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn corpus(name: &str) -> Vec<u8> {
        let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(path).unwrap_or_default()
    }

    #[test]
    fn probes_describe_faces_like_the_whole_file() {
        for name in [
            "NotoSansTamil-Regular.ttf",
            "Cantarell-VF.otf",
            "NotoSansHebrew-Regular.ttf",
        ] {
            let data = corpus(name);
            let whole = Font::from_bytes(Arc::from(data.clone()), 0).map_err(|e| e.to_string());
            let probes = probe_faces(&mut Cursor::new(&data), data.len() as u64);
            let (Ok(whole), Ok(probes)) = (whole, probes) else {
                panic!("{name} did not load");
            };
            assert_eq!(probes.len(), 1);
            let probe = &probes[0];
            assert_eq!(probe.info(), whole.info(), "{name}");
            assert!(probe.chars().eq(whole.chars()), "{name}");
            assert!(
                probe.data().len() < data.len() / 2,
                "{name}: probe is not small"
            );
        }
    }

    #[test]
    fn hostile_directories_are_errors() {
        let data = corpus("NotoSansHebrew-Regular.ttf");
        let len = data.len() as u64;
        // Truncated anywhere in the header and directory.
        for cut in [0, 5, 12, 40, 200] {
            let short = &data[..cut.min(data.len())];
            assert!(probe_faces(&mut Cursor::new(short), short.len() as u64).is_err());
        }
        // A table it reads (cmap) pointing past the end; one it skips
        // (DSIG, the first record) may point anywhere.
        let record = |tag: &[u8; 4]| {
            (0..usize::from(u16::from_be_bytes([data[4], data[5]])))
                .map(|i| 12 + 16 * i)
                .find(|&r| &data[r..r + 4] == tag)
                .unwrap_or_else(|| panic!("no {tag:?}"))
        };
        let mut bad = data.clone();
        let r = record(b"cmap");
        bad[r + 8..r + 12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(probe_faces(&mut Cursor::new(&bad), len).is_err());
        let mut skipped = data.clone();
        let r = record(b"DSIG");
        skipped[r + 8..r + 12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(probe_faces(&mut Cursor::new(&skipped), len).is_ok());
        // A collection claiming a million faces.
        let mut ttc = b"ttcf\x00\x01\x00\x00".to_vec();
        ttc.extend_from_slice(&1_000_000u32.to_be_bytes());
        assert!(probe_faces(&mut Cursor::new(&ttc), ttc.len() as u64).is_err());
    }
}
