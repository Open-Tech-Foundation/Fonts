//! The platform's own colour emoji font, read through core and shaping:
//!
//! - macOS: Apple Color Emoji, `sbix`;
//! - Windows: Segoe UI Emoji, `COLR`;
//! - Linux: Noto Color Emoji where installed, usually `CBDT`.
//!
//! These fonts cannot be committed, so the test reads them where the system
//! has them (docs/DECISIONS.md D34). With `OTF_FONTS_EXPECT=system`, as the
//! macOS and Windows CI jobs set it, a missing font fails the test; otherwise
//! it is skipped. Placement against macOS's own renderer is
//! `scripts/check-apple-emoji.py`.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use otf_fonts_core::{
    Brush, ColorPainter, CompositeMode, Font, GlyphId, Rect, Transform, Variations,
};
use otf_fonts_shape::{ShapeOptions, Shaper};

/// The emoji font of this platform and what it must hold, if a known one
/// is installed.
fn system_emoji() -> Option<(PathBuf, Kind)> {
    let candidates: &[(&str, Kind)] = if cfg!(target_os = "macos") {
        &[("/System/Library/Fonts/Apple Color Emoji.ttc", Kind::Bitmap)]
    } else if cfg!(windows) {
        &[(r"C:\Windows\Fonts\seguiemj.ttf", Kind::Colr)]
    } else {
        &[
            (
                "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
                Kind::Bitmap,
            ),
            ("/usr/share/fonts/noto/NotoColorEmoji.ttf", Kind::Bitmap),
            (
                "/usr/share/fonts/google-noto-color-emoji-fonts/NotoColorEmoji.ttf",
                Kind::Bitmap,
            ),
        ]
    };
    candidates
        .iter()
        .map(|&(path, kind)| (PathBuf::from(path), kind))
        .find(|(path, _)| path.exists())
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum Kind {
    /// `sbix` or `CBDT`.
    Bitmap,
    /// `COLR`.
    Colr,
}

/// Required on the CI runners whose images ship an emoji font. Linux runner
/// images do not promise one, so Linux only checks it when present.
fn required() -> bool {
    std::env::var("OTF_FONTS_EXPECT").as_deref() == Ok("system")
        && (cfg!(target_os = "macos") || cfg!(windows))
}

/// Emoji from across Unicode's emoji blocks, all in every platform font.
const EMOJI: &str = "😀😂😍🤔😎👍👋🙏💪👀🐶🐱🦊🐼🌍🌈🔥💧🍎🍕🎉🎈⚽🚗🏠💡📚✅";
/// Sequences that must shape to one cluster that draws: a flag (regional
/// indicators; first, as Windows has none), a ZWJ family, a skin tone and
/// a keycap. Apple's and Noto's fonts precompose each into one glyph (Apple
/// with `morx`, Noto with `GSUB`). Segoe UI Emoji builds a ZWJ family from
/// its members' glyphs, overlapped by `GPOS` in one cluster.
const SEQUENCES: [&str; 4] = ["🇮🇳", "👨\u{200D}👩\u{200D}👧", "👍🏽", "1\u{FE0F}\u{20E3}"];

#[test]
fn the_system_emoji_font_draws() {
    let Some((path, kind)) = system_emoji() else {
        assert!(!required(), "no emoji font on this system");
        eprintln!("skipped: no known emoji font on this system");
        return;
    };
    eprintln!("{}: expecting {kind:?}", path.display());
    let data: std::sync::Arc<[u8]> = std::fs::read(&path).unwrap().into();
    let font = Font::from_bytes(data, 0).unwrap();
    let upem = f32::from(font.info().units_per_em);
    let instance = font.instance(upem, &Variations::new()).unwrap();

    let check = |glyph: GlyphId, what: &str| match kind {
        Kind::Bitmap => {
            let bitmap = font
                .bitmap(glyph, 64.0)
                .unwrap()
                .unwrap_or_else(|| panic!("{what}: no bitmap for glyph {}", glyph.0));
            assert!(bitmap.width > 0 && bitmap.height > 0, "{what}");
            // The image covers about an em, around the glyph's advance.
            let r = bitmap.rect;
            let advance = instance.advance(glyph).unwrap();
            let (w, h) = (r.x_max - r.x_min, r.y_max - r.y_min);
            assert!(
                (0.3 * upem..=1.6 * upem).contains(&h) && w <= 1.6 * advance,
                "{what}: image {r:?} for advance {advance}, {upem} units per em"
            );
            assert!(
                r.x_min >= -0.3 * advance && r.x_max <= 1.3 * advance,
                "{what}: image {r:?} for advance {advance}"
            );
            assert!(
                r.y_min < 0.1 * upem && r.y_max > 0.5 * upem,
                "{what}: {r:?}"
            );
        }
        Kind::Colr => {
            let mut walk = Count::default();
            let format = instance.paint_color(glyph, &mut walk).unwrap();
            assert!(format.is_some(), "{what}: no COLR glyph {}", glyph.0);
            assert!(walk.fills > 0, "{what}: nothing filled");
            assert_eq!(walk.depth, 0, "{what}: unbalanced walk");
        }
    };

    // Whether the glyph has colour data of the expected kind.
    let draws = |glyph: GlyphId| match kind {
        Kind::Bitmap => font.bitmap(glyph, 64.0).unwrap().is_some(),
        Kind::Colr => instance.color_format(glyph).unwrap().is_some(),
    };

    if kind == Kind::Bitmap {
        assert!(!font.bitmap_sizes().unwrap().is_empty());
    } else {
        assert!(font.palette_count().unwrap() > 0);
        assert!(instance.color_format(GlyphId(0)).is_ok());
    }
    for ch in EMOJI.chars() {
        let glyph = font
            .glyph_id(ch)
            .unwrap_or_else(|| panic!("U+{:X} not mapped", u32::from(ch)));
        check(glyph, &format!("U+{:X}", u32::from(ch)));
    }
    let shaper = Shaper::new(&font, &Variations::new()).unwrap();
    for sequence in SEQUENCES {
        // Segoe UI Emoji has no country flags, by Microsoft's choice.
        if cfg!(windows) && sequence == SEQUENCES[0] {
            continue;
        }
        let glyphs = shaper.shape(sequence, &ShapeOptions::new(upem)).unwrap();
        // One cluster: the sequence is drawn as a unit, not as its parts.
        assert!(
            glyphs.iter().all(|g| g.cluster == 0),
            "{sequence:?} shaped to more than one cluster: {glyphs:?}"
        );
        // Something draws, and nothing that does not draw takes space (a
        // joiner left over would show as a gap or a box).
        assert!(
            glyphs.iter().any(|g| draws(g.id)),
            "{sequence:?}: no glyph draws: {glyphs:?}"
        );
        for glyph in &glyphs {
            if draws(glyph.id) {
                check(glyph.id, sequence);
            } else {
                assert_eq!(glyph.x_advance, 0.0, "{sequence:?}: {glyphs:?}");
            }
        }
        if kind == Kind::Bitmap {
            assert_eq!(glyphs.len(), 1, "{sequence:?} not precomposed: {glyphs:?}");
        }
    }
}

/// Counts fills and checks that pushes and pops balance.
#[derive(Default)]
struct Count {
    fills: usize,
    depth: i64,
}

impl ColorPainter for Count {
    fn push_transform(&mut self, _: Transform) {
        self.depth += 1;
    }
    fn pop_transform(&mut self) {
        self.depth -= 1;
    }
    fn push_clip_glyph(&mut self, _: GlyphId) {
        self.depth += 1;
    }
    fn push_clip_box(&mut self, _: Rect) {
        self.depth += 1;
    }
    fn pop_clip(&mut self) {
        self.depth -= 1;
    }
    fn fill(&mut self, _: Brush<'_>) {
        self.fills += 1;
    }
    fn push_layer(&mut self, _: CompositeMode) {
        self.depth += 1;
    }
    fn pop_layer(&mut self) {
        self.depth -= 1;
    }
}
