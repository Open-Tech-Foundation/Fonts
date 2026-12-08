//! TrueType outlines at a location: `gvar` deltas applied to every point,
//! component offset and phantom point, then `glyf`, `loca` and the metrics
//! written again.
//!
//! As fontTools' instancer: each tuple's missing deltas are inferred (IUP)
//! from the default outline, scaled and summed in floating point, and points
//! rounded once at the end. Advances come from the phantom points; side
//! bearings and bounding boxes from the rounded outline.

use read_fonts::types::{GlyphId, Tag};
use read_fonts::{FontRef, TableProvider};

use super::location::tuple_scalar;
use super::tables::{Metric, be_i16, be_u16, be_u32, intermediate};
use super::{bad, clamp16, round};
use crate::Error;

/// Composite glyph flags.
const ARG_1_AND_2_ARE_WORDS: u16 = 0x0001;
const ARGS_ARE_XY_VALUES: u16 = 0x0002;
const WE_HAVE_A_SCALE: u16 = 0x0008;
const MORE_COMPONENTS: u16 = 0x0020;
const WE_HAVE_AN_X_AND_Y_SCALE: u16 = 0x0040;
const WE_HAVE_A_TWO_BY_TWO: u16 = 0x0080;
const WE_HAVE_INSTRUCTIONS: u16 = 0x0100;
const OVERLAP_COMPOUND: u16 = 0x0400;
const SCALED_COMPONENT_OFFSET: u16 = 0x0800;

/// Simple glyph flags.
const ON_CURVE: u8 = 0x01;
const X_SHORT: u8 = 0x02;
const Y_SHORT: u8 = 0x04;
const REPEAT: u8 = 0x08;
const X_SAME_OR_POSITIVE: u8 = 0x10;
const Y_SAME_OR_POSITIVE: u8 = 0x20;
const OVERLAP_SIMPLE: u8 = 0x40;
const CUBIC: u8 = 0x80;

/// Deepest component nesting followed (FreeType allows the same order).
const MAX_DEPTH: usize = 64;

/// The instanced tables and metrics.
pub(crate) struct Glyf {
    pub glyf: Vec<u8>,
    pub loca: Vec<u8>,
    pub long_loca: bool,
    pub metrics: Vec<Metric>,
    pub bounds: Vec<Option<[i32; 4]>>,
}

struct Simple {
    end_pts: Vec<u16>,
    instructions: Vec<u8>,
    flags: Vec<u8>,
    points: Vec<(f64, f64)>,
}

struct Component {
    flags: u16,
    glyph: u16,
    /// Offsets when `ARGS_ARE_XY_VALUES`, else point numbers.
    args: (i32, i32),
    /// The raw transform, and its (xx, xy, yx, yy) values.
    transform: Vec<u8>,
    matrix: Option<[f64; 4]>,
}

struct Composite {
    components: Vec<Component>,
    instructions: Vec<u8>,
    offsets: Vec<(f64, f64)>,
}

enum Glyph {
    Empty,
    Simple(Simple),
    Composite(Composite),
}

