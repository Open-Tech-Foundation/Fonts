//! Renders a layout to SVG with real glyph outlines, plus guides: the
//! layout width, each line box and baseline. For looking at layouts.
//!
//! ```text
//! cargo run --example svg -- [--size S] [--width W] [--align start|end|left|right|center|justify]
//!     [--max-lines N] [--ellipsis E] [--nowrap] [--rtl] FONT... -- TEXT > out.svg
//! ```

#![allow(clippy::print_stdout)]

use std::fmt::Write as _;
use std::process::ExitCode;

use otf_fonts_core::{Font, Variations};
use otf_fonts_layout::{Align, LayoutOptions, layout};
use otf_fonts_shape::{Direction, Shaper};

fn main() -> ExitCode {
    match run() {
        Ok(svg) => {
            println!("{svg}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("svg: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, Box<dyn std::error::Error>> {
    let mut options = LayoutOptions::new(24.0);
    let mut fonts = Vec::new();
    let mut args = std::env::args().skip(1);
    let mut ellipsis = "…".to_string();
    let mut max_lines = None;
    let mut nowrap = false;
    let text = loop {
        let arg = args.next().ok_or("missing `-- TEXT`")?;
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--size" => options.shape.size = value()?.parse()?,
            "--width" => options.width = Some(value()?.parse()?),
            "--align" => {
                options.align = match value()?.as_str() {
                    "start" => Align::Start,
                    "end" => Align::End,
                    "left" => Align::Left,
                    "right" => Align::Right,
                    "center" => Align::Center,
                    "justify" => Align::Justify,
                    other => return Err(format!("unknown alignment {other}").into()),
                }
            }
            "--max-lines" => max_lines = Some(value()?.parse()?),
            "--ellipsis" => ellipsis = value()?,
            "--nowrap" => nowrap = true,
            "--rtl" => options.shape.direction = Some(Direction::RightToLeft),
            "--" => break args.collect::<Vec<_>>().join(" ").replace("\\n", "\n"),
            path => fonts.push(Font::from_bytes(std::fs::read(path)?.into(), 0)?),
        }
    };
    if let Some(n) = max_lines {
        options = options.max_lines(n, ellipsis.clone());
    }
    if nowrap {
        options = options.no_wrap(ellipsis);
    }
    let stack = fonts
        .iter()
        .map(|f| Shaper::new(f, &Variations::new()))
        .collect::<Result<Vec<_>, _>>()?;
    let instances = fonts
        .iter()
        .map(|f| f.instance(options.shape.size, &Variations::new()))
        .collect::<Result<Vec<_>, _>>()?;

    let block = layout(&stack, &text, &options)?;
    let width = options.width.unwrap_or(block.width).max(block.width);
    let pad = 10.0;
    let mut svg = String::new();
    writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="{vx} {vy} {w} {h}">"#,
        w = width + 2.0 * pad,
        h = block.height + 2.0 * pad,
        vx = -pad,
        vy = -pad,
    )?;
    writeln!(
        svg,
        r##"<rect x="{}" y="{}" width="100%" height="100%" fill="#fff"/>"##,
        -pad, -pad
    )?;
    if let Some(w) = options.width {
        writeln!(
            svg,
            r##"<rect x="0" y="0" width="{w}" height="{}" fill="none" stroke="#9cf"/>"##,
            block.height
        )?;
    }
    for line in &block.lines {
        writeln!(
            svg,
            r##"<rect x="{}" y="{}" width="{}" height="{}" fill="#fafae0" stroke="#ddb" stroke-width="0.5"/>"##,
            line.x, line.top, line.width, line.height
        )?;
        writeln!(
            svg,
            r##"<line x1="{}" x2="{}" y1="{b}" y2="{b}" stroke="#f99" stroke-width="0.5"/>"##,
            line.x,
            line.x + line.width,
            b = line.baseline
        )?;
    }
    for (font, glyph) in block.glyphs() {
        let Some(instance) = instances.get(font) else {
            continue;
        };
        let path = instance.path(glyph.id).unwrap_or_default().to_svg(2);
        if !path.is_empty() {
            writeln!(
                svg,
                r#"<path transform="translate({} {})" d="{path}"/>"#,
                glyph.x, glyph.y
            )?;
        }
    }
    svg.push_str("</svg>");
    Ok(svg)
}
