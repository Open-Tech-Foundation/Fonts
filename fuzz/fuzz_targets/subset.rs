//! Subset hostile fonts, and sound ones in hostile ways. Every outcome must be
//! a subset that loads, or an error.
//!
//! For half of the inputs, by their length, and all that are not a font file,
//! the last bytes are a plan: a committed font, options, a few bytes of the
//! font to change, and the glyphs to keep. Most changes to a whole font file
//! damage a table so that no subset can be made, and this is how the rest is
//! tested. The other inputs are a font file; its first glyphs and those of a
//! short mixed-script text are kept, with options picked from the input's
//! length. The options also pin a variable font's axes at their extremes
//! (instancing) half the time.
//!
//! skera panics on some damaged fonts (D20); `subset` turns those panics into
//! `Error::Subset`. This target lets a panic unwind to that guard only when
//! it comes from skera's code, so fuzzing goes on past known skera bugs and
//! still stops on anything the guard cannot contain: a panic anywhere else,
//! a stack overflow, a hang or runaway memory. The known reproducers are in
//! `seeds/subset/skera-*`.
//!
//! An input reaches the target if a subset is made and loads.
#![no_main]

use std::sync::{Arc, Once, OnceLock};

use libfuzzer_sys::fuzz_target;
use otf_fonts_fuzz::record;
use otf_fonts_core::{Font, GlyphId, Variations};
use otf_fonts_subset::{GlyphSet, SubsetOptions, subset};

fn tolerate_skera_panics() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        // libFuzzer's hook aborts on every panic; keep that for all but skera.
        let abort = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let in_skera = info
                .location()
                .is_some_and(|l| l.file().contains("/skera-"));
            if !in_skera {
                abort(info);
            }
        }));
    });
}

fuzz_target!(|data: &[u8]| {
    record(run(data));
});

/// The committed fonts with outlines.
fn fonts() -> &'static [Vec<u8>] {
    static FONTS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../corpus/fonts/");
        [
            "NotoSansJP-Subset.otf",
            "NotoSansVF-Colr.ttf",
            "NotoSansVF-Subset.ttf",
            "NotoSansHebrew-Regular.ttf",
            "LongContext-Test.ttf",
            "NotoSansTamil-Regular.ttf",
            "Cantarell-VF.otf",
        ]
        .map(|name| std::fs::read(format!("{dir}{name}")).unwrap())
        .into()
    })
}

/// A font, option bits, and glyphs to keep, from a plan.
fn planned(plan: &[u8]) -> Option<(Vec<u8>, usize, Vec<usize>)> {
    let (&[font, a, b, changes], mut rest) = plan.split_first_chunk::<4>()?;
    let mut font = fonts()[usize::from(font) % fonts().len()].clone();
    // Half of the plans leave the font as it is.
    for _ in 0..(changes % 8).saturating_sub(4) {
        let (&[hi, lo, value], more) = rest.split_first_chunk::<3>()?;
        let at = usize::from(u16::from_be_bytes([hi, lo])) * font.len() >> 16;
        font[at] = value;
        rest = more;
    }
    let glyphs = rest.chunks_exact(2);
    let glyphs = glyphs.map(|c| usize::from(u16::from_be_bytes([c[0], c[1]])));
    let bits = usize::from(u16::from_be_bytes([a, b]));
    Some((font, bits, glyphs.collect()))
}

fn run(data: &[u8]) -> bool {
    tolerate_skera_panics();
    let is_font = matches!(data.get(..4), Some([0, 1, 0, 0] | b"OTTO" | b"true" | b"ttcf"));
    let plan = if is_font && data.len() & 64 == 0 {
        None
    } else {
        planned(&data[data.len().saturating_sub(48)..])
    };
    let (bytes, bits, chosen) = plan.unwrap_or_else(|| (data.to_vec(), data.len(), Vec::new()));
    let Ok(font) = Font::from_bytes(Arc::from(bytes), 0) else {
        return false;
    };
    let count = font.info().glyph_count;
    let mut glyphs = GlyphSet::from_text(&font, "Ag fi வணக்கம் مرحبا");
    if chosen.is_empty() {
        glyphs.extend((0..count.min(24)).map(GlyphId));
    } else {
        let ids = chosen.iter().map(|&g| g as u32 % count.max(1));
        glyphs.extend(ids.map(GlyphId));
    }
    let mut options = SubsetOptions::new()
        .hinting(bits & 1 == 0)
        .layout(bits & 2 != 0)
        .retain_gids(bits & 4 != 0)
        .desubroutinize(bits & 8 != 0);
    options.ignore_embedding_permissions = true;
    if bits & 16 != 0 {
        let location: Variations = (font.info().axes.iter().enumerate())
            .map(|(i, a)| (a.tag, if (bits >> (5 + i % 8)) & 1 == 0 { a.min } else { a.max }))
            .collect();
        options = options.instance(&location);
    }
    let result = subset(&font, &glyphs, &options);
    if let Ok(result) = &result {
        let again = Font::from_bytes(result.data.clone().into(), 0).unwrap();
        assert_eq!(again.info().glyph_count, result.glyph_count());
        assert_eq!(result.widths().len() as u32, result.glyph_count());
    }
    result.is_ok()
}