pub(crate) fn instance(font: &FontRef<'_>, coords: &[f64], hmtx: &[Metric]) -> Result<Glyf, Error> {
    let table = |tag: &[u8; 4]| {
        font.table_data(Tag::new(tag))
            .map(|d| d.as_bytes())
            .ok_or_else(|| bad(format!("no {} table", String::from_utf8_lossy(tag))))
    };
    let glyf = table(b"glyf")?;
    let loca = table(b"loca")?;
    let head = table(b"head")?;
    let long = be_i16(head, 50).ok_or_else(|| bad("head is too short".into()))? != 0;
    let gvar = font.gvar().ok();
    let count = hmtx.len();

    let mut glyphs = Vec::with_capacity(count);
    let mut metrics = Vec::with_capacity(count);
    let mut phantoms = Vec::with_capacity(count);
    for gid in 0..count {
        let range = |i: usize| -> Option<usize> {
            if long {
                be_u32(loca, i * 4).and_then(|v| usize::try_from(v).ok())
            } else {
                be_u16(loca, i * 2).map(|v| usize::from(v) * 2)
            }
        };
        let (start, end) = range(gid)
            .zip(range(gid + 1))
            .ok_or_else(|| bad("loca is too short".into()))?;
        let data = glyf
            .get(start..end.max(start))
            .ok_or_else(|| bad(format!("glyph {gid} is outside glyf")))?;
        let x_min = if data.len() >= 10 {
            be_i16(data, 2).unwrap_or(0)
        } else {
            0
        };
        let mut glyph = parse(data).map_err(|why| bad(format!("glyph {gid}: {why}")))?;
        let metric = hmtx.get(gid).copied().unwrap_or_default();

        // The default positions of the points gvar moves, phantoms last.
        let left = f64::from(x_min) - f64::from(metric.side_bearing);
        let right = left + f64::from(metric.advance);
        let mut points: Vec<(f64, f64)> = match &glyph {
            Glyph::Empty => Vec::new(),
            Glyph::Simple(s) => s.points.clone(),
            Glyph::Composite(c) => c.offsets.clone(),
        };
        let ends: Vec<usize> = match &glyph {
            Glyph::Empty => Vec::new(),
            Glyph::Simple(s) => s.end_pts.iter().map(|&e| usize::from(e)).collect(),
            Glyph::Composite(c) => (0..c.components.len()).collect(),
        };
        points.extend([(left, 0.0), (right, 0.0), (0.0, 0.0), (0.0, 0.0)]);

        let gid32 = u32::try_from(gid).map_err(|_| bad("too many glyphs".into()))?;
        if let Some(gvar) = &gvar
            && let Some(data) = gvar
                .glyph_variation_data(GlyphId::new(gid32))
                .map_err(|e| bad(format!("gvar of glyph {gid}: {e}")))?
        {
            let mut sum = vec![(0.0, 0.0); points.len()];
            for tuple in data.tuples() {
                let scalar = tuple_scalar(coords, &tuple.peak(), intermediate(&tuple));
                if scalar == 0.0 {
                    continue;
                }
                let mut explicit = vec![None; points.len()];
                for delta in tuple.deltas() {
                    if let Some(slot) = explicit.get_mut(usize::from(delta.position)) {
                        *slot = Some((f64::from(delta.x_delta), f64::from(delta.y_delta)));
                    }
                }
                for (s, d) in sum.iter_mut().zip(iup(&explicit, &points, &ends)) {
                    s.0 += scalar * d.0;
                    s.1 += scalar * d.1;
                }
            }
            for (p, d) in points.iter_mut().zip(&sum) {
                p.0 += d.0;
                p.1 += d.1;
            }
        }

        let n = points.len() - 4;
        let phantom = (
            points.get(n).map_or(left, |p| p.0),
            points.get(n + 1).map_or(right, |p| p.0),
        );
        points.truncate(n);
        match &mut glyph {
            Glyph::Empty => {}
            Glyph::Simple(s) => {
                s.points = points
                    .iter()
                    .map(|&(x, y)| (f64::from(round(x)), f64::from(round(y))))
                    .collect();
            }
            Glyph::Composite(c) => {
                // Offsets round as fontTools encodes them; point-matched
                // components have none to move.
                c.offsets = c
                    .components
                    .iter()
                    .zip(&points)
                    .map(|(comp, &(x, y))| {
                        if comp.flags & ARGS_ARE_XY_VALUES != 0 {
                            (f64::from(round(x)), f64::from(round(y)))
                        } else {
                            (0.0, 0.0)
                        }
                    })
                    .collect();
            }
        }
        glyphs.push(glyph);
        phantoms.push(phantom);
        metrics.push(metric);
    }

    // Bounds of the instanced outlines, components flattened.
    let mut flat: Vec<Option<Vec<(f64, f64)>>> = vec![None; count];
    let mut bounds = Vec::with_capacity(count);
    for gid in 0..count {
        let points = flatten(gid, &glyphs, &mut flat, 0)?;
        let b = match glyphs.get(gid) {
            Some(Glyph::Empty) | None => None,
            Some(_) => Some(int_bounds(&points)),
        };
        bounds.push(b);
    }

    // Metrics from the phantom points; glyphs written again.
    let mut out = Vec::new();
    let mut offsets = Vec::with_capacity(count + 1);
    for (gid, glyph) in glyphs.iter().enumerate() {
        let (left, right) = phantoms.get(gid).copied().unwrap_or((0.0, 0.0));
        let b = bounds.get(gid).copied().flatten();
        let x_min = b.map_or(0, |b| b[0]);
        if let Some(m) = metrics.get_mut(gid) {
            m.advance =
                u16::try_from(round(right - left).clamp(0, i32::from(u16::MAX))).unwrap_or(0);
            m.side_bearing = clamp16(round(f64::from(x_min) - left));
        }
        offsets.push(out.len());
        encode(glyph, b.unwrap_or([0; 4]), &mut out)?;
        if out.len() % 2 == 1 {
            out.push(0);
        }
    }
    offsets.push(out.len());

    let long_loca = out.len() > 0x1FFFE;
    let mut loca = Vec::with_capacity(offsets.len() * if long_loca { 4 } else { 2 });
    for offset in offsets {
        if long_loca {
            let v = u32::try_from(offset).map_err(|_| bad("glyf is too large".into()))?;
            loca.extend_from_slice(&v.to_be_bytes());
        } else {
            let v = u16::try_from(offset / 2).map_err(|_| bad("glyf is too large".into()))?;
            loca.extend_from_slice(&v.to_be_bytes());
        }
    }
    Ok(Glyf {
        glyf: out,
        loca,
        long_loca,
        metrics,
        bounds,
    })
}

