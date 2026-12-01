//! Lists the fonts this machine has, and checks the scan.
//!
//! ```text
//! cargo run -p otf-fonts-system --example fonts [-- --verify] [-- --match FAMILY]
//! ```
//!
//! `--verify` loads every face in full and checks that the description the
//! scan read from a few tables (names, weight, width, style, axes) is the
//! same; it exits non-zero on any difference.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::Instant;

use otf_fonts_core::{Collection, Generic, Query};
use otf_fonts_system::add_system_fonts;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let started = Instant::now();
    let mut fonts = Collection::new();
    let report = add_system_fonts(&mut fonts);
    println!(
        "{} faces from {} files in {:?} ({} skipped, {} bundled, truncated: {})",
        report.faces,
        report.files,
        started.elapsed(),
        report.skipped.len(),
        report.bundled,
        report.truncated
    );
    for (path, why) in &report.skipped {
        println!("  skipped {}: {why}", path.display());
    }
    for generic in [
        Generic::SansSerif,
        Generic::Serif,
        Generic::Monospace,
        Generic::SystemUi,
    ] {
        let m = fonts.match_font(&Query::generic(generic));
        let name = m.map(|m| fonts.info(m.face).unwrap().full_name.clone());
        println!("{generic:?}: {name:?}");
    }
    if let Some(i) = args.iter().position(|a| a == "--match") {
        let family = args.get(i + 1).expect("--match FAMILY");
        for weight in [100.0, 400.0, 700.0, 900.0] {
            let m = fonts.match_font(&Query::family(family).weight(weight));
            let name = m.as_ref().map(|m| {
                (
                    fonts.info(m.face).unwrap().full_name.clone(),
                    m.variations.clone(),
                )
            });
            println!("{family} {weight}: {name:?}");
        }
    }
    if args.iter().any(|a| a == "--verify") {
        let mut differences = 0;
        let started = Instant::now();
        let faces: Vec<_> = fonts.faces().map(|(id, info)| (id, info.clone())).collect();
        for (id, described) in &faces {
            let Some(font) = fonts.font(*id) else {
                println!("✗ face {}: does not load", id.0);
                differences += 1;
                continue;
            };
            if font.info() != *described {
                println!(
                    "✗ {:?}: the scan's description differs",
                    described.full_name
                );
                differences += 1;
            }
        }
        println!(
            "verified {} faces in {:?}: {differences} differences",
            faces.len(),
            started.elapsed()
        );
        if differences > 0 {
            std::process::exit(1);
        }
    }
}
