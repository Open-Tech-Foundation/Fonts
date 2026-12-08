//! Reading and patching the plain tables of an instance, and writing the
//! font file.

use std::collections::BTreeMap;

use read_fonts::tables::cvar::Cvar;
use read_fonts::tables::mvar::Mvar;
use read_fonts::types::NameId;
use read_fonts::{FontRef, TableProvider};

use super::location::{Deltas, tuple_scalar};
use super::{bad, round};
use crate::Error;

pub(crate) fn be_u16(data: &[u8], at: usize) -> Option<u16> {
    let b = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes([*b.first()?, *b.get(1)?]))
}

pub(crate) fn be_i16(data: &[u8], at: usize) -> Option<i16> {
    be_u16(data, at).map(|v| v as i16)
}

pub(crate) fn be_u32(data: &[u8], at: usize) -> Option<u32> {
    let b = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([
        *b.first()?,
        *b.get(1)?,
        *b.get(2)?,
        *b.get(3)?,
    ]))
}

fn set(data: &mut [u8], at: usize, bytes: &[u8]) -> Result<(), Error> {
    data.get_mut(at..at + bytes.len())
        .ok_or_else(|| bad(format!("a table is too short for offset {at}")))?
        .copy_from_slice(bytes);
    Ok(())
}

pub(crate) fn set_u16(data: &mut [u8], at: usize, v: u16) -> Result<(), Error> {
    set(data, at, &v.to_be_bytes())
}

pub(crate) fn set_i16(data: &mut [u8], at: usize, v: i16) -> Result<(), Error> {
    set(data, at, &v.to_be_bytes())
}

pub(crate) fn set_u32(data: &mut [u8], at: usize, v: u32) -> Result<(), Error> {
    set(data, at, &v.to_be_bytes())
}

/// A glyph's horizontal metrics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Metric {
    pub advance: u16,
    pub side_bearing: i16,
}

/// Every glyph's `hmtx` entry.
pub(crate) fn read_hmtx(font: &FontRef<'_>, glyph_count: u16) -> Result<Vec<Metric>, Error> {
    let hhea = font
        .table_data(read_fonts::types::Tag::new(b"hhea"))
        .ok_or_else(|| bad("no hhea table".into()))?;
    let long = usize::from(be_u16(hhea.as_bytes(), 34).unwrap_or(0));
    let hmtx = font
        .table_data(read_fonts::types::Tag::new(b"hmtx"))
        .ok_or_else(|| bad("no hmtx table".into()))?;
    let hmtx = hmtx.as_bytes();
    if long == 0 {
        return Err(bad("hhea has no horizontal metrics".into()));
    }
    let mut out = Vec::with_capacity(usize::from(glyph_count));
    let mut last_advance = 0;
    for gid in 0..usize::from(glyph_count) {
        let (advance, side_bearing) = if gid < long {
            (be_u16(hmtx, gid * 4), be_i16(hmtx, gid * 4 + 2))
        } else {
            (
                Some(last_advance),
                be_i16(hmtx, long * 4 + (gid - long) * 2),
            )
        };
        let advance = advance.ok_or_else(|| bad("hmtx is too short".into()))?;
        last_advance = advance;
        out.push(Metric {
            advance,
            // A truncated side bearing array reads as zero, as FreeType does.
            side_bearing: side_bearing.unwrap_or(0),
        });
    }
    Ok(out)
}

/// `hmtx` with trailing equal advances folded; returns the table and its
/// number of long metrics.
pub(crate) fn write_hmtx(metrics: &[Metric]) -> (Vec<u8>, u16) {
    let mut long = metrics.len();
    while long > 1
        && metrics.get(long - 2).map(|m| m.advance) == metrics.get(long - 1).map(|m| m.advance)
    {
        long -= 1;
    }
    let mut out = Vec::with_capacity(long * 4 + (metrics.len() - long) * 2);
    for (i, m) in metrics.iter().enumerate() {
        if i < long {
            out.extend_from_slice(&m.advance.to_be_bytes());
        }
        out.extend_from_slice(&m.side_bearing.to_be_bytes());
    }
    (out, u16::try_from(long).unwrap_or(u16::MAX))
}

/// `hhea`'s extents, recalculated as fontTools does on saving.
pub(crate) fn recalc_hhea(
    hhea: &mut [u8],
    metrics: &[Metric],
    bounds: &[Option<[i32; 4]>],
    long_count: u16,
) -> Result<(), Error> {
    let advance_max = metrics.iter().map(|m| m.advance).max().unwrap_or(0);
    let (mut min_lsb, mut min_rsb, mut max_extent) = (i32::MAX, i32::MAX, i32::MIN);
    for (m, b) in metrics.iter().zip(bounds) {
        if let Some([x_min, _, x_max, _]) = b {
            let width = x_max - x_min;
            let lsb = i32::from(m.side_bearing);
            min_lsb = min_lsb.min(lsb);
            min_rsb = min_rsb.min(i32::from(m.advance) - lsb - width);
            max_extent = max_extent.max(lsb + width);
        }
    }
    if max_extent == i32::MIN {
        (min_lsb, min_rsb, max_extent) = (0, 0, 0);
    }
    set_u16(hhea, 10, advance_max)?;
    set_i16(hhea, 12, super::clamp16(min_lsb))?;
    set_i16(hhea, 14, super::clamp16(min_rsb))?;
    set_i16(hhea, 16, super::clamp16(max_extent))?;
    set_u16(hhea, 34, long_count)
}