/// fontTools' `iup_delta`: the deltas of points a tuple leaves out, inferred
/// from their neighbours in the same contour. Phantom points (the last four)
/// are contours of their own.
fn iup(explicit: &[Option<(f64, f64)>], points: &[(f64, f64)], ends: &[usize]) -> Vec<(f64, f64)> {
    let n = points.len();
    let mut out = Vec::with_capacity(n);
    let mut start = 0;
    let contour_ends = ends
        .iter()
        .copied()
        .filter(|&e| e + 4 < n)
        .chain(n.saturating_sub(4)..n);
    for end in contour_ends {
        let end = end + 1;
        if end <= start || end > n {
            continue;
        }
        if let (Some(d), Some(p)) = (explicit.get(start..end), points.get(start..end)) {
            out.extend(iup_contour(d, p));
        }
        start = end;
    }
    // Points no contour holds (malformed end points) do not move.
    out.resize(n, (0.0, 0.0));
    out
}

fn iup_contour(deltas: &[Option<(f64, f64)>], coords: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let n = deltas.len();
    let known: Vec<usize> = (0..n)
        .filter(|&i| deltas.get(i).is_some_and(Option::is_some))
        .collect();
    let (Some(&first), Some(&last)) = (known.first(), known.last()) else {
        return vec![(0.0, 0.0); n];
    };
    if known.len() == n {
        return deltas.iter().map(|d| d.unwrap_or((0.0, 0.0))).collect();
    }
    let get = |i: usize| -> ((f64, f64), (f64, f64)) {
        (
            coords.get(i).copied().unwrap_or((0.0, 0.0)),
            deltas.get(i).copied().flatten().unwrap_or((0.0, 0.0)),
        )
    };
    let mut out = vec![(0.0, 0.0); n];
    let mut fill = |range: std::ops::Range<usize>, r1: usize, r2: usize| {
        let (c1, d1) = get(r1);
        let (c2, d2) = get(r2);
        for i in range {
            let (c, _) = get(i);
            if let Some(o) = out.get_mut(i) {
                *o = (
                    segment(c.0, c1.0, d1.0, c2.0, d2.0),
                    segment(c.1, c1.1, d1.1, c2.1, d2.1),
                );
            }
        }
    };
    if first != 0 {
        fill(0..first, first, last);
    }
    for pair in known.windows(2) {
        if let [a, b] = *pair
            && b - a > 1
        {
            fill(a + 1..b, a, b);
        }
    }
    if last != n - 1 {
        fill(last + 1..n, last, first);
    }
    for &i in &known {
        if let Some(o) = out.get_mut(i) {
            *o = deltas.get(i).copied().flatten().unwrap_or((0.0, 0.0));
        }
    }
    out
}

/// fontTools' `iup_segment`, for one coordinate.
fn segment(x: f64, x1: f64, d1: f64, x2: f64, d2: f64) -> f64 {
    if x1 == x2 {
        return if d1 == d2 { d1 } else { 0.0 };
    }
    let (x1, d1, x2, d2) = if x1 > x2 {
        (x2, d2, x1, d1)
    } else {
        (x1, d1, x2, d2)
    };
    if x <= x1 {
        d1
    } else if x >= x2 {
        d2
    } else {
        d1 + (x - x1) * ((d2 - d1) / (x2 - x1))
    }
}

