//! WOFF 1.0: a table directory and zlib-compressed tables.

use crate::error::malformed;
use crate::read::Reader;
use crate::sfnt::{self, Tag};
use crate::{Error, Options, check_size};

/// The flavors fontTools accepts.
pub(crate) const FLAVORS: [[u8; 4]; 3] = [[0, 1, 0, 0], *b"OTTO", *b"true"];

pub(crate) fn decode(data: &[u8], options: &Options) -> Result<Vec<u8>, Error> {
    let mut r = Reader::new(data, "WOFF header");
    let _signature = r.bytes(4)?;
    let flavor: [u8; 4] = r.array()?;
    let _length = r.u32()?;
    let num_tables = r.u16()?;
    // reserved, totalSfntSize, version, metadata and private data: not
    // needed to rebuild the font.
    r.bytes(2 + 4 + 4 + 4 * 5)?;
    if flavor == *b"ttcf" {
        return Err(Error::Unsupported("WOFF font collections".into()));
    }
    if !FLAVORS.contains(&flavor) {
        return Err(malformed("the flavor is not TrueType or CFF"));
    }

    struct Entry {
        tag: Tag,
        offset: u32,
        length: u32,
        orig_length: u32,
    }
    let mut r = Reader::new(r.rest(), "WOFF table directory");
    let mut entries = Vec::with_capacity(usize::from(num_tables));
    for _ in 0..num_tables {
        let tag = r.array()?;
        let offset = r.u32()?;
        let length = r.u32()?;
        let orig_length = r.u32()?;
        let _checksum = r.u32()?;
        entries.push(Entry {
            tag,
            offset,
            length,
            orig_length,
        });
    }
    let uncompressed: u64 = entries.iter().map(|e| u64::from(e.orig_length)).sum();
    let compressed: u64 = entries.iter().map(|e| u64::from(e.length)).sum();
    check_size(compressed.min(data.len() as u64), uncompressed, options)?;

    let mut tables = Vec::with_capacity(entries.len());
    for e in &entries {
        let name = String::from_utf8_lossy(&e.tag);
        let start = e.offset as usize;
        let raw = start
            .checked_add(e.length as usize)
            .and_then(|end| data.get(start..end))
            .ok_or_else(|| malformed(format!("the {name} table is outside the file")))?;
        let table = if e.length == e.orig_length {
            raw.to_vec()
        } else if e.length > e.orig_length {
            return Err(malformed(format!(
                "the {name} table is compressed to more than its size"
            )));
        } else {
            let size = e.orig_length as usize;
            let table = otf_compress::zlib_decompress(raw, size)?;
            if table.len() != size {
                return Err(malformed(format!(
                    "the {name} table is {} bytes, not {size}",
                    table.len()
                )));
            }
            table
        };
        tables.push((e.tag, table));
    }
    sfnt::write(flavor, tables, options)
}
