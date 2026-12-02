//! Rebuilding `glyf` and `loca` from WOFF2's transformed `glyf` (WOFF2
//! §5.1), glyph by glyph as fontTools' `WOFF2GlyfTable` decodes and then
//! compiles them, so the bytes match fontTools':
//!
//! - simple glyphs: flags packed greedily (a short form wherever the delta
//!   fits, a repeat count from the third equal flag on);
//! - composite glyphs: argument and scale formats chosen afresh from the
//!   values, instructions flagged on the last component only;
//! - glyphs padded to even lengths when that lets offsets fit 16 bits;
//! - `loca` in the format the transform names.

use crate::error::malformed;
use crate::read::Reader;
use crate::{Error, Options};

/// Simple glyph flags.
const ON_CURVE: u8 = 0x01;
const X_SHORT: u8 = 0x02;
const Y_SHORT: u8 = 0x04;
const REPEAT: u8 = 0x08;
const X_SAME: u8 = 0x10;
const Y_SAME: u8 = 0x20;
const OVERLAP_SIMPLE: u8 = 0x40;

/// Composite glyph flags.
const ARG_1_AND_2_ARE_WORDS: u16 = 0x0001;
const ARGS_ARE_XY_VALUES: u16 = 0x0002;
const WE_HAVE_A_SCALE: u16 = 0x0008;
const MORE_COMPONENTS: u16 = 0x0020;
const WE_HAVE_AN_X_AND_Y_SCALE: u16 = 0x0040;
const WE_HAVE_A_TWO_BY_TWO: u16 = 0x0080;
const WE_HAVE_INSTRUCTIONS: u16 = 0x0100;
/// The flags kept from the font; the rest are recomputed.
const KEPT: u16 = 0x0004 | 0x0010 | 0x0200 | 0x0400 | 0x0800 | 0x1000;

/// The rebuilt tables, and each glyph's `xMin` for a transformed `hmtx`.
#[derive(Debug)]
pub(crate) struct Rebuilt {
    pub(crate) glyf: Vec<u8>,
    pub(crate) loca: Vec<u8>,
    pub(crate) x_mins: Vec<i16>,
}

/// The transform's streams.
struct Streams<'a> {
    num_glyphs: u16,
    n_points: Reader<'a>,
    flags: Reader<'a>,
    glyphs: Reader<'a>,
    composites: Reader<'a>,
    bbox_bitmap: &'a [u8],
    bboxes: Reader<'a>,
    instructions: Reader<'a>,
    overlap_bitmap: Option<&'a [u8]>,
}

fn bit(bitmap: &[u8], glyph: usize) -> bool {
    bitmap
        .get(glyph >> 3)
        .is_some_and(|byte| byte & (0x80 >> (glyph & 7)) != 0)
}