/// Adds `cvar`'s deltas to the control values.
pub(crate) fn apply_cvar(cvt: &mut [u8], cvar: &Cvar<'_>, coords: &[f64]) -> Result<(), Error> {
    let count = cvt.len() / 2;
    let axis_count = u16::try_from(coords.len()).unwrap_or(0);
    let variations = cvar
        .variation_data(axis_count)
        .ok_or_else(|| bad("cvar does not read".into()))?;
    let mut deltas = vec![0.0; count];
    for tuple in variations.tuples() {
        let scalar = tuple_scalar(coords, &tuple.peak(), intermediate(&tuple));
        if scalar == 0.0 {
            continue;
        }
        for delta in tuple.deltas() {
            if let Some(d) = deltas.get_mut(usize::from(delta.position)) {
                *d += scalar * f64::from(delta.value);
            }
        }
    }
    for (i, d) in deltas.iter().enumerate() {
        if *d != 0.0 {
            let v = be_i16(cvt, i * 2).unwrap_or(0);
            set_i16(cvt, i * 2, super::clamp16(i32::from(v) + round(*d)))?;
        }
    }
    Ok(())
}

pub(crate) fn intermediate<'a, T>(
    tuple: &read_fonts::tables::variations::TupleVariation<'a, T>,
) -> Option<(
    read_fonts::tables::variations::Tuple<'a>,
    read_fonts::tables::variations::Tuple<'a>,
)>
where
    T: read_fonts::tables::variations::TupleDelta,
{
    Some((tuple.intermediate_start()?, tuple.intermediate_end()?))
}

/// Where each `MVAR` tag's value lives: table, offset, and whether it is
/// unsigned. The tags fontTools applies (`gasp` ranges are not).
const MVAR_FIELDS: [(&[u8; 4], &[u8; 4], usize, bool); 28] = [
    (b"hasc", b"OS/2", 68, false),
    (b"hdsc", b"OS/2", 70, false),
    (b"hlgp", b"OS/2", 72, false),
    (b"hcla", b"OS/2", 74, true),
    (b"hcld", b"OS/2", 76, true),
    (b"vasc", b"vhea", 4, false),
    (b"vdsc", b"vhea", 6, false),
    (b"vlgp", b"vhea", 8, false),
    (b"hcrs", b"hhea", 18, false),
    (b"hcrn", b"hhea", 20, false),
    (b"hcof", b"hhea", 22, false),
    (b"vcrs", b"vhea", 18, false),
    (b"vcrn", b"vhea", 20, false),
    (b"vcof", b"vhea", 22, false),
    (b"xhgt", b"OS/2", 86, false),
    (b"cpht", b"OS/2", 88, false),
    (b"sbxs", b"OS/2", 10, false),
    (b"sbys", b"OS/2", 12, false),
    (b"sbxo", b"OS/2", 14, false),
    (b"sbyo", b"OS/2", 16, false),
    (b"spxs", b"OS/2", 18, false),
    (b"spys", b"OS/2", 20, false),
    (b"spxo", b"OS/2", 22, false),
    (b"spyo", b"OS/2", 24, false),
    (b"strs", b"OS/2", 26, false),
    (b"stro", b"OS/2", 28, false),
    (b"unds", b"post", 10, false),
    (b"undo", b"post", 8, false),
];

/// Applies `MVAR` deltas. When `hhea`'s ascender, descender and line gap
/// equal `OS/2`'s typographic ones, they follow them (fontTools does this:
/// `MVAR` has no tags for `hhea`'s).
pub(crate) fn apply_mvar(
    tables: &mut BTreeMap<[u8; 4], Vec<u8>>,
    mvar: &Mvar<'_>,
    coords: &[f64],
) -> Result<(), Error> {
    let Some(store) = mvar.item_variation_store() else {
        return Ok(());
    };
    let store = store.map_err(|e| bad(format!("MVAR: {e}")))?;
    let deltas = Deltas::new(store, coords)?;
    let typo = |t: &BTreeMap<[u8; 4], Vec<u8>>, table: &[u8; 4], at: [usize; 3]| {
        t.get(table).map(|d| at.map(|o| be_i16(d, o)))
    };
    let os2_before = typo(tables, b"OS/2", [68, 70, 72]);
    let synced = os2_before.is_some() && os2_before == typo(tables, b"hhea", [4, 6, 8]);
    for record in mvar.value_records().iter() {
        let record = record.map_err(|e| bad(format!("MVAR: {e}")))?;
        let tag = record.value_tag().to_be_bytes();
        let Some(&(_, table, at, unsigned)) = MVAR_FIELDS.iter().find(|f| *f.0 == tag) else {
            continue;
        };
        let delta = round(deltas.delta(
            record.delta_set_outer_index(),
            record.delta_set_inner_index(),
        )?);
        if delta == 0 {
            continue;
        }
        let Some(data) = tables.get_mut(table) else {
            continue;
        };
        if unsigned {
            let Some(v) = be_u16(data, at) else { continue };
            let v = (i32::from(v) + delta).clamp(0, i32::from(u16::MAX));
            set_u16(data, at, u16::try_from(v).unwrap_or(0))?;
        } else {
            let Some(v) = be_i16(data, at) else { continue };
            set_i16(data, at, super::clamp16(i32::from(v) + delta))?;
        }
    }
    if synced {
        let after = typo(tables, b"OS/2", [68, 70, 72]);
        if after != os2_before
            && let (Some(values), Some(hhea)) = (after, tables.get_mut(b"hhea"))
        {
            for (v, at) in values.into_iter().zip([4, 6, 8]) {
                if let Some(v) = v {
                    set_i16(hhea, at, v)?;
                }
            }
        }
    }
    Ok(())
}