/// A glyph's points with its components placed, as fontTools flattens them
/// for bounds.
fn flatten(
    gid: usize,
    glyphs: &[Glyph],
    memo: &mut [Option<Vec<(f64, f64)>>],
    depth: usize,
) -> Result<Vec<(f64, f64)>, Error> {
    if let Some(Some(points)) = memo.get(gid) {
        return Ok(points.clone());
    }
    if depth > MAX_DEPTH {
        return Err(bad(format!(
            "glyph {gid}: components nest too deeply or loop"
        )));
    }
    let points = match glyphs.get(gid) {
        None => {
            return Err(bad(format!(
                "a component names glyph {gid}, beyond the font"
            )));
        }
        Some(Glyph::Empty) => Vec::new(),
        Some(Glyph::Simple(s)) => s.points.clone(),
        Some(Glyph::Composite(c)) => {
            let mut all: Vec<(f64, f64)> = Vec::new();
            for (comp, &(ox, oy)) in c.components.iter().zip(&c.offsets) {
                let mut pts = flatten(usize::from(comp.glyph), glyphs, memo, depth + 1)?;
                let transform = |pts: &mut Vec<(f64, f64)>| {
                    if let Some([xx, xy, yx, yy]) = comp.matrix {
                        for p in pts.iter_mut() {
                            *p = (p.0 * xx + p.1 * yx, p.0 * xy + p.1 * yy);
                        }
                    }
                };
                let translate = |pts: &mut Vec<(f64, f64)>, (dx, dy): (f64, f64)| {
                    for p in pts.iter_mut() {
                        *p = (p.0 + dx, p.1 + dy);
                    }
                };
                if comp.flags & ARGS_ARE_XY_VALUES == 0 {
                    transform(&mut pts);
                    let anchor = usize::try_from(comp.args.0).ok().and_then(|i| all.get(i));
                    let own = usize::try_from(comp.args.1).ok().and_then(|i| pts.get(i));
                    if let (Some(a), Some(o)) = (anchor, own) {
                        let mv = (a.0 - o.0, a.1 - o.1);
                        translate(&mut pts, mv);
                    }
                } else if comp.matrix.is_none() {
                    translate(&mut pts, (ox, oy));
                } else if comp.flags & SCALED_COMPONENT_OFFSET != 0 {
                    translate(&mut pts, (ox, oy));
                    transform(&mut pts);
                } else {
                    transform(&mut pts);
                    translate(&mut pts, (ox, oy));
                }
                all.extend(pts);
            }
            all
        }
    };
    if let Some(slot) = memo.get_mut(gid) {
        *slot = Some(points.clone());
    }
    Ok(points)
}

fn int_bounds(points: &[(f64, f64)]) -> [i32; 4] {
    if points.is_empty() {
        return [0; 4];
    }
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for &(x, y) in points {
        b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
    b.map(round)
}

/// A cursor over a glyph's bytes.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Cursor<'_> {
    fn u8(&mut self) -> Result<u8, &'static str> {
        let v = *self.data.get(self.pos).ok_or("truncated")?;
        self.pos += 1;
        Ok(v)
    }
    fn u16(&mut self) -> Result<u16, &'static str> {
        let v = be_u16(self.data, self.pos).ok_or("truncated")?;
        self.pos += 2;
        Ok(v)
    }
    fn i16(&mut self) -> Result<i16, &'static str> {
        self.u16().map(|v| v as i16)
    }
    fn bytes(&mut self, n: usize) -> Result<Vec<u8>, &'static str> {
        let v = self
            .data
            .get(self.pos..self.pos + n)
            .ok_or("truncated")?
            .to_vec();
        self.pos += n;
        Ok(v)
    }
}

