//! Shapes text and prints the glyphs, for `scripts/check-harfbuzz.py`.
//!
//! ```text
//! cargo run --example shape -- [--single] [--rtl|--ltr] [--lang L] [--feature tag=v]... FONT... -- TEXT
//! ```
//!
//! With `--single`, the first font shapes the whole text as one run
//! (`Shaper::shape`); otherwise `shape_text` itemizes across all fonts. The
//! size is the first font's units per em, so positions are in design units.

#![allow(clippy::print_stdout)]

use std::io::Write as _;
use std::process::ExitCode;

use otf_fonts_core::{Font, Tag, Variations};
use otf_fonts_shape::{Direction, Glyph, ShapeOptions, Shaper, shape_text};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("shape: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut single = false;
    let mut direction = None;
    let mut language = None;
    let mut features = Vec::new();
    let mut fonts = Vec::new();
    let mut args = std::env::args().skip(1);
    let text = loop {
        let arg = args.next().ok_or("missing `-- TEXT`")?;
        match arg.as_str() {
            "--single" => single = true,
            "--rtl" => direction = Some(Direction::RightToLeft),
            "--ltr" => direction = Some(Direction::LeftToRight),
            "--lang" => language = Some(args.next().ok_or("--lang needs a value")?),
            "--feature" => {
                let f = args.next().ok_or("--feature needs tag=value")?;
                let (tag, value) = f.split_once('=').ok_or("--feature needs tag=value")?;
                let tag: [u8; 4] = tag.as_bytes().try_into().map_err(|_| "4-byte tag")?;
                features.push((Tag(tag), value.parse::<u32>()?));
            }
            "--" => break args.collect::<Vec<_>>().join(" "),
            path => {
                let (path, index) = match path.rsplit_once('#') {
                    Some((p, i)) => (p, i.parse()?),
                    None => (path, 0),
                };
                fonts.push(Font::from_bytes(std::fs::read(path)?.into(), index)?);
            }
        }
    };
    let first = fonts.first().ok_or("no fonts")?;
    let mut options = ShapeOptions::new(f32::from(first.info().units_per_em));
    options.direction = direction;
    options.language = language;
    for (tag, value) in features {
        options = options.feature(tag, value);
    }
    let stack = fonts
        .iter()
        .map(|f| Shaper::new(f, &Variations::new()))
        .collect::<Result<Vec<_>, _>>()?;

    let out = std::io::stdout();
    let mut out = std::io::BufWriter::new(out.lock());
    let print = |out: &mut dyn std::io::Write, glyphs: &[Glyph]| -> std::io::Result<()> {
        for g in glyphs {
            writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}\t{}",
                g.id.0, g.cluster, g.x_advance, g.y_advance, g.x_offset, g.y_offset
            )?;
        }
        Ok(())
    };
    if single {
        let shaper = stack.first().ok_or("no fonts")?;
        writeln!(out, "run\t0\t0\t{}\t-\t-", text.len())?;
        print(&mut out, &shaper.shape(&text, &options)?)?;
    } else {
        let shaped = shape_text(&stack, &text, &options)?;
        for run in &shaped.runs {
            writeln!(
                out,
                "run\t{}\t{}\t{}\t{}\t{}",
                run.font, run.range.start, run.range.end, run.level, run.script
            )?;
            print(&mut out, &run.glyphs)?;
        }
        for m in &shaped.missing {
            writeln!(out, "missing\t{}\t{}", m.start, m.end)?;
        }
    }
    Ok(())
}