pub(crate) fn reconstruct(data: &[u8], options: &Options) -> Result<Rebuilt, Error> {
    let mut r = Reader::new(data, "transformed glyf");
    let _version = r.u16()?;
    let option_flags = r.u16()?;
    let num_glyphs = r.u16()?;
    let index_format = r.u16()?;
    let mut sizes = [0usize; 7];
    for size in &mut sizes {
        *size = r.u32()? as usize;
    }
    let [
        contours,
        points,
        flags,
        glyphs,
        composites,
        bboxes,
        instructions,
    ] = sizes;
    let contours = r.bytes(contours)?;
    let n_points = Reader::new(r.bytes(points)?, "glyf nPoints stream");
    let flags = Reader::new(r.bytes(flags)?, "glyf flag stream");
    let glyphs = Reader::new(r.bytes(glyphs)?, "glyf glyph stream");
    let composites = Reader::new(r.bytes(composites)?, "glyf composite stream");
    let bboxes = r.bytes(bboxes)?;
    let instructions = Reader::new(r.bytes(instructions)?, "glyf instruction stream");
    let overlap_bitmap = if option_flags & 1 != 0 {
        Some(r.bytes(usize::from(num_glyphs).div_ceil(8))?)
    } else {
        None
    };
    if !r.is_empty() {
        return Err(malformed(
            "the transformed glyf table is longer than its streams",
        ));
    }
    let bitmap_len = usize::from(num_glyphs).div_ceil(32) * 4;
    let (bbox_bitmap, bboxes) = bboxes
        .split_at_checked(bitmap_len)
        .ok_or_else(|| malformed("the glyf bbox stream is shorter than its bitmap"))?;
    if contours.len() != 2 * usize::from(num_glyphs) {
        return Err(malformed(
            "the glyf nContour stream does not match numGlyphs",
        ));
    }
    let mut s = Streams {
        num_glyphs,
        n_points,
        flags,
        glyphs,
        composites,
        bbox_bitmap,
        bboxes: Reader::new(bboxes, "glyf bbox stream"),
        instructions,
        overlap_bitmap,
    };

    let mut contours = Reader::new(contours, "glyf nContour stream");
    let mut compiled: Vec<Vec<u8>> = Vec::with_capacity(usize::from(num_glyphs));
    let mut x_mins = Vec::with_capacity(usize::from(num_glyphs));
    let mut total: usize = 0;
    for glyph in 0..usize::from(num_glyphs) {
        let n = contours.i16()?;
        let (data, x_min) = match n {
            0 => (Vec::new(), 0),
            -1 => composite(&mut s, glyph)?,
            1.. => simple(&mut s, glyph, n)?,
            _ => return Err(malformed(format!("glyph {glyph} has {n} contours"))),
        };
        total += data.len();
        if total > options.max_size {
            return Err(Error::TooLarge {
                size: total as u64,
                limit: options.max_size as u64,
            });
        }
        compiled.push(data);
        x_mins.push(x_min);
    }

    // fontTools' padding 1: pad odd glyphs to even lengths when that lets
    // the offsets fit a short loca.
    if total < 0x20000 {
        let odd = compiled.iter().filter(|g| g.len() % 2 == 1).count();
        if odd > 0 && total + odd < 0x20000 {
            for g in compiled.iter_mut().filter(|g| g.len() % 2 == 1) {
                g.push(0);
            }
        }
    }
    let mut offsets = Vec::with_capacity(compiled.len() + 1);
    let mut glyf = Vec::with_capacity(total + compiled.len());
    for g in &compiled {
        offsets.push(glyf.len());
        glyf.extend_from_slice(g);
    }
    offsets.push(glyf.len());
    let loca = if index_format == 0 {
        if glyf.len() >= 0x20000 {
            return Err(malformed("short loca offsets cannot reach past 128 KiB"));
        }
        if offsets.iter().any(|o| o % 2 == 1) {
            return Err(malformed("short loca offsets must be even"));
        }
        offsets
            .iter()
            .flat_map(|o| ((o / 2) as u16).to_be_bytes())
            .collect()
    } else {
        offsets
            .iter()
            .flat_map(|o| (*o as u32).to_be_bytes())
            .collect()
    };
    if glyf.is_empty() {
        // All glyphs empty: one zero byte, as fontTools writes for OTS.
        glyf.push(0);
    }
    Ok(Rebuilt { glyf, loca, x_mins })
}