fn parse(data: &[u8]) -> Result<Glyph, &'static str> {
    if data.is_empty() {
        return Ok(Glyph::Empty);
    }
    let mut c = Cursor { data, pos: 0 };
    let contours = c.i16()?;
    c.pos = 10;
    if contours == 0 {
        return Ok(Glyph::Empty);
    }
    if contours > 0 {
        let mut end_pts = Vec::with_capacity(contours as usize);
        for _ in 0..contours {
            let e = c.u16()?;
            if end_pts.last().is_some_and(|&last| e <= last) {
                return Err("contour end points do not rise");
            }
            end_pts.push(e);
        }
        let n = end_pts.last().map_or(0, |&e| usize::from(e) + 1);
        let len = usize::from(c.u16()?);
        let instructions = c.bytes(len)?;
        let mut flags = Vec::with_capacity(n);
        while flags.len() < n {
            let f = c.u8()?;
            flags.push(f);
            if f & REPEAT != 0 {
                for _ in 0..c.u8()? {
                    flags.push(f);
                }
            }
        }
        flags.truncate(n);
        let mut points = vec![(0.0, 0.0); n];
        let mut v = 0i32;
        for (i, &f) in flags.iter().enumerate() {
            v += if f & X_SHORT != 0 {
                let d = i32::from(c.u8()?);
                if f & X_SAME_OR_POSITIVE != 0 { d } else { -d }
            } else if f & X_SAME_OR_POSITIVE != 0 {
                0
            } else {
                i32::from(c.i16()?)
            };
            if let Some(p) = points.get_mut(i) {
                p.0 = f64::from(v);
            }
        }
        let mut v = 0i32;
        for (i, &f) in flags.iter().enumerate() {
            v += if f & Y_SHORT != 0 {
                let d = i32::from(c.u8()?);
                if f & Y_SAME_OR_POSITIVE != 0 { d } else { -d }
            } else if f & Y_SAME_OR_POSITIVE != 0 {
                0
            } else {
                i32::from(c.i16()?)
            };
            if let Some(p) = points.get_mut(i) {
                p.1 = f64::from(v);
            }
        }
        let flags = flags
            .iter()
            .map(|f| f & (ON_CURVE | OVERLAP_SIMPLE | CUBIC))
            .collect();
        return Ok(Glyph::Simple(Simple {
            end_pts,
            instructions,
            flags,
            points,
        }));
    }
    let mut components = Vec::new();
    let mut offsets = Vec::new();
    let mut has_instructions = false;
    loop {
        let flags = c.u16()?;
        let glyph = c.u16()?;
        let xy = flags & ARGS_ARE_XY_VALUES != 0;
        let args = match (flags & ARG_1_AND_2_ARE_WORDS != 0, xy) {
            (true, true) => (i32::from(c.i16()?), i32::from(c.i16()?)),
            (true, false) => (i32::from(c.u16()?), i32::from(c.u16()?)),
            (false, true) => (i32::from(c.u8()? as i8), i32::from(c.u8()? as i8)),
            (false, false) => (i32::from(c.u8()?), i32::from(c.u8()?)),
        };
        let start = c.pos;
        let f2 = |c: &mut Cursor<'_>| c.i16().map(|v| f64::from(v) / 16384.0);
        let matrix = if flags & WE_HAVE_A_SCALE != 0 {
            let s = f2(&mut c)?;
            Some([s, 0.0, 0.0, s])
        } else if flags & WE_HAVE_AN_X_AND_Y_SCALE != 0 {
            let (x, y) = (f2(&mut c)?, f2(&mut c)?);
            Some([x, 0.0, 0.0, y])
        } else if flags & WE_HAVE_A_TWO_BY_TWO != 0 {
            Some([f2(&mut c)?, f2(&mut c)?, f2(&mut c)?, f2(&mut c)?])
        } else {
            None
        };
        let transform = data.get(start..c.pos).ok_or("truncated")?.to_vec();
        offsets.push(if xy {
            (f64::from(args.0), f64::from(args.1))
        } else {
            (0.0, 0.0)
        });
        components.push(Component {
            flags,
            glyph,
            args,
            transform,
            matrix,
        });
        has_instructions |= flags & WE_HAVE_INSTRUCTIONS != 0;
        if flags & MORE_COMPONENTS == 0 {
            break;
        }
    }
    let instructions = if has_instructions {
        let len = usize::from(c.u16()?);
        c.bytes(len)?
    } else {
        Vec::new()
    };
    Ok(Glyph::Composite(Composite {
        components,
        instructions,
        offsets,
    }))
}

