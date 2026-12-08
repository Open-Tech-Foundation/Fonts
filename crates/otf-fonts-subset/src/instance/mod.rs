//! Instancing: pinning every axis of a variable font, so it becomes a static
//! font drawn at that position (what hb-subset and fontTools' instancer call
//! a full instance).
//!
//! It runs on the subset, so it touches only the kept glyphs. TrueType
//! outlines get their `gvar` deltas (with inferred points), `cvt ` its `cvar`
//! deltas and the metrics their phantom points; CFF2 outlines are blended and
//! written as a CID-keyed CFF font, which every PDF reader takes, with
//! `HVAR` advances. `MVAR` goes into `OS/2`, `hhea` and `post`; the variation
//! tables are dropped. The arithmetic and rounding follow fontTools'
//! instancer, which `scripts/check-subset.py` compares against
//! (DECISIONS.md D27).
//!
//! What it cannot pin it refuses: `avar` 2, `VARC`, variable vertical
//! metrics, and layout tables whose positions or features vary.

mod cff;
mod glyf;
mod location;
mod tables;

use std::collections::BTreeMap;

use otf_fonts_core::Variations;
use read_fonts::types::Tag as RawTag;
use read_fonts::{FontRef, TableProvider};

use crate::Error;
use location::{Deltas, Location};
use tables::{Metric, be_u16, be_u32, set_i16, set_u16, set_u32};

/// Tables an instance no longer needs: the variation data, and device
/// metrics that were computed for the default instance.
const DROP: [&[u8; 4]; 13] = [
    b"fvar", b"avar", b"gvar", b"cvar", b"HVAR", b"VVAR", b"MVAR", b"STAT", b"hdmx", b"VDMX",
    b"LTSH", b"DSIG", b"CFF2",
];

pub(crate) fn bad(reason: String) -> Error {
    Error::Instance(reason)
}

/// OpenType rounding (fontTools' `otRound`): halves go up.
pub(crate) fn round(v: f64) -> i32 {
    let r = (v + 0.5).floor();
    if r.is_nan() {
        0
    } else {
        // Saturating: `as` clamps to the i32 range.
        r as i32
    }
}

