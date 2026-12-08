//! CFF2 outlines at a location, written as a CID-keyed CFF font.
//!
//! Every charstring is run with its `blend`s resolved, and written again as
//! a CFF charstring: hints kept, subroutines inlined, paths in their general
//! form, the advance as the width. As in fontTools' instancer, a charstring
//! with blends has its points made absolute and rounded; one without keeps
//! its values. Private DICT blends are resolved the same way.
//!
//! The result is CID-keyed (`Adobe-Identity-0`) with CID = glyph ID, so the
//! Font DICTs of the CFF2 font carry over and a PDF can address its glyphs
//! by glyph ID. CFF, not CFF2, because PDF readers read CFF.

use read_fonts::FontRef;
use read_fonts::ps::cff::CffFontRef;
use read_fonts::ps::cff::index::Index;
use read_fonts::types::{GlyphId, Tag};

use super::location::Deltas;
use super::{bad, round};
use crate::Error;

/// Deepest subroutine nesting (the CFF2 limit).
const MAX_DEPTH: usize = 10;
/// The CFF2 argument stack limit.
const MAX_STACK: usize = 513;
/// Most operands one CFF charstring operator may take.
const CFF_STACK: usize = 48;

/// Escaped (two-byte) DICT operators are `1200 + b1`.
const ESC: u16 = 1200;

pub(crate) struct Cff {
    pub data: Vec<u8>,
    /// Each glyph's bounding box, whole units outward.
    pub bounds: Vec<Option<[i32; 4]>>,
}

pub(crate) fn instance(
    font: &FontRef<'_>,
    coords: &[f64],
    advances: &[u16],
    name: &str,
) -> Result<Cff, Error> {
    let table = font
        .table_data(Tag::new(b"CFF2"))
        .ok_or_else(|| bad("no CFF2 table".into()))?;
    let data = table.as_bytes();
    let cff = CffFontRef::new_cff2(data, None).map_err(|e| bad(format!("CFF2: {e}")))?;
    let deltas = cff
        .var_store()
        .map(|store| Deltas::new(store.clone(), coords))
        .transpose()?;

    let header_size = usize::from(*data.get(2).ok_or_else(|| bad("CFF2 header".into()))?);
    let top_len =
        usize::from(super::tables::be_u16(data, 3).ok_or_else(|| bad("CFF2 header".into()))?);
    let top = data
        .get(header_size..header_size + top_len)
        .ok_or_else(|| bad("CFF2 top DICT".into()))?;
    let top = parse_dict(top)?;
    let offset = |op: u16| -> Result<usize, Error> {
        top.iter()
            .find(|e| e.op == op)
            .and_then(|e| e.args.first())
            .and_then(|a| usize::try_from(a.value as i64).ok())
            .ok_or_else(|| bad(format!("CFF2 top DICT has no operator {op}")))
    };
    let font_matrix: Option<Vec<u8>> = top.iter().find(|e| e.op == ESC + 7).map(|e| {
        let mut out = Vec::new();
        for a in &e.args {
            write_dict_number(&mut out, a);
        }
        out.extend_from_slice(&[12, 7]);
        out
    });
    let charstrings = index_at(data, offset(17)?)?;
    let global_subrs = cff.global_subrs().clone();
    let fd_array = index_at(data, offset(ESC + 36)?)?;

    // Each Font DICT's Private DICT: converted, with its local subroutines
    // and default vsindex.
    let mut privates = Vec::new();
    for i in 0..fd_array.count() {
        let fd = parse_dict(
            fd_array
                .get(i as usize)
                .ok_or_else(|| bad("CFF2 FDArray".into()))?,
        )?;
        let (size, at) = fd
            .iter()
            .find(|e| e.op == 18)
            .and_then(|e| {
                Some((
                    e.args.first()?.value as usize,
                    e.args.get(1)?.value as usize,
                ))
            })
            .ok_or_else(|| bad("a CFF2 Font DICT has no Private DICT".into()))?;
        let private = data
            .get(
                at..at
                    .checked_add(size)
                    .ok_or_else(|| bad("CFF2 Private DICT".into()))?,
            )
            .ok_or_else(|| bad("CFF2 Private DICT is outside the table".into()))?;
        let entries = parse_dict(private)?;
        let subrs = match entries
            .iter()
            .find(|e| e.op == 19)
            .and_then(|e| e.args.first())
        {
            Some(off) => Some(index_at(data, at + off.value as usize)?),
            None => None,
        };
        let (dict, vsindex) = convert_private(&entries, deltas.as_ref())?;
        privates.push((dict, subrs, vsindex));
    }
    if privates.is_empty() || privates.len() > 255 {
        return Err(bad(format!(
            "a CFF2 font with {} Font DICTs",
            privates.len()
        )));
    }

    let count = charstrings.count() as usize;
    if count != advances.len() {
        return Err(bad("CFF2 and hmtx disagree on the glyph count".into()));
    }
    let mut glyphs = Vec::with_capacity(count);
    let mut bounds = Vec::with_capacity(count);
    let mut fd_select = Vec::with_capacity(count);
    for gid in 0..count {
        let fd = cff
            .subfont_index(GlyphId::new(u32::try_from(gid).unwrap_or(u32::MAX)))
            .unwrap_or(0);
        let (_, subrs, vsindex) = privates
            .get(usize::from(fd))
            .ok_or_else(|| bad(format!("glyph {gid} names a missing Font DICT")))?;
        let program = charstrings
            .get(gid)
            .ok_or_else(|| bad(format!("glyph {gid} has no charstring")))?;
        let mut run = Interpreter::new(deltas.as_ref(), *vsindex, &global_subrs, subrs.as_ref())?;
        run.execute(program, 0)
            .map_err(|why| bad(format!("glyph {gid}: {why}")))?;
        if run.blended {
            run.round_points();
        }
        let advance = advances.get(gid).copied().unwrap_or(0);
        glyphs.push(run.encode(advance)?);
        bounds.push(run.bounds());
        fd_select.push(u8::try_from(fd).unwrap_or(0));
    }
    let data = write_cff(
        name,
        font_matrix.as_deref(),
        &glyphs,
        &bounds,
        &fd_select,
        &privates,
    )?;
    Ok(Cff { data, bounds })
}

