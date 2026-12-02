//! WOFF 2.0: a compact table directory, one Brotli stream, and the `glyf`,
//! `loca` and `hmtx` transforms.

use crate::error::malformed;
use crate::read::Reader;
use crate::sfnt::{self, Tag};
use crate::{Error, Options, check_size, glyf, hmtx};

/// The tags a directory entry can name by index (WOFF2 §5.2).
const KNOWN_TAGS: [&Tag; 63] = [
    b"cmap", b"head", b"hhea", b"hmtx", b"maxp", b"name", b"OS/2", b"post", b"cvt ", b"fpgm",
    b"glyf", b"loca", b"prep", b"CFF ", b"VORG", b"EBDT", b"EBLC", b"gasp", b"hdmx", b"kern",
    b"LTSH", b"PCLT", b"VDMX", b"vhea", b"vmtx", b"BASE", b"GDEF", b"GPOS", b"GSUB", b"EBSC",
    b"JSTF", b"MATH", b"CBDT", b"CBLC", b"COLR", b"CPAL", b"SVG ", b"sbix", b"acnt", b"avar",
    b"bdat", b"bloc", b"bsln", b"cvar", b"fdsc", b"feat", b"fmtx", b"fvar", b"gvar", b"hsty",
    b"just", b"lcar", b"mort", b"morx", b"opbd", b"prop", b"trak", b"Zapf", b"Silf", b"Glat",
    b"Gloc", b"Feat", b"Sill",
];

/// One table directory entry.
#[derive(Debug)]
struct Entry {
    tag: Tag,
    /// Its length in the font.
    orig_length: u32,
    /// Its length in the decompressed stream.
    length: u32,
    /// Whether it is stored transformed.
    transformed: bool,
}

fn read_entry(r: &mut Reader<'_>) -> Result<Entry, Error> {
    let flags = r.u8()?;
    let index = usize::from(flags & 0x3F);
    let tag: Tag = match KNOWN_TAGS.get(index) {
        Some(tag) => **tag,
        None => r.array()?,
    };
    let version = flags >> 6;
    let name = String::from_utf8_lossy(&tag).into_owned();
    // glyf and loca: version 0 is the transform and 3 the null transform;
    // other tables: 0 is the null transform, and only hmtx has another (1).
    let transformed = match (&tag, version) {
        (b"glyf" | b"loca", 0) => true,
        (b"glyf" | b"loca", 3) => false,
        (b"hmtx", 1) => true,
        (b"glyf" | b"loca", _) => {
            return Err(Error::Unsupported(format!(
                "reserved transform {version} for {name}"
            )));
        }
        (_, 0) => false,
        _ => {
            return Err(Error::Unsupported(format!(
                "reserved transform {version} for {name}"
            )));
        }
    };
    let orig_length = r.base128()?;
    let length = if transformed {
        r.base128()?
    } else {
        orig_length
    };
    if &tag == b"loca" && transformed && length != 0 {
        return Err(malformed("the transformed loca table must be empty"));
    }
    Ok(Entry {
        tag,
        orig_length,
        length,
        transformed,
    })
}