fn simple(s: &mut Streams<'_>, glyph: usize, contours: i16) -> Result<(Vec<u8>, i16), Error> {
    // Contour ends.
    let mut end_points = Vec::with_capacity(contours as usize);
    let mut end: i32 = -1;
    for _ in 0..contours {
        end += i32::from(s.n_points.u255()?);
        let point = u16::try_from(end).map_err(|_| {
            malformed(format!(
                "glyph {glyph} has an empty first contour or too many points"
            ))
        })?;
        end_points.push(point);
    }
    let count = end as usize + 1;

    // Points: a flag byte each, then 1–4 bytes of deltas (WOFF2 §5.2's
    // triplet encoding).
    let flag_bytes = s.flags.bytes(count)?;
    let mut flags = Vec::with_capacity(count);
    let mut deltas = Vec::with_capacity(count);
    let (mut x, mut y) = (0i32, 0i32);
    let (mut x_min, mut y_min, mut x_max, mut y_max) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for &byte in flag_bytes {
        let on_curve = byte >> 7 == 0;
        let f = byte & 0x7F;
        let sign = |bit: u8, value: i32| if bit & 1 != 0 { value } else { -value };
        let g = &mut s.glyphs;
        let (dx, dy) = match f {
            0..10 => (0, sign(f, (i32::from(f & 14) << 7) + i32::from(g.u8()?))),
            10..20 => (
                sign(f, (i32::from((f - 10) & 14) << 7) + i32::from(g.u8()?)),
                0,
            ),
            20..84 => {
                let b0 = i32::from(f - 20);
                let b1 = i32::from(g.u8()?);
                (
                    sign(f, 1 + (b0 & 0x30) + (b1 >> 4)),
                    sign(f >> 1, 1 + ((b0 & 0x0C) << 2) + (b1 & 0x0F)),
                )
            }
            84..120 => {
                let b0 = i32::from(f - 84);
                let (b1, b2) = (i32::from(g.u8()?), i32::from(g.u8()?));
                (
                    sign(f, 1 + ((b0 / 12) << 8) + b1),
                    sign(f >> 1, 1 + (((b0 % 12) >> 2) << 8) + b2),
                )
            }
            120..124 => {
                let [b1, b2, b3] = g.array::<3>()?.map(i32::from);
                (
                    sign(f, (b1 << 4) + (b2 >> 4)),
                    sign(f >> 1, ((b2 & 0x0F) << 8) + b3),
                )
            }
            _ => {
                let [b1, b2, b3, b4] = g.array::<4>()?.map(i32::from);
                (sign(f, (b1 << 8) + b2), sign(f >> 1, (b3 << 8) + b4))
            }
        };
        x += dx;
        y += dy;
        (x_min, y_min, x_max, y_max) = (x_min.min(x), y_min.min(y), x_max.max(x), y_max.max(y));
        flags.push(if on_curve { ON_CURVE } else { 0 });
        deltas.push((dx, dy));
    }

    let instructions = instructions(s)?;
    if let (Some(bitmap), Some(first)) = (s.overlap_bitmap, flags.first_mut())
        && bit(bitmap, glyph)
    {
        *first |= OVERLAP_SIMPLE;
    }
    let bbox = if bit(s.bbox_bitmap, glyph) {
        bbox(s)?
    } else {
        let fit = |v: i32| {
            i16::try_from(v)
                .map_err(|_| malformed(format!("glyph {glyph} is outside 16-bit coordinates")))
        };
        [fit(x_min)?, fit(y_min)?, fit(x_max)?, fit(y_max)?]
    };

    // fontTools' Glyph.compile, compileDeltasGreedy.
    let mut out = header(contours, bbox);
    for point in &end_points {
        out.extend_from_slice(&point.to_be_bytes());
    }
    push_instructions(&mut out, instructions);
    let mut packed_flags: Vec<u8> = Vec::with_capacity(count);
    let mut xs = Vec::with_capacity(count);
    let mut ys = Vec::with_capacity(count);
    let mut last: Option<u8> = None;
    let mut repeat = 0u8;
    for (&base, &(dx, dy)) in flags.iter().zip(&deltas) {
        let mut flag = base;
        flag |= coordinate(dx, X_SHORT, X_SAME, &mut xs, glyph)?;
        flag |= coordinate(dy, Y_SHORT, Y_SAME, &mut ys, glyph)?;
        if last == Some(flag) && repeat != 255 {
            repeat += 1;
            if repeat == 1 {
                packed_flags.push(flag);
            } else if let [.., f, n] = packed_flags.as_mut_slice() {
                *f = flag | REPEAT;
                *n = repeat;
            }
        } else {
            repeat = 0;
            packed_flags.push(flag);
        }
        last = Some(flag);
    }
    out.extend_from_slice(&packed_flags);
    out.extend_from_slice(&xs);
    out.extend_from_slice(&ys);
    Ok((out, bbox[0]))
}

/// One coordinate delta, in its shortest form; returns the flag bits.
fn coordinate(d: i32, short: u8, same: u8, out: &mut Vec<u8>, glyph: usize) -> Result<u8, Error> {
    Ok(match d {
        0 => same,
        1..=255 => {
            out.push(d as u8);
            short | same
        }
        -255..=-1 => {
            out.push((-d) as u8);
            short
        }
        _ => {
            let d = i16::try_from(d)
                .map_err(|_| malformed(format!("glyph {glyph} has a delta outside 16 bits")))?;
            out.extend_from_slice(&d.to_be_bytes());
            0
        }
    })
}

/// How a component is placed.
enum Args {
    Points(u16, u16),
    Offset(i16, i16),
}