fn index_at(data: &[u8], at: usize) -> Result<Index<'_>, Error> {
    let tail = data
        .get(at..)
        .ok_or_else(|| bad("a CFF2 INDEX is outside the table".into()))?;
    Index::new(tail, true).map_err(|e| bad(format!("CFF2 INDEX: {e}")))
}

/// A DICT operand: its value and, for a real number, its encoding, so an
/// unchanged real is written back exactly.
#[derive(Clone, Debug, PartialEq)]
struct Num {
    value: f64,
    real: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    op: u16,
    args: Vec<Num>,
}

/// Splits a DICT into operators with their operands.
fn parse_dict(data: &[u8]) -> Result<Vec<Entry>, Error> {
    let malformed = || bad("a malformed CFF DICT".into());
    let mut entries = Vec::new();
    let mut args = Vec::new();
    let mut i = 0;
    let byte = |i: usize| data.get(i).copied().ok_or_else(malformed);
    while i < data.len() {
        let b0 = byte(i)?;
        match b0 {
            0..=27 => {
                let op = if b0 == 12 {
                    i += 1;
                    ESC + u16::from(byte(i)?)
                } else {
                    u16::from(b0)
                };
                i += 1;
                entries.push(Entry {
                    op,
                    args: std::mem::take(&mut args),
                });
                continue;
            }
            28 => {
                let v = i16::from_be_bytes([byte(i + 1)?, byte(i + 2)?]);
                args.push(Num {
                    value: f64::from(v),
                    real: None,
                });
                i += 3;
            }
            29 => {
                let v =
                    i32::from_be_bytes([byte(i + 1)?, byte(i + 2)?, byte(i + 3)?, byte(i + 4)?]);
                args.push(Num {
                    value: f64::from(v),
                    real: None,
                });
                i += 5;
            }
            30 => {
                let start = i + 1;
                let mut text = String::new();
                let mut end = start;
                'bcd: loop {
                    let b = byte(end)?;
                    end += 1;
                    for nibble in [b >> 4, b & 0xF] {
                        match nibble {
                            0..=9 => text.push(char::from(b'0' + nibble)),
                            0xA => text.push('.'),
                            0xB => text.push('E'),
                            0xC => text.push_str("E-"),
                            0xE => text.push('-'),
                            0xF => break 'bcd,
                            _ => return Err(malformed()),
                        }
                    }
                }
                let value = text.parse::<f64>().unwrap_or(0.0);
                let raw = data.get(start..end).ok_or_else(malformed)?.to_vec();
                args.push(Num {
                    value,
                    real: Some(raw),
                });
                i = end;
            }
            32..=246 => {
                args.push(Num {
                    value: f64::from(i32::from(b0) - 139),
                    real: None,
                });
                i += 1;
            }
            247..=250 => {
                let v = (i32::from(b0) - 247) * 256 + i32::from(byte(i + 1)?) + 108;
                args.push(Num {
                    value: f64::from(v),
                    real: None,
                });
                i += 2;
            }
            251..=254 => {
                let v = -(i32::from(b0) - 251) * 256 - i32::from(byte(i + 1)?) - 108;
                args.push(Num {
                    value: f64::from(v),
                    real: None,
                });
                i += 2;
            }
            _ => return Err(malformed()),
        }
        if args.len() > MAX_STACK {
            return Err(malformed());
        }
    }
    Ok(entries)
}

/// A DICT value with its blend split out: the default and the summed,
/// scaled deltas.
#[derive(Clone)]
struct Blended {
    num: Num,
    delta: f64,
    blended: bool,
}

/// Private DICT operators kept in the CFF, in CFF2's set.
const DELTA_ARRAYS: [u16; 6] = [6, 7, 8, 9, ESC + 12, ESC + 13];
/// Values fontTools leaves unrounded after blending.
const UNROUNDED: [u16; 6] = [ESC + 9, ESC + 18, 10, 11, ESC + 12, ESC + 13];
const PRIVATE_KEPT: [u16; 13] = [
    6,
    7,
    8,
    9,
    10,
    11,
    ESC + 9,
    ESC + 10,
    ESC + 11,
    ESC + 12,
    ESC + 13,
    ESC + 17,
    ESC + 18,
];