/// Pins every axis of `data`, a variable font, at `variations`. A static
/// font comes back unchanged, unless an axis was asked for.
pub(crate) fn instantiate(data: &[u8], variations: &Variations) -> Result<Vec<u8>, Error> {
    let font = FontRef::new(data).map_err(|e| bad(format!("the subset does not read: {e}")))?;
    let has = |tag: &[u8; 4]| font.table_data(RawTag::new(tag)).is_some();
    if !has(b"fvar") {
        return match variations.settings().first() {
            Some(&(tag, _)) => Err(Error::UnknownAxis(tag)),
            None => Ok(data.to_vec()),
        };
    }
    let location = Location::resolve(&font, variations)?;
    refuse_unsupported(&font)?;

    let mut out: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    for record in font.table_directory().table_records() {
        let tag = record.tag().to_be_bytes();
        if DROP.contains(&&tag) {
            continue;
        }
        if let Some(table) = font.table_data(record.tag()) {
            out.insert(tag, table.as_bytes().to_vec());
        }
    }
    let glyph_count = font
        .maxp()
        .map_err(|e| bad(format!("maxp: {e}")))?
        .num_glyphs();
    let mut hmtx = tables::read_hmtx(&font, glyph_count)?;

    // Outlines, advances and each glyph's bounds.
    let bounds: Vec<Option<[i32; 4]>>;
    if has(b"glyf") {
        let glyf = glyf::instance(&font, &location.coords, &hmtx)?;
        out.insert(*b"glyf", glyf.glyf);
        out.insert(*b"loca", glyf.loca);
        if let Some(head) = out.get_mut(b"head") {
            set_i16(head, 50, i16::from(glyf.long_loca))?;
        }
        hmtx = glyf.metrics;
        bounds = glyf.bounds;
        if let (Some(cvt), Ok(cvar)) = (out.get_mut(b"cvt "), font.cvar()) {
            tables::apply_cvar(cvt, &cvar, &location.coords)?;
        }
    } else {
        apply_hvar(&font, &location.coords, &mut hmtx)?;
        if has(b"CFF2") {
            let name = tables::postscript_name(&font);
            let advances: Vec<u16> = hmtx.iter().map(|m| m.advance).collect();
            let cff = cff::instance(&font, &location.coords, &advances, &name)?;
            out.insert(*b"CFF ", cff.data);
            bounds = cff.bounds;
            if let Some(post) = out.get_mut(b"post") {
                tables::post_v3(post)?;
            }
        } else {
            // CFF outlines do not vary; only the metrics did.
            bounds = vec![None; hmtx.len()];
        }
        // Side bearings follow the outlines (fontTools leaves them).
        for (m, b) in hmtx.iter_mut().zip(&bounds) {
            if let Some([x_min, ..]) = b {
                m.side_bearing = i16::try_from(*x_min).unwrap_or(m.side_bearing);
            }
        }
    }

    // Font-wide values.
    let (hmtx_table, long_count) = tables::write_hmtx(&hmtx);
    out.insert(*b"hmtx", hmtx_table);
    if let Some(hhea) = out.get_mut(b"hhea") {
        tables::recalc_hhea(hhea, &hmtx, &bounds, long_count)?;
    }
    if let Some(head) = out.get_mut(b"head") {
        let [x_min, y_min, x_max, y_max] = bounds
            .iter()
            .flatten()
            .fold(None, |acc: Option<[i32; 4]>, b| {
                Some(match acc {
                    None => *b,
                    Some(a) => [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[2].max(b[2]),
                        a[3].max(b[3]),
                    ],
                })
            })
            .unwrap_or([0; 4]);
        for (offset, v) in [(36, x_min), (38, y_min), (40, x_max), (42, y_max)] {
            set_i16(head, offset, clamp16(v))?;
        }
    }
    if let Ok(mvar) = font.mvar() {
        tables::apply_mvar(&mut out, &mvar, &location.coords)?;
    }
    if let Some(os2) = out.get_mut(b"OS/2") {
        let widths: Vec<f64> = hmtx
            .iter()
            .filter(|m| m.advance > 0)
            .map(|m| f64::from(m.advance))
            .collect();
        let avg = if widths.is_empty() {
            0
        } else {
            round(widths.iter().sum::<f64>() / widths.len() as f64)
        };
        set_i16(os2, 2, clamp16(avg))?;
        let given = |tag: &[u8; 4]| {
            variations
                .settings()
                .iter()
                .any(|(t, _)| t.0 == *tag)
                .then(|| location.user_value(tag))
                .flatten()
        };
        if let Some(wght) = given(b"wght") {
            set_u16(
                os2,
                4,
                u16::try_from(round(wght.clamp(1.0, 1000.0))).unwrap_or(400),
            )?;
        }
        if let Some(wdth) = given(b"wdth") {
            set_u16(os2, 6, width_class(wdth))?;
        }
    }
    if let Some(slnt) = variations
        .settings()
        .iter()
        .any(|(t, _)| t.0 == *b"slnt")
        .then(|| location.user_value(b"slnt"))
        .flatten()
        && let Some(post) = out.get_mut(b"post")
    {
        let angle = slnt.clamp(-90.0, 90.0);
        set_u32(post, 4, round(angle * 65536.0) as u32)?;
    }
    tables::write_font(&out)
}

fn clamp16(v: i32) -> i16 {
    i16::try_from(v.clamp(i32::from(i16::MIN), i32::from(i16::MAX))).unwrap_or(0)
}