fn encode(glyph: &Glyph, bounds: [i32; 4], out: &mut Vec<u8>) -> Result<(), Error> {
    let header = |out: &mut Vec<u8>, contours: i16| {
        out.extend_from_slice(&contours.to_be_bytes());
        for v in bounds {
            out.extend_from_slice(&clamp16(v).to_be_bytes());
        }
    };
    match glyph {
        Glyph::Empty => {}
        Glyph::Simple(s) => {
            let contours =
                i16::try_from(s.end_pts.len()).map_err(|_| bad("too many contours".into()))?;
            header(out, contours);
            for e in &s.end_pts {
                out.extend_from_slice(&e.to_be_bytes());
            }
            let len = u16::try_from(s.instructions.len())
                .map_err(|_| bad("instructions too long".into()))?;
            out.extend_from_slice(&len.to_be_bytes());
            out.extend_from_slice(&s.instructions);
            let (mut flags, mut xs, mut ys) = (Vec::new(), Vec::new(), Vec::new());
            let (mut px, mut py) = (0i32, 0i32);
            for (i, (&(x, y), &f)) in s.points.iter().zip(&s.flags).enumerate() {
                let (x, y) = (x as i32, y as i32);
                let (dx, dy) = (x - px, y - py);
                (px, py) = (x, y);
                let mut flag = f;
                if i == 0 {
                    flag |= OVERLAP_SIMPLE;
                }
                flag |= pack(dx, X_SHORT, X_SAME_OR_POSITIVE, &mut xs)?;
                flag |= pack(dy, Y_SHORT, Y_SAME_OR_POSITIVE, &mut ys)?;
                flags.push(flag);
            }
            let mut i = 0;
            while let Some(&f) = flags.get(i) {
                let mut run = 1;
                while run < 256 && flags.get(i + run) == Some(&f) {
                    run += 1;
                }
                if run > 1 {
                    out.push(f | REPEAT);
                    out.push(u8::try_from(run - 1).unwrap_or(0));
                } else {
                    out.push(f);
                }
                i += run;
            }
            out.extend_from_slice(&xs);
            out.extend_from_slice(&ys);
        }
        Glyph::Composite(c) => {
            header(out, -1);
            let last = c.components.len().saturating_sub(1);
            for (i, (comp, &(x, y))) in c.components.iter().zip(&c.offsets).enumerate() {
                let (a, b) = if comp.flags & ARGS_ARE_XY_VALUES != 0 {
                    (x as i32, y as i32)
                } else {
                    comp.args
                };
                let words = if comp.flags & ARGS_ARE_XY_VALUES != 0 {
                    !(-128..=127).contains(&a) || !(-128..=127).contains(&b)
                } else {
                    a > 255 || b > 255
                };
                let mut flags =
                    comp.flags & !(ARG_1_AND_2_ARE_WORDS | MORE_COMPONENTS | WE_HAVE_INSTRUCTIONS);
                if words {
                    flags |= ARG_1_AND_2_ARE_WORDS;
                }
                if i < last {
                    flags |= MORE_COMPONENTS;
                } else if !c.instructions.is_empty() {
                    flags |= WE_HAVE_INSTRUCTIONS;
                }
                if i == 0 {
                    flags |= OVERLAP_COMPOUND;
                }
                out.extend_from_slice(&flags.to_be_bytes());
                out.extend_from_slice(&comp.glyph.to_be_bytes());
                if words {
                    for v in [a, b] {
                        let v = if comp.flags & ARGS_ARE_XY_VALUES != 0 {
                            clamp16(v).to_be_bytes()
                        } else {
                            u16::try_from(v).unwrap_or(0).to_be_bytes()
                        };
                        out.extend_from_slice(&v);
                    }
                } else {
                    for v in [a, b] {
                        out.push(v as u8);
                    }
                }
                out.extend_from_slice(&comp.transform);
            }
            if !c.instructions.is_empty() {
                let len = u16::try_from(c.instructions.len())
                    .map_err(|_| bad("instructions too long".into()))?;
                out.extend_from_slice(&len.to_be_bytes());
                out.extend_from_slice(&c.instructions);
            }
        }
    }
    Ok(())
}