/// A CFF2 Private DICT as a CFF one: blends resolved, `vsindex`, `blend`
/// and `Subrs` gone. Returns it with the DICT's `vsindex`.
fn convert_private(
    entries: &[Entry],
    deltas: Option<&Deltas<'_>>,
) -> Result<(Vec<u8>, u16), Error> {
    let mut vsindex = 0u16;
    let mut out = Vec::new();
    for entry in entries {
        if entry.op == 22 {
            vsindex = entry.args.first().map_or(0, |a| a.value as u16);
        }
    }
    let scalars = match deltas {
        Some(d) => d.data_scalars(vsindex).unwrap_or_default(),
        None => Vec::new(),
    };
    // Operands accumulate across `blend`s until a real operator takes them.
    let mut stack: Vec<Blended> = Vec::new();
    for entry in entries {
        for a in &entry.args {
            stack.push(Blended {
                num: a.clone(),
                delta: 0.0,
                blended: false,
            });
        }
        if entry.op == 23 {
            let n = stack.pop().map_or(0, |b| b.num.value as usize);
            let k = scalars.len();
            let total = n
                .checked_mul(k + 1)
                .ok_or_else(|| bad("a Private DICT blend".into()))?;
            if stack.len() < total {
                return Err(bad("a Private DICT blend has too few operands".into()));
            }
            let args = stack.split_off(stack.len() - total);
            let (defaults, region_deltas) = args.split_at(n);
            for (i, d) in defaults.iter().enumerate() {
                let mut sum = 0.0;
                for (j, s) in scalars.iter().enumerate() {
                    sum += s * region_deltas.get(i * k + j).map_or(0.0, |v| v.num.value);
                }
                stack.push(Blended {
                    num: d.num.clone(),
                    delta: sum,
                    blended: true,
                });
            }
            continue;
        }
        let args = std::mem::take(&mut stack);
        if !PRIVATE_KEPT.contains(&entry.op) {
            continue;
        }
        let rounded = !UNROUNDED.contains(&entry.op);
        let rnd = |v: f64| if rounded { f64::from(round(v)) } else { v };
        let values: Vec<Num> = if DELTA_ARRAYS.contains(&entry.op) && args.iter().any(|a| a.blended)
        {
            // Absolute, rounded, relative again.
            let (mut base, mut delta, mut prev) = (0.0, 0.0, 0.0);
            args.iter()
                .map(|a| {
                    base += a.num.value;
                    delta += a.delta;
                    let abs = base + rnd(delta);
                    let rel = abs - prev;
                    prev = abs;
                    Num {
                        value: rel,
                        real: None,
                    }
                })
                .collect()
        } else {
            args.iter()
                .map(|a| {
                    if a.blended {
                        Num {
                            value: a.num.value + rnd(a.delta),
                            real: None,
                        }
                    } else {
                        a.num.clone()
                    }
                })
                .collect()
        };
        for v in &values {
            write_dict_number(&mut out, v);
        }
        write_op(&mut out, entry.op);
    }
    Ok((out, vsindex))
}

fn write_op(out: &mut Vec<u8>, op: u16) {
    if op >= ESC {
        out.push(12);
        out.push(u8::try_from(op - ESC).unwrap_or(0));
    } else {
        out.push(u8::try_from(op).unwrap_or(0));
    }
}

/// A DICT number: its original real encoding, an integer, or a real.
fn write_dict_number(out: &mut Vec<u8>, n: &Num) {
    if let Some(raw) = &n.real {
        out.push(30);
        out.extend_from_slice(raw);
        return;
    }
    let v = n.value;
    if v.fract() == 0.0 && v.abs() <= f64::from(i32::MAX) {
        write_dict_int(out, v as i32);
        return;
    }
    // A real, in its shortest decimal form.
    let text = format!("{v}");
    let mut nibbles: Vec<u8> = Vec::new();
    for c in text.chars() {
        nibbles.push(match c {
            '0'..='9' => c as u8 - b'0',
            '.' => 0xA,
            '-' => 0xE,
            _ => continue,
        });
    }
    nibbles.push(0xF);
    if nibbles.len() % 2 == 1 {
        nibbles.push(0xF);
    }
    out.push(30);
    for pair in nibbles.chunks(2) {
        if let [a, b] = pair {
            out.push((a << 4) | b);
        }
    }
}

fn write_dict_int(out: &mut Vec<u8>, v: i32) {
    match v {
        -107..=107 => out.push(u8::try_from(v + 139).unwrap_or(0)),
        108..=1131 => {
            let w = v - 108;
            out.push(u8::try_from(w / 256 + 247).unwrap_or(0));
            out.push(u8::try_from(w % 256).unwrap_or(0));
        }
        -1131..=-108 => {
            let w = -v - 108;
            out.push(u8::try_from(w / 256 + 251).unwrap_or(0));
            out.push(u8::try_from(w % 256).unwrap_or(0));
        }
        -32768..=32767 => {
            out.push(28);
            out.extend_from_slice(&(v as i16).to_be_bytes());
        }
        _ => {
            out.push(29);
            out.extend_from_slice(&v.to_be_bytes());
        }
    }
}

/// A 5-byte DICT integer, for offsets whose size must not change.
fn write_dict_i32(out: &mut Vec<u8>, v: i32) {
    out.push(29);
    out.extend_from_slice(&v.to_be_bytes());
}