/// `OS/2` `usWidthClass` for a `wdth` value, as fontTools maps it.
fn width_class(wdth: f64) -> u16 {
    const MAP: [(f64, f64); 9] = [
        (50.0, 1.0),
        (62.5, 2.0),
        (75.0, 3.0),
        (87.5, 4.0),
        (100.0, 5.0),
        (112.5, 6.0),
        (125.0, 7.0),
        (150.0, 8.0),
        (200.0, 9.0),
    ];
    let v = wdth.clamp(50.0, 200.0);
    let mut class = 5.0;
    for pair in MAP.windows(2) {
        if let [(a, ca), (b, cb)] = pair
            && v >= *a
            && v <= *b
        {
            class = ca + (cb - ca) * (v - a) / (b - a);
            break;
        }
    }
    u16::try_from(round(class)).unwrap_or(5)
}

/// Adds `HVAR` advance deltas to `hmtx`, for fonts without `gvar` (CFF2).
fn apply_hvar(font: &FontRef<'_>, coords: &[f64], hmtx: &mut [Metric]) -> Result<(), Error> {
    let Ok(hvar) = font.hvar() else {
        return Ok(());
    };
    let store = hvar
        .item_variation_store()
        .map_err(|e| bad(format!("HVAR: {e}")))?;
    let deltas = Deltas::new(store, coords)?;
    let mapping = hvar
        .advance_width_mapping()
        .transpose()
        .map_err(|e| bad(format!("HVAR: {e}")))?;
    for (gid, m) in hmtx.iter_mut().enumerate() {
        let gid = u32::try_from(gid).unwrap_or(u32::MAX);
        let (outer, inner) = match &mapping {
            Some(map) => {
                let idx = map.get(gid).map_err(|e| bad(format!("HVAR: {e}")))?;
                (idx.outer, idx.inner)
            }
            None => (0, u16::try_from(gid).unwrap_or(u16::MAX)),
        };
        let delta = round(deltas.delta(outer, inner)?);
        let advance = (i32::from(m.advance) + delta).clamp(0, i32::from(u16::MAX));
        m.advance = u16::try_from(advance).unwrap_or(0);
    }
    Ok(())
}

/// Refuses variation data this instancer cannot pin, rather than leaving it
/// to vary at the default position.
fn refuse_unsupported(font: &FontRef<'_>) -> Result<(), Error> {
    let table = |tag: &[u8; 4]| font.table_data(RawTag::new(tag)).map(|d| d.as_bytes());
    if table(b"VARC").is_some() {
        return Err(bad("variable composites (VARC) are not supported".into()));
    }
    if table(b"vmtx").is_some() && (table(b"glyf").is_some() || table(b"VVAR").is_some()) {
        return Err(bad(
            "variable vertical metrics (vmtx) are not supported".into()
        ));
    }
    let nonzero32 = |data: &[u8], at: usize| be_u32(data, at).is_some_and(|v| v != 0);
    if let Some(gdef) = table(b"GDEF")
        && be_u16(gdef, 0) == Some(1)
        && be_u16(gdef, 2).is_some_and(|minor| minor >= 3)
        && nonzero32(gdef, 14)
    {
        return Err(layout_varies("GDEF"));
    }
    for tag in [b"GSUB", b"GPOS"] {
        if let Some(t) = table(tag)
            && be_u16(t, 0) == Some(1)
            && be_u16(t, 2).is_some_and(|minor| minor >= 1)
            && nonzero32(t, 10)
        {
            return Err(layout_varies(if tag == b"GSUB" { "GSUB" } else { "GPOS" }));
        }
    }
    if let Some(base) = table(b"BASE")
        && be_u16(base, 2).is_some_and(|minor| minor >= 1)
        && nonzero32(base, 8)
    {
        return Err(layout_varies("BASE"));
    }
    if let Some(colr) = table(b"COLR")
        && be_u16(colr, 0).is_some_and(|v| v >= 1)
        && (nonzero32(colr, 26) || nonzero32(colr, 30))
    {
        return Err(bad("variable color glyphs (COLR) are not supported".into()));
    }
    Ok(())
}

fn layout_varies(table: &str) -> Error {
    bad(format!(
        "the {table} table varies; instance without keeping the layout tables"
    ))
}