pub(crate) fn decode(data: &[u8], options: &Options) -> Result<Vec<u8>, Error> {
    let mut r = Reader::new(data, "WOFF2 header");
    let _signature = r.bytes(4)?;
    let flavor: [u8; 4] = r.array()?;
    let length = r.u32()?;
    let num_tables = r.u16()?;
    let _reserved = r.u16()?;
    let _total_sfnt_size = r.u32()?;
    let compressed_size = r.u32()?;
    // Version, metadata and private data: not needed to rebuild the font.
    r.bytes(2 + 2 + 4 * 5)?;
    if length as usize != data.len() {
        return Err(malformed(format!(
            "the header says {length} bytes, the file is {}",
            data.len()
        )));
    }
    if flavor == *b"ttcf" {
        return Err(Error::Unsupported("WOFF2 font collections".into()));
    }

    let mut r = Reader::new(r.rest(), "WOFF2 table directory");
    let mut entries = Vec::with_capacity(usize::from(num_tables));
    let mut total: u64 = 0;
    for _ in 0..num_tables {
        let entry = read_entry(&mut r)?;
        total += u64::from(entry.length);
        entries.push(entry);
    }
    let compressed = r.rest().get(..compressed_size as usize).ok_or_else(|| {
        malformed(format!(
            "the compressed data is {compressed_size} bytes, {} remain",
            r.rest().len()
        ))
    })?;
    check_size(u64::from(compressed_size), total, options)?;
    let total =
        usize::try_from(total).map_err(|_| malformed("font data over the address space"))?;
    let stream = otf_compress::brotli::decompress(compressed, total)?;
    if stream.len() != total {
        return Err(malformed(format!(
            "the font data is {} bytes, not {total}",
            stream.len()
        )));
    }

    // Each table's bytes in the stream.
    let mut raw: Vec<(&Entry, &[u8])> = Vec::with_capacity(entries.len());
    let mut rest = stream.as_slice();
    for entry in &entries {
        let (head, tail) = rest
            .split_at_checked(entry.length as usize)
            .unwrap_or((rest, &[]));
        rest = tail;
        raw.push((entry, head));
    }
    let find = |tag: &Tag| raw.iter().find(|(e, _)| &e.tag == tag).copied();

    // glyf and loca are transformed together, or not at all.
    let glyf = find(b"glyf");
    let loca = find(b"loca");
    let glyf_transformed = glyf.is_some_and(|(e, _)| e.transformed);
    if loca.is_some_and(|(e, _)| e.transformed) != glyf_transformed && loca.is_some() {
        return Err(malformed(
            "glyf and loca must both be transformed, or neither",
        ));
    }
    let rebuilt = match glyf {
        Some((e, data)) if e.transformed => {
            let rebuilt = glyf::reconstruct(data, options)?;
            if let Some((loca, _)) = loca
                && rebuilt.loca.len() != loca.orig_length as usize
            {
                return Err(malformed(format!(
                    "the rebuilt loca table is {} bytes, not {}",
                    rebuilt.loca.len(),
                    loca.orig_length
                )));
            }
            Some(rebuilt)
        }
        _ => None,
    };

    let mut tables: Vec<(Tag, Vec<u8>)> = Vec::with_capacity(entries.len());
    for (entry, data) in &raw {
        let table = match (&entry.tag, &rebuilt) {
            (b"glyf", Some(r)) => r.glyf.clone(),
            (b"loca", Some(r)) => r.loca.clone(),
            (b"hmtx", _) if entry.transformed => {
                let hhea = find(b"hhea").map(|(_, d)| d).unwrap_or_default();
                let metrics = Reader::new(hhea.get(34..).unwrap_or_default(), "hhea").u16()?;
                let x_mins = match &rebuilt {
                    Some(r) => r.x_mins.clone(),
                    None => x_mins(&find)?,
                };
                hmtx::reconstruct(data, metrics, &x_mins)?
            }
            _ => data.to_vec(),
        };
        tables.push((entry.tag, table));
    }
    sfnt::write(flavor, tables, options)
}

/// Each glyph's `xMin` from an untransformed `glyf`, through `loca`, `head`
/// and `maxp`: what a transformed `hmtx` takes its side bearings from.
fn x_mins<'a>(find: &impl Fn(&Tag) -> Option<(&'a Entry, &'a [u8])>) -> Result<Vec<i16>, Error> {
    let table = |tag: &Tag| {
        find(tag)
            .map(|(_, d)| d)
            .ok_or_else(|| malformed("the transformed hmtx table needs glyf, loca, head and maxp"))
    };
    let (glyf, loca, head, maxp) = (
        table(b"glyf")?,
        table(b"loca")?,
        table(b"head")?,
        table(b"maxp")?,
    );
    let mut r = Reader::new(head.get(50..).unwrap_or_default(), "head");
    let long = r.i16()? != 0;
    let mut r = Reader::new(maxp.get(4..).unwrap_or_default(), "maxp");
    let count = usize::from(r.u16()?);
    let mut offsets = Reader::new(loca, "loca");
    let next = |r: &mut Reader<'_>| -> Result<usize, Error> {
        Ok(if long {
            r.u32()? as usize
        } else {
            usize::from(r.u16()?) * 2
        })
    };
    let mut start = next(&mut offsets)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let end = next(&mut offsets)?;
        let glyph = glyf
            .get(start..end)
            .ok_or_else(|| malformed("not enough glyf data"))?;
        out.push(match glyph {
            [] => 0,
            [_, _, a, b, _, _, _, _, _, _, ..] => i16::from_be_bytes([*a, *b]),
            _ => return Err(malformed("a glyph is shorter than its header")),
        });
        start = end;
    }
    Ok(out)
}
