//! Writes the colour bitmap (`sbix` or `CBDT`) of each character of TEXT to
//! OUT_DIR/U+XXXX.png, and prints where each goes, as tab-separated lines
//! that `scripts/check-apple-emoji.py` reads:
//!
//! ```text
//! cargo run --example emoji -- FONT INDEX TEXT PPEM OUT_DIR
//! cargo run --example emoji -- /usr/share/fonts/truetype/noto/NotoColorEmoji.ttf 0 😀👍 64 out
//!
//! postscript_name  NotoColorEmoji
//! units_per_em     2048
//! sizes            109
//! glyph  U+1F600  883  Cbdt  136  128  109  0  -507.30273  2555.3027  1897.688
//! ```
//!
//! A `glyph` line is: character, glyph ID, format, image width and height
//! in pixels, the strike's ppem, then the rectangle the image covers
//! (x_min, y_min, x_max, y_max) in font units, y up. A character without a
//! bitmap gets `missing  U+XXXX`.

#![allow(clippy::print_stdout)]

use std::path::Path;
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
    let usage = "usage: emoji FONT INDEX TEXT PPEM OUT_DIR";
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path, index, text, ppem, out] = args.as_slice() else {
        return Err(usage.into());
    };
    let font = Font::from_bytes(std::fs::read(path)?.into(), index.parse()?)?;
    let ppem: f32 = ppem.parse()?;
    let out = Path::new(out);
    std::fs::create_dir_all(out)?;
    let info = font.info();
    println!(
        "postscript_name\t{}",
        info.postscript_name.unwrap_or_default()
    );
    println!("units_per_em\t{}", info.units_per_em);
    let sizes: Vec<String> = font.bitmap_sizes()?.iter().map(f32::to_string).collect();
    println!("sizes\t{}", sizes.join("\t"));
    for ch in text.chars() {
        let code = format!("U+{:04X}", u32::from(ch));
        let Some(glyph) = font.glyph_id(ch) else {
            println!("missing\t{code}");
            continue;
        };
        let Some(bitmap) = font.bitmap(glyph, ppem)? else {
            println!("missing\t{code}");
            continue;
        };
        let BitmapData::Png(png) = bitmap.data else {
            return Err(format!("{code}: raw BGRA, not PNG").into());
        };
        std::fs::write(out.join(format!("{code}.png")), png)?;
        let r = bitmap.rect;
        println!(
            "glyph\t{code}\t{}\t{:?}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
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
    }
    Ok(())
}