/// `post` version 3 (no glyph names), as a CFF font's must be: the names of
/// a version 2 table would not match the CID-keyed CFF written for it.
pub(crate) fn post_v3(post: &mut Vec<u8>) -> Result<(), Error> {
    if post.len() < 32 {
        return Err(bad("post is too short".into()));
    }
    post.truncate(32);
    set_u32(post, 0, 0x0003_0000)
}

/// The PostScript name for a CFF font's Name INDEX: name ID 6, limited to
/// the characters PostScript names allow.
pub(crate) fn postscript_name(font: &FontRef<'_>) -> String {
    let name = font.name().ok().and_then(|name| {
        name.name_record()
            .iter()
            .filter(|r| r.name_id() == NameId::POSTSCRIPT_NAME)
            .find_map(|r| {
                r.string(name.string_data())
                    .ok()
                    .map(|s| s.chars().collect::<String>())
            })
    });
    let clean: String = name
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_graphic() && !"[](){}<>/%".contains(*c))
        .take(63)
        .collect();
    if clean.is_empty() {
        "Instance".to_owned()
    } else {
        clean
    }
}

/// Writes a font file: tables in tag order, 4-byte aligned, with checksums
/// and `head`'s checksum adjustment.
pub(crate) fn write_font(tables: &BTreeMap<[u8; 4], Vec<u8>>) -> Result<Vec<u8>, Error> {
    let num_tables = u16::try_from(tables.len()).map_err(|_| bad("too many tables".into()))?;
    let flavor: u32 = if tables.contains_key(b"CFF ") {
        0x4F54_544F
    } else {
        0x0001_0000
    };
    let mut entry_selector = 0u16;
    while (2u32 << entry_selector) <= u32::from(num_tables) {
        entry_selector += 1;
    }
    let search_range = (1u16 << entry_selector).saturating_mul(16);
    let range_shift = num_tables.saturating_mul(16).saturating_sub(search_range);

    let mut out = Vec::new();
    out.extend_from_slice(&flavor.to_be_bytes());
    for v in [num_tables, search_range, entry_selector, range_shift] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    let mut offset = 12 + 16 * tables.len();
    let mut head_at = None;
    let mut body = Vec::new();
    for (tag, data) in tables {
        let mut data = data.clone();
        if tag == b"head" {
            set_u32(&mut data, 8, 0)?;
            head_at = Some(offset);
        }
        out.extend_from_slice(tag);
        out.extend_from_slice(&checksum(&data).to_be_bytes());
        out.extend_from_slice(
            &u32::try_from(offset)
                .map_err(|_| bad("font too large".into()))?
                .to_be_bytes(),
        );
        out.extend_from_slice(
            &u32::try_from(data.len())
                .map_err(|_| bad("table too large".into()))?
                .to_be_bytes(),
        );
        let padded = data.len().div_ceil(4) * 4;
        offset += padded;
        body.extend_from_slice(&data);
        body.resize(body.len() + padded - data.len(), 0);
    }
    out.extend_from_slice(&body);
    if let Some(at) = head_at {
        let adjustment = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
        set_u32(&mut out, at + 8, adjustment)?;
    }
    Ok(out)
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0u8; 4];
        for (w, b) in word.iter_mut().zip(chunk) {
            *w = *b;
        }
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmtx_folds_trailing_advances() {
        let m = |advance, side_bearing| Metric {
            advance,
            side_bearing,
        };
        let (data, long) = write_hmtx(&[m(500, 1), m(600, 2), m(600, 3), m(600, -4)]);
        assert_eq!(long, 2);
        assert_eq!(data, [1, 244, 0, 1, 2, 88, 0, 2, 0, 3, 255, 252]);
        let (_, long) = write_hmtx(&[m(500, 0)]);
        assert_eq!(long, 1);
    }

    #[test]
    fn checksums_pad_with_zeros() {
        assert_eq!(checksum(&[0, 0, 0, 1, 0, 0, 0, 2]), 3);
        assert_eq!(checksum(&[1]), 0x0100_0000);
    }
}