/// What a charstring draws, in absolute coordinates.
#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    /// A stem operator (1, 3, 18 or 23) with its edges, absolute within it.
    Stem(u8, Vec<f64>),
    /// `hintmask` (19) or `cntrmask` (20) with its mask.
    Mask(u8, Vec<u8>),
    Move(f64, f64),
    Line(f64, f64),
    Curve([f64; 6]),
}

struct Interpreter<'a> {
    deltas: Option<&'a Deltas<'a>>,
    scalars: Vec<f64>,
    global: &'a Index<'a>,
    local: Option<&'a Index<'a>>,
    stack: Vec<f64>,
    x: f64,
    y: f64,
    stems: usize,
    blended: bool,
    done: bool,
    cmds: Vec<Cmd>,
}

fn bias(count: u32) -> i64 {
    if count < 1240 {
        107
    } else if count < 33900 {
        1131
    } else {
        32768
    }
}

impl<'a> Interpreter<'a> {
    fn new(
        deltas: Option<&'a Deltas<'a>>,
        vsindex: u16,
        global: &'a Index<'a>,
        local: Option<&'a Index<'a>>,
    ) -> Result<Self, Error> {
        let scalars = match deltas {
            Some(d) => d.data_scalars(vsindex).unwrap_or_default(),
            None => Vec::new(),
        };
        Ok(Self {
            deltas,
            scalars,
            global,
            local,
            stack: Vec::new(),
            x: 0.0,
            y: 0.0,
            stems: 0,
            blended: false,
            done: false,
            cmds: Vec::new(),
        })
    }