/// One coordinate delta in its smallest form; returns its flag bits.
fn pack(d: i32, short: u8, same: u8, out: &mut Vec<u8>) -> Result<u8, Error> {
    Ok(if d == 0 {
        same
    } else if (-255..=255).contains(&d) {
        out.push(u8::try_from(d.unsigned_abs()).unwrap_or(0));
        if d > 0 { short | same } else { short }
    } else {
        let v = i16::try_from(d).map_err(|_| bad("a glyph coordinate is out of range".into()))?;
        out.extend_from_slice(&v.to_be_bytes());
        0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iup_interpolates_between_known_points() {
        // A square, deltas known at two corners.
        let points = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
        let mut all: Vec<(f64, f64)> = points.to_vec();
        all.extend([(0.0, 0.0); 4]);
        let mut explicit = vec![None; 8];
        explicit[0] = Some((10.0, 0.0));
        explicit[2] = Some((20.0, 0.0));
        let d = iup(&explicit, &all, &[3]);
        assert_eq!(d[0], (10.0, 0.0));
        assert_eq!(d[1], (20.0, 0.0), "x = 100 sits at the second reference");
        assert_eq!(d[2], (20.0, 0.0));
        assert_eq!(d[3], (10.0, 0.0));
        assert_eq!(
            d[4..],
            [(0.0, 0.0); 4],
            "phantom points are their own contours"
        );
    }

    #[test]
    fn iup_one_known_point_moves_the_contour() {
        let all = [
            (0.0, 0.0),
            (50.0, 50.0),
            (0.0, 0.0),
            (0.0, 0.0),
            (0.0, 0.0),
            (0.0, 0.0),
        ];
        let mut explicit = vec![None; 6];
        explicit[1] = Some((3.0, -2.0));
        let d = iup(&explicit, &all, &[1]);
        assert_eq!(d[..2], [(3.0, -2.0), (3.0, -2.0)]);
    }

    #[test]
    fn segment_matches_fonttools() {
        assert_eq!(segment(50.0, 0.0, 0.0, 100.0, 10.0), 5.0);
        assert_eq!(segment(-5.0, 0.0, 1.0, 100.0, 10.0), 1.0);
        assert_eq!(segment(5.0, 10.0, 1.0, 10.0, 1.0), 1.0);
        assert_eq!(segment(5.0, 10.0, 1.0, 10.0, 2.0), 0.0);
    }

    #[test]
    fn simple_glyphs_round_trip() {
        let glyph = Glyph::Simple(Simple {
            end_pts: vec![2],
            instructions: vec![0xB0, 0x01],
            flags: vec![ON_CURVE, 0, ON_CURVE],
            points: vec![(0.0, 0.0), (300.0, -1000.0), (300.0, 700.0)],
        });
        let mut out = Vec::new();
        encode(&glyph, [0, -1000, 300, 700], &mut out).unwrap();
        let Glyph::Simple(back) = parse(&out).unwrap() else {
            panic!("not simple");
        };
        assert_eq!(back.points, [(0.0, 0.0), (300.0, -1000.0), (300.0, 700.0)]);
        assert_eq!(back.end_pts, [2]);
        assert_eq!(back.instructions, [0xB0, 0x01]);
        assert_eq!(back.flags, [ON_CURVE | OVERLAP_SIMPLE, 0, ON_CURVE]);
    }

    #[test]
    fn composite_offsets_widen_when_they_grow() {
        let glyph = Glyph::Composite(Composite {
            components: vec![
                Component {
                    flags: ARGS_ARE_XY_VALUES | MORE_COMPONENTS,
                    glyph: 1,
                    args: (5, 5),
                    transform: vec![],
                    matrix: None,
                },
                Component {
                    flags: ARGS_ARE_XY_VALUES | WE_HAVE_A_SCALE,
                    glyph: 2,
                    args: (0, 0),
                    transform: vec![0x20, 0],
                    matrix: Some([0.5, 0.0, 0.0, 0.5]),
                },
            ],
            instructions: vec![],
            offsets: vec![(5.0, -3.0), (200.0, -129.0)],
        });
        let mut out = Vec::new();
        encode(&glyph, [0; 4], &mut out).unwrap();
        let Glyph::Composite(back) = parse(&out).unwrap() else {
            panic!("not composite");
        };
        assert_eq!(back.offsets, [(5.0, -3.0), (200.0, -129.0)]);
        assert_eq!(
            back.components[0].flags & OVERLAP_COMPOUND,
            OVERLAP_COMPOUND
        );
        assert_eq!(
            back.components[1].flags & ARG_1_AND_2_ARE_WORDS,
            ARG_1_AND_2_ARE_WORDS
        );
        assert_eq!(back.components[1].matrix, Some([0.5, 0.0, 0.0, 0.5]));
    }
}