struct Component {
    flags: u16,
    glyph: u16,
    args: Args,
    /// The 2×2 matrix in F2Dot14, if any.
    transform: Option<[i16; 4]>,
}

fn composite(s: &mut Streams<'_>, glyph: usize) -> Result<(Vec<u8>, i16), Error> {
    let mut components = Vec::new();
    let mut have_instructions = false;
    loop {
        let c = &mut s.composites;
        let flags = c.u16()?;
        let id = c.u16()?;
        if id >= s.num_glyphs {
            return Err(malformed(format!(
                "glyph {glyph} uses glyph {id}, past the last"
            )));
        }
        let args = match (
            flags & ARG_1_AND_2_ARE_WORDS != 0,
            flags & ARGS_ARE_XY_VALUES != 0,
        ) {
            (true, true) => Args::Offset(c.i16()?, c.i16()?),
            (true, false) => Args::Points(c.u16()?, c.u16()?),
            (false, true) => Args::Offset(c.i8()?.into(), c.i8()?.into()),
            (false, false) => Args::Points(c.u8()?.into(), c.u8()?.into()),
        };
        let transform = if flags & WE_HAVE_A_SCALE != 0 {
            let v = c.i16()?;
            Some([v, 0, 0, v])
        } else if flags & WE_HAVE_AN_X_AND_Y_SCALE != 0 {
            let (a, d) = (c.i16()?, c.i16()?);
            Some([a, 0, 0, d])
        } else if flags & WE_HAVE_A_TWO_BY_TWO != 0 {
            Some([c.i16()?, c.i16()?, c.i16()?, c.i16()?])
        } else {
            None
        };
        have_instructions |= flags & WE_HAVE_INSTRUCTIONS != 0;
        components.push(Component {
            flags: flags & KEPT,
            glyph: id,
            args,
            transform,
        });
        if flags & MORE_COMPONENTS == 0 {
            break;
        }
    }
    let instructions = if have_instructions {
        Some(instructions(s)?)
    } else {
        None
    };
    if !bit(s.bbox_bitmap, glyph) {
        return Err(malformed(format!(
            "composite glyph {glyph} has no bounding box"
        )));
    }
    let bbox = bbox(s)?;

    // fontTools' GlyphComponent.compile.
    let mut out = header(-1, bbox);
    let last = components.len().saturating_sub(1);
    for (i, c) in components.iter().enumerate() {
        let mut flags = c.flags;
        if i != last {
            flags |= MORE_COMPONENTS;
        } else if instructions.is_some() {
            flags |= WE_HAVE_INSTRUCTIONS;
        }
        let mut body = Vec::with_capacity(12);
        match c.args {
            Args::Points(a, b) => match (u8::try_from(a), u8::try_from(b)) {
                (Ok(a), Ok(b)) => body.extend_from_slice(&[a, b]),
                _ => {
                    flags |= ARG_1_AND_2_ARE_WORDS;
                    body.extend_from_slice(&a.to_be_bytes());
                    body.extend_from_slice(&b.to_be_bytes());
                }
            },
            Args::Offset(x, y) => {
                flags |= ARGS_ARE_XY_VALUES;
                match (i8::try_from(x), i8::try_from(y)) {
                    (Ok(x), Ok(y)) => body.extend_from_slice(&[x as u8, y as u8]),
                    _ => {
                        flags |= ARG_1_AND_2_ARE_WORDS;
                        body.extend_from_slice(&x.to_be_bytes());
                        body.extend_from_slice(&y.to_be_bytes());
                    }
                }
            }
        }
        let values: &[i16] = match &c.transform {
            None => &[],
            Some([a, b, cc, d]) if *b != 0 || *cc != 0 => {
                flags |= WE_HAVE_A_TWO_BY_TWO;
                &[*a, *b, *cc, *d]
            }
            Some([a, _, _, d]) if a != d => {
                flags |= WE_HAVE_AN_X_AND_Y_SCALE;
                &[*a, *d]
            }
            Some([a, ..]) => {
                flags |= WE_HAVE_A_SCALE;
                &[*a]
            }
        };
        for v in values {
            body.extend_from_slice(&v.to_be_bytes());
        }
        out.extend_from_slice(&flags.to_be_bytes());
        out.extend_from_slice(&c.glyph.to_be_bytes());
        out.extend_from_slice(&body);
    }
    if let Some(instructions) = instructions {
        push_instructions(&mut out, instructions);
    }
    Ok((out, bbox[0]))
}

