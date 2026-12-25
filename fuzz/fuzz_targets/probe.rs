//! Describe hostile font files the way a system scan does: from the table
//! directory and a few tables. Every outcome is a list of faces that answer
//! `info` and `chars` without panicking, or an error.
//!
//! An input reaches the target if it has a face.
#![no_main]

use std::io::Cursor;

use libfuzzer_sys::fuzz_target;
use otf_fonts_fuzz::record;
use otf_fonts_core::{Collection, Query};
use otf_fonts_system::probe_faces;

fuzz_target!(|data: &[u8]| {
    record(run(data));
});

fn run(data: &[u8]) -> bool {
    let Ok(faces) = probe_faces(&mut Cursor::new(data), data.len() as u64) else {
        return false;
    };
    let mut collection = Collection::new();
    for face in &faces {
        let info = face.info();
        let _ = face.chars().count();
        collection.add(face.clone());
        if let Some(name) = info.family_names.first() {
            let _ = collection.match_font(&Query::family(name).weight(info.weight));
        }
    }
    let _ = collection.stack(&Query::family("x"), "Ag வ م");
    !faces.is_empty()
}
