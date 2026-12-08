//! Dumps what `otf-fonts-core` reads from a font, in a line format that
//! `scripts/check-fonttools.py` compares against fontTools.
//!
//! ```text
//! cargo run --example dump -- FONT INDEX [TAG=VALUE ...]
//! ```
//!
//! Sizes are the font's units per em, so every number is in design units.

#![allow(clippy::print_stdout)]

use std::io::Write as _;
use std::process::ExitCode;

use otf_fonts_core::{Font, GlyphId, PathCommand, Tag, Variations};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("dump: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: dump FONT INDEX [TAG=VALUE ...]";
    let path = args.next().ok_or(usage)?;
    let index: u32 = args.next().ok_or(usage)?.parse()?;
    let mut variations = Variations::new();
    for arg in args {
        let (tag, value) = arg.split_once('=').ok_or(usage)?;
        let tag: [u8; 4] = tag.as_bytes().try_into().map_err(|_| "tags are 4 bytes")?;
        variations = variations.set(Tag(tag), value.parse()?);
    }

    let font = Font::from_bytes(std::fs::read(path)?.into(), index)?;
    let info = font.info();
    let out = std::io::stdout();
    let mut out = std::io::BufWriter::new(out.lock());
    let name = |n: &Option<String>| n.clone().unwrap_or_default();
    writeln!(out, "family\t{}", name(&info.family))?;
    writeln!(out, "subfamily\t{}", name(&info.subfamily))?;
    writeln!(out, "full_name\t{}", name(&info.full_name))?;
    writeln!(out, "postscript_name\t{}", name(&info.postscript_name))?;
    writeln!(out, "units_per_em\t{}", info.units_per_em)?;
    writeln!(out, "glyph_count\t{}", info.glyph_count)?;
    writeln!(out, "weight\t{}", info.weight)?;
    writeln!(
        out,
        "fs_type\t{}",
        info.embedding.map_or(-1, |e| i32::from(e.fs_type))
    )?;
    if let Some([x_min, y_min, x_max, y_max]) = info.bounds {
        writeln!(out, "bounds\t{x_min}\t{y_min}\t{x_max}\t{y_max}")?;
    }
    for axis in &info.axes {
        writeln!(
            out,
            "axis\t{}\t{}\t{}\t{}",
            axis.tag, axis.min, axis.default, axis.max
        )?;
    }
    for (ch, glyph) in font.chars() {
        writeln!(out, "cmap\t{}\t{}", u32::from(ch), glyph.0)?;
    }

    let size = f32::from(info.units_per_em);
    let instance = font.instance(size, &variations)?;
    let m = instance.metrics()?;
    writeln!(out, "metrics\t{}\t{}\t{}", m.ascent, m.descent, m.line_gap)?;
    writeln!(
        out,
        "heights\t{}\t{}",
        m.x_height.unwrap_or(f32::NAN),
        m.cap_height.unwrap_or(f32::NAN)
    )?;
    for glyph in 0..info.glyph_count {
        let glyph = GlyphId(glyph);
        let advance = instance.advance(glyph).unwrap_or(f32::NAN);
        writeln!(out, "glyph\t{}\t{}", glyph.0, advance)?;
        let path = match instance.path(glyph) {
            Ok(path) => path,
            Err(e) => {
                writeln!(out, "error\t{e}")?;
                continue;
            }
        };
        for command in path.commands {
            match command {
                PathCommand::MoveTo(x, y) => writeln!(out, "M\t{x}\t{y}")?,
                PathCommand::LineTo(x, y) => writeln!(out, "L\t{x}\t{y}")?,
                PathCommand::QuadTo(a, b, x, y) => writeln!(out, "Q\t{a}\t{b}\t{x}\t{y}")?,
                PathCommand::CurveTo(a, b, c, d, x, y) => {
                    writeln!(out, "C\t{a}\t{b}\t{c}\t{d}\t{x}\t{y}")?
                }
                PathCommand::Close => writeln!(out, "Z")?,
            }
        }
    }
    Ok(())
}