    fn pop_all(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.stack)
    }

    fn line(&mut self, dx: f64, dy: f64) {
        self.x += dx;
        self.y += dy;
        self.cmds.push(Cmd::Line(self.x, self.y));
    }

    fn curve(&mut self, d: [f64; 6]) {
        let (x1, y1) = (self.x + d[0], self.y + d[1]);
        let (x2, y2) = (x1 + d[2], y1 + d[3]);
        let (x3, y3) = (x2 + d[4], y2 + d[5]);
        (self.x, self.y) = (x3, y3);
        self.cmds.push(Cmd::Curve([x1, y1, x2, y2, x3, y3]));
    }

    fn stem(&mut self, op: u8) {
        let args = self.pop_all();
        let mut edge = 0.0;
        let edges = args
            .iter()
            .map(|v| {
                edge += v;
                edge
            })
            .collect();
        self.stems += args.len() / 2;
        self.cmds.push(Cmd::Stem(op, edges));
    }

    fn execute(&mut self, program: &[u8], depth: usize) -> Result<(), &'static str> {
        if depth > MAX_DEPTH {
            return Err("subroutines nest too deeply");
        }
        let mut i = 0;
        while i < program.len() && !self.done {
            let b0 = program.get(i).copied().ok_or("truncated")?;
            i += 1;
            let byte = |at: usize| program.get(at).copied().ok_or("truncated");
            match b0 {
                32..=246 => self.push(f64::from(i32::from(b0) - 139))?,
                247..=250 => {
                    let v = (i32::from(b0) - 247) * 256 + i32::from(byte(i)?) + 108;
                    i += 1;
                    self.push(f64::from(v))?;
                }
                251..=254 => {
                    let v = -(i32::from(b0) - 251) * 256 - i32::from(byte(i)?) - 108;
                    i += 1;
                    self.push(f64::from(v))?;
                }
                28 => {
                    let v = i16::from_be_bytes([byte(i)?, byte(i + 1)?]);
                    i += 2;
                    self.push(f64::from(v))?;
                }
                255 => {
                    let v =
                        i32::from_be_bytes([byte(i)?, byte(i + 1)?, byte(i + 2)?, byte(i + 3)?]);
                    i += 4;
                    self.push(f64::from(v) / 65536.0)?;
                }
                1 | 3 | 18 | 23 => self.stem(b0),
                19 | 20 => {
                    if !self.stack.is_empty() {
                        self.stem(23);
                    }
                    let len = self.stems.div_ceil(8);
                    let mask = program
                        .get(i..i + len)
                        .ok_or("truncated hint mask")?
                        .to_vec();
                    i += len;
                    self.cmds.push(Cmd::Mask(b0, mask));
                }
                21 => {
                    let a = self.pop_all();
                    self.move_to(arg(&a, 0), arg(&a, 1));
                }
                22 => {
                    let a = self.pop_all();
                    self.move_to(arg(&a, 0), 0.0);
                }
                4 => {
                    let a = self.pop_all();
                    self.move_to(0.0, arg(&a, 0));
                }
                5 => {
                    let a = self.pop_all();
                    for p in a.as_chunks::<2>().0 {
                        self.line(arg(p, 0), arg(p, 1));
                    }
                }
                6 | 7 => {
                    let a = self.pop_all();
                    let mut horizontal = b0 == 6;
                    for &d in &a {
                        if horizontal {
                            self.line(d, 0.0)
                        } else {
                            self.line(0.0, d)
                        }
                        horizontal = !horizontal;
                    }
                }
                8 => {
                    let a = self.pop_all();
                    for c in a.as_chunks::<6>().0 {
                        self.curve(six(c));
                    }
                }
                24 => {
                    let a = self.pop_all();
                    let curves = a.len().saturating_sub(2) / 6;
                    for c in a.as_chunks::<6>().0.iter().take(curves) {
                        self.curve(six(c));
                    }
                    let rest = a.get(curves * 6..).unwrap_or(&[]);
                    self.line(arg(rest, 0), arg(rest, 1));
                }
                25 => {
                    let a = self.pop_all();
                    let lines = a.len().saturating_sub(6) / 2;
                    for p in a.as_chunks::<2>().0.iter().take(lines) {
                        self.line(arg(p, 0), arg(p, 1));
                    }
                    let rest = a.get(lines * 2..).unwrap_or(&[]);
                    self.curve(six(rest));
                }
                26 | 27 => {
                    let a = self.pop_all();
                    let (mut first, rest) = if a.len() % 4 == 1 {
                        (arg(&a, 0), a.get(1..).unwrap_or(&[]))
                    } else {
                        (0.0, &a[..])
                    };
                    for c in rest.as_chunks::<4>().0 {
                        let d = if b0 == 26 {
                            [first, arg(c, 0), arg(c, 1), arg(c, 2), 0.0, arg(c, 3)]
                        } else {
                            [arg(c, 0), first, arg(c, 1), arg(c, 2), arg(c, 3), 0.0]
                        };
                        self.curve(d);
                        first = 0.0;
                    }
                }
                30 | 31 => {
                    let a = self.pop_all();
                    let mut horizontal = b0 == 31;
                    let groups = a.len() / 4;
                    for g in 0..groups {
                        let c = a.get(g * 4..g * 4 + 4).unwrap_or(&[]);
                        let last = if g + 1 == groups && a.len() % 4 == 1 {
                            a.last().copied().unwrap_or(0.0)
                        } else {
                            0.0
                        };
                        let d = if horizontal {
                            [arg(c, 0), 0.0, arg(c, 1), arg(c, 2), last, arg(c, 3)]
                        } else {
                            [0.0, arg(c, 0), arg(c, 1), arg(c, 2), arg(c, 3), last]
                        };
                        self.curve(d);
                        horizontal = !horizontal;
                    }
                }
                10 | 29 => {
                    let index = self.stack.pop().ok_or("callsubr without an index")?;
                    let subrs = if b0 == 10 {
                        self.local.ok_or("no local subroutines")?
                    } else {
                        self.global
                    };
                    let n = index as i64 + bias(subrs.count());
                    let body = usize::try_from(n)
                        .ok()
                        .and_then(|n| subrs.get(n))
                        .ok_or("a subroutine is missing")?;
                    self.execute(body, depth + 1)?;
                }
                11 => return Ok(()),
                14 => {
                    self.done = true;
                    return Ok(());
                }
                15 => {
                    let v = self.stack.pop().ok_or("vsindex without an index")?;
                    self.stack.clear();
                    if let Some(d) = self.deltas {
                        self.scalars = d
                            .data_scalars(v as u16)
                            .map_err(|_| "vsindex names missing data")?;
                    }
                }
                16 => self.blend()?,
                12 => {
                    let b1 = byte(i)?;
                    i += 1;
                    let a = self.pop_all();
                    match b1 {
                        35 => {
                            self.curve(six(a.get(0..6).unwrap_or(&[])));
                            self.curve(six(a.get(6..12).unwrap_or(&[])));
                        }
                        34 => {
                            let (dy2, start) = (arg(&a, 2), self.y);
                            self.curve([arg(&a, 0), 0.0, arg(&a, 1), dy2, arg(&a, 3), 0.0]);
                            self.curve([
                                arg(&a, 4),
                                0.0,
                                arg(&a, 5),
                                start - self.y,
                                arg(&a, 6),
                                0.0,
                            ]);
                        }
                        36 => {
                            let start = self.y;
                            self.curve([
                                arg(&a, 0),
                                arg(&a, 1),
                                arg(&a, 2),
                                arg(&a, 3),
                                arg(&a, 4),
                                0.0,
                            ]);
                            let dy5 = arg(&a, 7);
                            let y5 = self.y + dy5;
                            self.curve([arg(&a, 5), 0.0, arg(&a, 6), dy5, arg(&a, 8), start - y5]);
                        }
                        37 => {
                            let (sx, sy) = (self.x, self.y);
                            self.curve(six(a.get(0..6).unwrap_or(&[])));
                            let (dx4, dy4, dx5, dy5) =
                                (arg(&a, 6), arg(&a, 7), arg(&a, 8), arg(&a, 9));
                            let ex = self.x + dx4 + dx5 - sx;
                            let ey = self.y + dy4 + dy5 - sy;
                            let d6 = arg(&a, 10);
                            let (dx6, dy6) = if ex.abs() > ey.abs() {
                                (d6, -ey)
                            } else {
                                (-ex, d6)
                            };
                            self.curve([dx4, dy4, dx5, dy5, dx6, dy6]);
                        }
                        _ => return Err("an unknown escaped operator"),
                    }
                }
                _ => return Err("an unknown operator"),
            }
        }
        Ok(())
    }

    fn push(&mut self, v: f64) -> Result<(), &'static str> {
        if self.stack.len() >= MAX_STACK {
            return Err("the stack overflows");
        }
        self.stack.push(v);
        Ok(())
    }

    fn blend(&mut self) -> Result<(), &'static str> {
        let n = self.stack.pop().ok_or("blend without a count")? as usize;
        let k = self.scalars.len();
        let total = n.checked_mul(k + 1).ok_or("a blend is too large")?;
        if self.stack.len() < total {
            return Err("a blend has too few operands");
        }
        let args = self.stack.split_off(self.stack.len() - total);
        let (defaults, deltas) = args.split_at(n);
        for (i, d) in defaults.iter().enumerate() {
            let mut v = *d;
            for (j, s) in self.scalars.iter().enumerate() {
                v += s * deltas.get(i * k + j).copied().unwrap_or(0.0);
            }
            self.stack.push(v);
        }
        self.blended = true;
        Ok(())
    }

    fn move_to(&mut self, dx: f64, dy: f64) {
        self.x += dx;
        self.y += dy;
        self.cmds.push(Cmd::Move(self.x, self.y));
    }

    /// Rounds every absolute point and stem edge, as fontTools does for a
    /// charstring with blends.
    fn round_points(&mut self) {
        let r = |v: &mut f64| *v = f64::from(round(*v));
        for cmd in &mut self.cmds {
            match cmd {
                Cmd::Stem(_, edges) => edges.iter_mut().for_each(r),
                Cmd::Mask(..) => {}
                Cmd::Move(x, y) | Cmd::Line(x, y) => {
                    r(x);
                    r(y);
                }
                Cmd::Curve(p) => p.iter_mut().for_each(r),
            }
        }
    }

    /// The bounding box of the outline, curve extremes included.
    fn bounds(&self) -> Option<[i32; 4]> {
        let mut b: Option<[f64; 4]> = None;
        let mut add = |x: f64, y: f64| {
            b = Some(match b {
                None => [x, y, x, y],
                Some(b) => [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)],
            });
        };
        let (mut cx, mut cy) = (0.0, 0.0);
        for cmd in &self.cmds {
            match *cmd {
                Cmd::Move(x, y) => {
                    (cx, cy) = (x, y);
                    add(x, y);
                }
                Cmd::Line(x, y) => {
                    add(x, y);
                    (cx, cy) = (x, y);
                }
                Cmd::Curve([x1, y1, x2, y2, x3, y3]) => {
                    add(x3, y3);
                    for t in extremes(cx, x1, x2, x3)
                        .into_iter()
                        .chain(extremes(cy, y1, y2, y3))
                    {
                        add(cubic(cx, x1, x2, x3, t), cubic(cy, y1, y2, y3, t));
                    }
                    (cx, cy) = (x3, y3);
                }
                _ => {}
            }
        }
        b.map(|[x0, y0, x1, y1]| {
            [
                x0.floor() as i32,
                y0.floor() as i32,
                x1.ceil() as i32,
                y1.ceil() as i32,
            ]
        })
    }

    /// The CFF charstring: width, hints, path, `endchar`.
    fn encode(&self, advance: u16) -> Result<Vec<u8>, Error> {
        let mut w = CharstringWriter {
            out: Vec::new(),
            width: (advance != 0).then_some(f64::from(advance)),
            lines: Vec::new(),
            curves: Vec::new(),
        };
        let (mut px, mut py) = (0.0, 0.0);
        for cmd in &self.cmds {
            match cmd {
                Cmd::Stem(op, edges) => {
                    w.flush()?;
                    // At most 23 stems an operator, each operator starting
                    // from zero again.
                    for chunk in edges.chunks(CFF_STACK - 2) {
                        let mut prev = 0.0;
                        let rel: Vec<f64> = chunk
                            .iter()
                            .map(|&e| {
                                let d = e - prev;
                                prev = e;
                                d
                            })
                            .collect();
                        w.emit(&rel, &[*op])?;
                    }
                }
                Cmd::Mask(op, mask) => {
                    w.flush()?;
                    w.emit(&[], &[*op])?;
                    w.out.extend_from_slice(mask);
                }
                Cmd::Move(x, y) => {
                    w.flush()?;
                    w.emit(&[x - px, y - py], &[21])?;
                    (px, py) = (*x, *y);
                }
                Cmd::Line(x, y) => {
                    if !w.curves.is_empty() {
                        w.flush()?;
                    }
                    w.lines.extend([x - px, y - py]);
                    (px, py) = (*x, *y);
                }
                Cmd::Curve([x1, y1, x2, y2, x3, y3]) => {
                    if !w.lines.is_empty() {
                        w.flush()?;
                    }
                    w.curves
                        .extend([x1 - px, y1 - py, x2 - x1, y2 - y1, x3 - x2, y3 - y2]);
                    (px, py) = (*x3, *y3);
                }
            }
        }
        w.flush()?;
        w.emit(&[], &[14])?;
        Ok(w.out)
    }
}