/// A glyph's instructions: a 255UInt16 length in the glyph stream, the
/// bytes in the instruction stream.
fn instructions<'a>(s: &mut Streams<'a>) -> Result<&'a [u8], Error> {
    let len = s.glyphs.u255()?;
    s.instructions.bytes(usize::from(len))
}

fn push_instructions(out: &mut Vec<u8>, instructions: &[u8]) {
    // At most 65535 bytes: the length came from a 255UInt16.
    out.extend_from_slice(&(instructions.len() as u16).to_be_bytes());
    out.extend_from_slice(instructions);
}

fn bbox(s: &mut Streams<'_>) -> Result<[i16; 4], Error> {
    let b = &mut s.bboxes;
    Ok([b.i16()?, b.i16()?, b.i16()?, b.i16()?])
}

fn header(contours: i16, bbox: [i16; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&contours.to_be_bytes());
    for v in bbox {
        out.extend_from_slice(&v.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    /// A transformed glyf table from its streams.
    fn transformed(num_glyphs: u16, index_format: u16, streams: [&[u8]; 7]) -> Vec<u8> {
        let mut out = Vec::new();
        for v in [0u16, 0, num_glyphs, index_format] {
            out.extend_from_slice(&v.to_be_bytes());
        }
        for s in streams {
            out.extend_from_slice(&(s.len() as u32).to_be_bytes());
        }
        for s in streams {
            out.extend_from_slice(s);
        }
        out
    }

    #[test]
    fn a_triangle_rebuilds_with_computed_bounds() {
        // One contour: (0,0), (100,0), (50,-300). Triplet flags: 1 is dy=+b;
        // 11 is dx=+b; 88 is dx=-(1+b1), dy=-(257+b2). Then an instruction
        // length of 0.
        let t = transformed(
            1,
            0,
            [
                &[0, 1],
                &[3],
                &[1, 11, 88],
                &[0, 100, 49, 43, 0],
                &[],
                &[0; 4],
                &[],
            ],
        );
        let r = reconstruct(&t, &Options::default()).unwrap();
        // Header with the computed bbox (0,-300)-(100,0); end point 2; no
        // instructions.
        let mut want = vec![0, 1, 0, 0, 0xFE, 0xD4, 0, 100, 0, 0, 0, 2, 0, 0];
        // Flags: both same (0x31); x short positive, y same (0x33); x short
        // negative, y a word (0x03). Then xs, ys, and a pad byte.
        want.extend_from_slice(&[0x31, 0x33, 0x03, 100, 50, 0xFE, 0xD4, 0]);
        assert_eq!(r.glyf, want);
        assert_eq!(r.x_mins, [0]);
        // 21 bytes padded to 22 so the offsets fit a short loca.
        assert_eq!(r.loca, [0, 0, 0, 11]);
    }

    #[test]
    fn repeated_flags_follow_fonttools() {
        // Five points, each (0,+1): one flag and a repeat count of 4.
        let t = transformed(
            1,
            1,
            [
                &[0, 1],
                &[5],
                &[1; 5],
                &[1, 1, 1, 1, 1, 0],
                &[],
                &[0; 4],
                &[],
            ],
        );
        let r = reconstruct(&t, &Options::default()).unwrap();
        // On curve, x same, y short positive; then five ys and a pad byte.
        let f = ON_CURVE | X_SAME | Y_SHORT | Y_SAME;
        assert_eq!(&r.glyf[14..], &[f | REPEAT, 4, 1, 1, 1, 1, 1, 0]);
        // Two equal flags are written twice: a repeat costs as much.
        let t = transformed(
            1,
            1,
            [&[0, 1], &[2], &[1; 2], &[1, 1, 0], &[], &[0; 4], &[]],
        );
        let r = reconstruct(&t, &Options::default()).unwrap();
        assert_eq!(&r.glyf[14..16], &[f, f]);
        let t = transformed(
            1,
            1,
            [
                &[0, 1],
                &[5],
                &[1; 5],
                &[1, 1, 1, 1, 1, 0],
                &[],
                &[0; 4],
                &[],
            ],
        );
        let r = reconstruct(&t, &Options::default()).unwrap();
        assert_eq!(r.loca, [0, 0, 0, 0, 0, 0, 0, 22]);
    }

    #[test]
    fn damaged_transforms_are_errors() {
        let ok = transformed(1, 0, [&[0, 0], &[], &[], &[], &[], &[0, 0, 0, 0], &[]]);
        let r = reconstruct(&ok, &Options::default()).unwrap();
        assert_eq!(r.glyf, [0], "all-empty glyf is one zero byte");
        assert_eq!(r.loca, [0, 0, 0, 0]);
        // Trailing bytes, short contour stream, missing bitmap.
        let mut long = ok.clone();
        long.push(0);
        assert!(reconstruct(&long, &Options::default()).is_err());
        let short = transformed(2, 0, [&[0, 0], &[], &[], &[], &[], &[0, 0, 0, 0], &[]]);
        assert!(reconstruct(&short, &Options::default()).is_err());
        let no_bitmap = transformed(1, 0, [&[0, 0], &[], &[], &[], &[], &[], &[]]);
        assert!(reconstruct(&no_bitmap, &Options::default()).is_err());
        // Bad contour counts, an empty first contour, a composite without a
        // bbox, a component past the last glyph.
        let bad = transformed(1, 0, [&[0xFF, 0xFE], &[], &[], &[], &[], &[0; 4], &[]]);
        assert!(reconstruct(&bad, &Options::default()).is_err());
        let empty_contour = transformed(1, 0, [&[0, 1], &[0], &[], &[0], &[], &[0; 4], &[]]);
        assert!(reconstruct(&empty_contour, &Options::default()).is_err());
        let no_bbox = transformed(
            1,
            0,
            [
                &[0xFF, 0xFF],
                &[],
                &[],
                &[],
                &[0, 2, 0, 0, 0, 0],
                &[0; 4],
                &[],
            ],
        );
        assert!(reconstruct(&no_bbox, &Options::default()).is_err());
        let past = transformed(
            1,
            0,
            [
                &[0xFF, 0xFF],
                &[],
                &[],
                &[],
                &[0, 2, 0, 1, 0, 0],
                &[0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                &[],
            ],
        );
        assert!(reconstruct(&past, &Options::default()).is_err());
    }

    #[test]
    fn composites_are_recompiled() {
        // Glyph 0 empty; glyph 1 a composite of glyph 0 with word offsets
        // that fit bytes, an x-and-y scale that is uniform, and
        // instructions flagged on its first (and only) component.
        let flags: u16 = ARG_1_AND_2_ARE_WORDS
            | ARGS_ARE_XY_VALUES
            | WE_HAVE_AN_X_AND_Y_SCALE
            | WE_HAVE_INSTRUCTIONS
            | 0x0200;
        let mut comp = flags.to_be_bytes().to_vec();
        comp.extend_from_slice(&[0, 0, 0, 5, 0xFF, 0xFB, 0x40, 0, 0x40, 0]);
        let t = transformed(
            2,
            1,
            [
                &[0, 0, 0xFF, 0xFF],
                &[],
                &[],
                &[2],
                &comp,
                &[0x40, 0, 0, 0, 0, 1, 0, 2, 0, 3, 0, 4],
                &[0xB0, 0x01],
            ],
        );
        let r = reconstruct(&t, &Options::default()).unwrap();
        let want_flags = 0x0200 | ARGS_ARE_XY_VALUES | WE_HAVE_A_SCALE | WE_HAVE_INSTRUCTIONS;
        let mut want = vec![0xFF, 0xFF, 0, 1, 0, 2, 0, 3, 0, 4];
        want.extend_from_slice(&want_flags.to_be_bytes());
        want.extend_from_slice(&[0, 0, 5, 0xFB, 0x40, 0, 0, 2, 0xB0, 0x01]);
        assert_eq!(r.glyf, want);
        assert_eq!(r.x_mins, [0, 1]);
    }

    #[test]
    fn the_limit_applies_to_rebuilt_glyphs() {
        let t = transformed(1, 0, [&[0, 1], &[1], &[1], &[0, 0], &[], &[0; 4], &[]]);
        assert!(reconstruct(&t, &Options::default()).is_ok());
        assert!(matches!(
            reconstruct(&t, &Options::new().max_size(4)),
            Err(Error::TooLarge { .. })
        ));
    }
}
