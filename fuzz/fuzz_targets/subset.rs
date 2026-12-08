//! Subset hostile fonts. The input is a font file; the first glyphs and the
//! glyphs of a short mixed-script text are kept, with options picked from the
//! input's length, which also pins a variable font's axes at their extremes
//! (instancing) half the time. Every outcome must be a subset that loads, or
//! an error.
//!
//! skera panics on some damaged fonts (D20); `subset` turns those panics into
//! `Error::Subset`. This target lets a panic unwind to that guard only when
//! it comes from skera's code, so fuzzing goes on past known skera bugs and
//! still stops on anything the guard cannot contain: a panic anywhere else,
//! a stack overflow, a hang or runaway memory. The known reproducers are in
//! `seeds/subset/skera-*`.
#![no_main]

use std::sync::{Arc, Once};

use libfuzzer_sys::fuzz_target;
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
    tolerate_skera_panics();
    let Ok(font) = Font::from_bytes(Arc::from(data), 0) else {
        return;
    };
    let mut glyphs = GlyphSet::from_text(&font, "Ag fi வணக்கம் مرحبا");
    glyphs.extend((0..font.info().glyph_count.min(24)).map(GlyphId));
    let bits = data.len();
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
    if let Ok(result) = subset(&font, &glyphs, &options) {
        let again = Font::from_bytes(result.data.clone().into(), 0).unwrap();
        assert_eq!(again.info().glyph_count, result.glyph_count());
        assert_eq!(result.widths().len() as u32, result.glyph_count());
    }
});
