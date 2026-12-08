//! Subsets a font and writes the result and a JSON description of it.
//!
//! ```text
//! cargo run -p otf-fonts-subset --example subset -- FONT OUT [options]
//!   --index N          font in a collection (default 0)
//!   --text TEXT        keep the glyphs TEXT maps to through cmap
//!   --gids 1,2,5-9     keep these glyph IDs
//!   --first N          keep the first N glyphs (fewer if the font has fewer)
//!   --no-hinting --layout --retain-gids --desubroutinize
//!   --ignore-fstype    subset even when fsType forbids it
//!   --instance wght=700,wdth=75   pin the axes and write a static font
//!   --cff PATH         also write the bare CFF (`Subset::cff`), if any
//! ```
//!
//! The JSON (printed to stdout) holds `glyph_map` ([[old, new], …]),
//! `to_unicode` ({"new": text}), `widths` (by new ID), `cids` (by new ID,
//! or null) and `bounds`, which `scripts/check-subset.py` compares with
//! fontTools and HarfBuzz.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fmt::Write as _;

use otf_fonts_core::{Font, GlyphId, Tag, Variations};
use otf_fonts_subset::{GlyphSet, SubsetOptions, subset};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("FONT");
    let out = args.next().expect("OUT");
    let mut index = 0;
    let mut text = None;
    let mut gids = Vec::new();
    let mut first = 0;
    let mut options = SubsetOptions::new();
    let mut cff_out = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--index" => index = args.next().unwrap().parse().unwrap(),
            "--text" => text = args.next(),
            "--gids" => gids.extend(parse_gids(&args.next().unwrap())),
            "--first" => first = args.next().unwrap().parse().unwrap(),
            "--no-hinting" => options.hinting = false,
            "--layout" => options.layout = true,
            "--retain-gids" => options.retain_gids = true,
            "--desubroutinize" => options.desubroutinize = true,
            "--ignore-fstype" => options.ignore_embedding_permissions = true,
            "--instance" => options.instance = Some(parse_location(&args.next().unwrap())),
            "--cff" => cff_out = args.next(),
            other => panic!("unknown option {other}"),
        }
    }
    let font = Font::from_bytes(std::fs::read(&path).unwrap().into(), index).unwrap();
    let mut glyphs = text
        .map(|t| GlyphSet::from_text(&font, &t))
        .unwrap_or_default();
    glyphs.extend(gids.into_iter().map(GlyphId));
    glyphs.extend((0..font.info().glyph_count.min(first)).map(GlyphId));
    let result = match subset(&font, &glyphs, &options) {
        Ok(result) => result,
        Err(e) => {
            eprintln!("{path}: {e}");
            std::process::exit(2);
        }
    };
    std::fs::write(&out, &result.data).unwrap();
    if let Some(cff_out) = cff_out {
        let cff = result
            .cff()
            .unwrap_or_else(|| panic!("{path}: no CFF outlines"));
        std::fs::write(cff_out, cff).unwrap();
    }

    let mut json = String::from("{\"glyph_map\": [");
    for (i, (old, new)) in result.glyph_map().iter().enumerate() {
        let sep = if i > 0 { ", " } else { "" };
        write!(json, "{sep}[{}, {}]", old.0, new.0).unwrap();
    }
    json.push_str("], \"to_unicode\": {");
    for (i, (glyph, text)) in result.to_unicode().enumerate() {
        let sep = if i > 0 { ", " } else { "" };
        write!(json, "{sep}\"{}\": \"", glyph.0).unwrap();
        for ch in text.chars() {
            match ch {
                '"' | '\\' => write!(json, "\\{ch}").unwrap(),
                c if u32::from(c) < 0x20 => write!(json, "\\u{:04x}", u32::from(c)).unwrap(),
                c => json.push(c),
            }
        }
        json.push('"');
    }
    json.push_str("}, \"widths\": [");
    for (i, w) in result.widths().iter().enumerate() {
        let sep = if i > 0 { ", " } else { "" };
        write!(json, "{sep}{w}").unwrap();
    }
    json.push_str("], \"cids\": ");
    if result.is_cid_keyed() {
        json.push('[');
        for g in 0..result.glyph_count() {
            let sep = if g > 0 { ", " } else { "" };
            write!(json, "{sep}{}", result.cid(GlyphId(g)).unwrap()).unwrap();
        }
        json.push(']');
    } else {
        json.push_str("null");
    }
    match result.bounds() {
        Some([a, b, c, d]) => write!(json, ", \"bounds\": [{a}, {b}, {c}, {d}]").unwrap(),
        None => json.push_str(", \"bounds\": null"),
    }
    writeln!(json, ", \"units_per_em\": {}}}", result.units_per_em).unwrap();
    print!("{json}");
}

fn parse_location(list: &str) -> Variations {
    list.split(',')
        .filter(|p| !p.is_empty())
        .map(|part| {
            let (tag, value) = part.split_once('=').expect("TAG=VALUE");
            let tag: [u8; 4] = tag.as_bytes().try_into().expect("a four-letter tag");
            (Tag(tag), value.parse::<f32>().unwrap())
        })
        .collect()
}

fn parse_gids(list: &str) -> Vec<u32> {
    let mut gids = Vec::new();
    for part in list.split(',').filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => gids.extend(a.parse::<u32>().unwrap()..=b.parse().unwrap()),
            None => gids.push(part.parse().unwrap()),
        }
    }
    gids
}