/// Writes CFF charstring operators, the width before the first, runs of
/// lines and curves collected into as few operators as the stack allows.
struct CharstringWriter {
    out: Vec<u8>,
    width: Option<f64>,
    lines: Vec<f64>,
    curves: Vec<f64>,
}

impl CharstringWriter {
    fn emit(&mut self, args: &[f64], op: &[u8]) -> Result<(), Error> {
        if let Some(w) = self.width.take() {
            write_cs_number(&mut self.out, w)?;
        }
        for &a in args {
            write_cs_number(&mut self.out, a)?;
        }
        self.out.extend_from_slice(op);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Error> {
        let lines = std::mem::take(&mut self.lines);
        let curves = std::mem::take(&mut self.curves);
        for chunk in lines.chunks(CFF_STACK - 2) {
            self.emit(chunk, &[5])?;
        }
        for chunk in curves.chunks(CFF_STACK / 6 * 6) {
            self.emit(chunk, &[8])?;
        }
        Ok(())
    }
}

fn arg(a: &[f64], i: usize) -> f64 {
    a.get(i).copied().unwrap_or(0.0)
}

fn six(a: &[f64]) -> [f64; 6] {
    [
        arg(a, 0),
        arg(a, 1),
        arg(a, 2),
        arg(a, 3),
        arg(a, 4),
        arg(a, 5),
    ]
}

fn cubic(p0: f64, p1: f64, p2: f64, p3: f64, t: f64) -> f64 {
    let u = 1.0 - t;
    u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3
}

/// Where a cubic's derivative is zero inside (0, 1).
fn extremes(p0: f64, p1: f64, p2: f64, p3: f64) -> Vec<f64> {
    let a = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
    let b = 2.0 * (p0 - 2.0 * p1 + p2);
    let c = p1 - p0;
    let mut ts = Vec::new();
    if a.abs() < 1e-12 {
        if b.abs() > 1e-12 {
            ts.push(-c / b);
        }
    } else {
        let disc = b * b - 4.0 * a * c;
        if disc >= 0.0 {
            let s = disc.sqrt();
            ts.push((-b + s) / (2.0 * a));
            ts.push((-b - s) / (2.0 * a));
        }
    }
    ts.retain(|t| *t > 0.0 && *t < 1.0);
    ts
}

/// A Type 2 charstring number: an integer when it is one, else 16.16.
fn write_cs_number(out: &mut Vec<u8>, v: f64) -> Result<(), Error> {
    if !v.is_finite() || v.abs() >= 32768.0 {
        return Err(bad(format!("a charstring value {v} is out of range")));
    }
    if v.fract() == 0.0 {
        let v = v as i32;
        match v {
            -107..=107 => out.push(u8::try_from(v + 139).unwrap_or(0)),
            108..=1131 => {
                let w = v - 108;
                out.push(u8::try_from(w / 256 + 247).unwrap_or(0));
                out.push(u8::try_from(w % 256).unwrap_or(0));
            }
            -1131..=-108 => {
                let w = -v - 108;
                out.push(u8::try_from(w / 256 + 251).unwrap_or(0));
                out.push(u8::try_from(w % 256).unwrap_or(0));
            }
            _ => {
                out.push(28);
                out.extend_from_slice(&(v as i16).to_be_bytes());
            }
        }
    } else {
        out.push(255);
        out.extend_from_slice(&round(v * 65536.0).to_be_bytes());
    }
    Ok(())
}

/// A CFF INDEX.
fn write_index(out: &mut Vec<u8>, items: &[&[u8]]) -> Result<(), Error> {
    let count =
        u16::try_from(items.len()).map_err(|_| bad("a CFF INDEX has too many items".into()))?;
    out.extend_from_slice(&count.to_be_bytes());
    if items.is_empty() {
        return Ok(());
    }
    let total: usize = items.iter().map(|i| i.len()).sum::<usize>() + 1;
    let off_size: u8 = match total {
        0..=0xFF => 1,
        0x100..=0xFFFF => 2,
        0x1_0000..=0xFF_FFFF => 3,
        _ => 4,
    };
    out.push(off_size);
    let mut offset = 1usize;
    let put = |out: &mut Vec<u8>, v: usize| {
        let bytes = (v as u32).to_be_bytes();
        out.extend_from_slice(bytes.get(4 - usize::from(off_size)..).unwrap_or(&bytes));
    };
    put(out, offset);
    for item in items {
        offset += item.len();
        put(out, offset);
    }
    for item in items {
        out.extend_from_slice(item);
    }
    Ok(())
}

fn index_len(items: &[&[u8]]) -> Result<usize, Error> {
    let mut out = Vec::new();
    write_index(&mut out, items)?;
    Ok(out.len())
}

/// The CID-keyed CFF table.
fn write_cff(
    name: &str,
    font_matrix: Option<&[u8]>,
    glyphs: &[Vec<u8>],
    bounds: &[Option<[i32; 4]>],
    fd_select: &[u8],
    privates: &[(Vec<u8>, Option<Index<'_>>, u16)],
) -> Result<Vec<u8>, Error> {
    let count = glyphs.len();
    let too_many = || bad("too many glyphs for CFF".into());
    let n = u16::try_from(count).map_err(|_| too_many())?;
    let font_bbox = bounds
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
        });

    // charset: CID = glyph ID; FDSelect: format 3.
    let mut charset = Vec::new();
    if n > 1 {
        charset.push(2);
        charset.extend_from_slice(&1u16.to_be_bytes());
        charset.extend_from_slice(&(n - 2).to_be_bytes());
    } else {
        charset.push(0);
    }
    let mut ranges: Vec<(u16, u8)> = Vec::new();
    for (gid, &fd) in fd_select.iter().enumerate() {
        if ranges.last().is_none_or(|r| r.1 != fd) {
            ranges.push((u16::try_from(gid).map_err(|_| too_many())?, fd));
        }
    }
    let mut select = vec![3];
    select.extend_from_slice(
        &u16::try_from(ranges.len())
            .map_err(|_| too_many())?
            .to_be_bytes(),
    );
    for (first, fd) in &ranges {
        select.extend_from_slice(&first.to_be_bytes());
        select.push(*fd);
    }
    select.extend_from_slice(&n.to_be_bytes());

    let names = [name.as_bytes()];
    let strings: [&[u8]; 2] = [b"Adobe", b"Identity"];
    let glyph_refs: Vec<&[u8]> = glyphs.iter().map(Vec::as_slice).collect();

    // Sizes first: the top DICT holds offsets in fixed-size form.
    let top = |charset_at: usize, select_at: usize, cs_at: usize, fd_at: usize| -> Vec<u8> {
        let mut t = Vec::new();
        write_dict_int(&mut t, 391);
        write_dict_int(&mut t, 392);
        write_dict_int(&mut t, 0);
        write_op(&mut t, ESC + 30);
        write_dict_int(&mut t, i32::from(n));
        write_op(&mut t, ESC + 34);
        if let Some(bbox) = font_bbox {
            for v in bbox {
                write_dict_int(&mut t, v);
            }
            write_op(&mut t, 5);
        }
        if let Some(matrix) = font_matrix {
            t.extend_from_slice(matrix);
        }
        for (at, op) in [
            (charset_at, 15),
            (cs_at, 17),
            (fd_at, ESC + 36),
            (select_at, ESC + 37),
        ] {
            write_dict_i32(&mut t, i32::try_from(at).unwrap_or(i32::MAX));
            write_op(&mut t, op);
        }
        t
    };
    let top_size = top(0, 0, 0, 0).len();
    let mut at =
        4 + index_len(&names)? + index_len(&[&vec![0u8; top_size]])? + index_len(&strings)? + 2;
    let charset_at = at;
    at += charset.len();
    let select_at = at;
    at += select.len();
    let cs_at = at;
    at += index_len(&glyph_refs)?;
    let fd_at = at;
    // Font DICTs: Private size and offset, fixed-size.
    let fd_dict_len = 5 + 5 + 1;
    let fd_index_len = index_len(&vec![&[0u8; 11][..]; privates.len()])?;
    at += fd_index_len;
    let mut fd_dicts = Vec::new();
    for (private, _, _) in privates {
        let mut d = Vec::with_capacity(fd_dict_len);
        write_dict_i32(&mut d, i32::try_from(private.len()).unwrap_or(0));
        write_dict_i32(
            &mut d,
            i32::try_from(at).map_err(|_| bad("CFF too large".into()))?,
        );
        write_op(&mut d, 18);
        at += private.len();
        fd_dicts.push(d);
    }

    let mut out = vec![1, 0, 4, 4];
    write_index(&mut out, &names)?;
    let top = top(charset_at, select_at, cs_at, fd_at);
    write_index(&mut out, &[&top])?;
    write_index(&mut out, &strings)?;
    write_index(&mut out, &[])?;
    out.extend_from_slice(&charset);
    out.extend_from_slice(&select);
    write_index(&mut out, &glyph_refs)?;
    let fd_refs: Vec<&[u8]> = fd_dicts.iter().map(Vec::as_slice).collect();
    write_index(&mut out, &fd_refs)?;
    for (private, _, _) in privates {
        out.extend_from_slice(private);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dict_numbers_round_trip() {
        for v in [
            0.0, 107.0, -107.0, 108.0, 1131.0, -1131.0, 5000.0, -32768.0, 100000.0, 0.5, -0.0625,
        ] {
            let mut out = Vec::new();
            write_dict_number(
                &mut out,
                &Num {
                    value: v,
                    real: None,
                },
            );
            write_op(&mut out, 10);
            let e = parse_dict(&out).unwrap();
            assert_eq!(e[0].args[0].value, v, "{v}");
            assert_eq!(e[0].op, 10);
        }
        // A real keeps its encoding: BlueScale 0.039625.
        let data = [30, 0x0a, 0x03, 0x96, 0x25, 0xff, 12, 9];
        let e = parse_dict(&data).unwrap();
        assert_eq!(e[0].op, ESC + 9);
        assert_eq!(e[0].args[0].value, 0.039625);
        let mut out = Vec::new();
        write_dict_number(&mut out, &e[0].args[0]);
        assert_eq!(out, data[..6]);
    }

    #[test]
    fn charstring_numbers() {
        let mut out = Vec::new();
        for v in [0.0, -107.0, 500.0, -500.0, 2000.0, 0.5] {
            write_cs_number(&mut out, v).unwrap();
        }
        assert_eq!(
            out,
            [139, 32, 248, 136, 252, 136, 28, 7, 208, 255, 0, 0, 128, 0]
        );
        assert!(write_cs_number(&mut out, 40000.0).is_err());
    }

    #[test]
    fn indexes() {
        let mut out = Vec::new();
        write_index(&mut out, &[b"ab", b"c"]).unwrap();
        assert_eq!(out, [0, 2, 1, 1, 3, 4, b'a', b'b', b'c']);
        let mut out = Vec::new();
        write_index(&mut out, &[]).unwrap();
        assert_eq!(out, [0, 0]);
    }

    #[test]
    fn cubic_extremes() {
        // A symmetric arch peaks at t = 0.5.
        assert_eq!(extremes(0.0, 100.0, 100.0, 0.0), vec![0.5]);
        assert_eq!(cubic(0.0, 100.0, 100.0, 0.0, 0.5), 75.0);
        assert!(extremes(0.0, 1.0, 2.0, 3.0).is_empty());
    }
}
