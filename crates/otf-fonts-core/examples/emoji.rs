//! Writes the colour bitmap of a character, as embedded in the font
//! (`sbix` or `CBDT`), and prints where it goes.
//!
//! ```text
//! cargo run --example emoji -- FONT CHAR PPEM OUT.png
//! cargo run --example emoji -- /usr/share/fonts/truetype/noto/NotoColorEmoji.ttf 😀 64 grin.png
//! ```

#![allow(clippy::print_stdout)]

use std::process::ExitCode;

use otf_fonts_core::{BitmapData, Font};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("emoji: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let usage = "usage: emoji FONT CHAR PPEM OUT.png";
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path, text, ppem, out] = args.as_slice() else {
        return Err(usage.into());
    };
    let ch = text.chars().next().ok_or(usage)?;
    let font = Font::from_bytes(std::fs::read(path)?.into(), 0)?;
    let glyph = font
        .glyph_id(ch)
        .ok_or("the font does not map that character")?;
    println!("sizes: {:?}", font.bitmap_sizes()?);
    let bitmap = font
        .bitmap(glyph, ppem.parse()?)?
        .ok_or("no colour bitmap for that glyph")?;
    let BitmapData::Png(png) = bitmap.data else {
        return Err("the bitmap is raw BGRA, not PNG".into());
    };
    std::fs::write(out, png)?;
    let r = bitmap.rect;
    println!(
        "glyph {}: {:?}, {}x{} px at {} ppem, placed at ({}, {})-({}, {}) font units",
        glyph.0,
        bitmap.format,
        bitmap.width,
        bitmap.height,
        bitmap.ppem,
        r.x_min,
        r.y_min,
        r.x_max,
        r.y_max
    );
    Ok(())
}
