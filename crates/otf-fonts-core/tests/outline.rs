//! Outlines, advances and variations on the fonts in `corpus/fonts`.
//!
//! Expected outlines come from fontTools 4.69.1 (`SVGPathPen` over
//! `TTFont.getGlyphSet(location=...)`). The full-corpus comparison is
//! `scripts/check-fonttools.py` (`tsr fonttools`).

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use otf_fonts_core::{Error, Font, GlyphId, Path, PathCommand, Pen, Tag, Variations};

fn corpus(name: &str) -> Arc<[u8]> {
    let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .into()
}

/// The path in fontTools' `SVGPathPen` form: y up, absolute commands, `H`/`V`
/// for axis-aligned lines, integers where the value is whole.
fn fonttools_svg(path: &Path) -> String {
    fn n(v: f32) -> String {
        if v.fract() == 0.0 {
            format!("{}", v as i64)
        } else {
            format!("{v}")
        }
    }
    let mut out = Vec::new();
    let mut at = (0.0f32, 0.0f32);
    for c in &path.commands {
        match *c {
            PathCommand::MoveTo(x, y) => {
                out.push(format!("M{} {}", n(x), n(y)));
                at = (x, y);
            }
            PathCommand::LineTo(x, y) => {
                if y == at.1 {
                    out.push(format!("H{}", n(x)));
                } else if x == at.0 {
                    out.push(format!("V{}", n(y)));
                } else {
                    out.push(format!("L{} {}", n(x), n(y)));
                }
                at = (x, y);
            }
            PathCommand::QuadTo(a, b, x, y) => {
                out.push(format!("Q{} {} {} {}", n(a), n(b), n(x), n(y)));
                at = (x, y);
            }
            PathCommand::CurveTo(a, b, c, d, x, y) => {
                out.push(format!(
                    "C{} {} {} {} {} {}",
                    n(a),
                    n(b),
                    n(c),
                    n(d),
                    n(x),
                    n(y)
                ));
                at = (x, y);
            }
            PathCommand::Close => out.push("Z".into()),
        }
    }
    out.concat()
}

#[test]
fn truetype_outline_matches_fonttools() {
    let font = Font::from_bytes(corpus("NotoSansHebrew-Regular.ttf"), 0).unwrap();
    let lamed = font.glyph_id('ל').unwrap();
    assert_eq!(lamed, GlyphId(55));
    let instance = font.instance(1000.0, &Variations::new()).unwrap();
    assert_eq!(instance.advance(lamed), Some(522.0));
    assert_eq!(
        fonttools_svg(&instance.path(lamed).unwrap()),
        "M126 593H487L477 535L298 0H203L378 517H34V749L126 760Z"
    );
}

#[test]
fn cff2_outline_matches_fonttools_at_default_and_bold() {
    let font = Font::from_bytes(corpus("Cantarell-VF.otf"), 0).unwrap();
    let l = font.glyph_id('l').unwrap();
    assert_eq!(l, GlyphId(349));

    let regular = font.instance(1000.0, &Variations::new()).unwrap();
    assert_eq!(regular.advance(l), Some(278.0));
    assert_eq!(
        fonttools_svg(&regular.path(l).unwrap()),
        "M192 -6C218 -6 249 0 268 10L250 66C238 61 227 58 215 58C181 58 163 81 163 118\
         V739H83V108C83 39 126 -6 192 -6Z"
    );

    let bold = font
        .instance(1000.0, &Variations::new().set(Tag::new(b"wght"), 800.0))
        .unwrap();
    assert_eq!(bold.advance(l), Some(331.0));
    assert_eq!(
        fonttools_svg(&bold.path(l).unwrap()),
        "M224 -8C261 -8 300 -1 333 11L299 125C289 122 278 121 272 121C246 121 232 137 232 168\
         V739H62V147C62 48 121 -8 224 -8Z"
    );
}

#[test]
fn variation_values_clamp_and_unknown_axes_are_ignored() {
    let font = Font::from_bytes(corpus("Cantarell-VF.otf"), 0).unwrap();
    let l = font.glyph_id('l').unwrap();
    let path_at = |v: Variations| font.instance(1000.0, &v).unwrap().path(l).unwrap();

    let max = path_at(Variations::new().set(Tag::new(b"wght"), 800.0));
    let beyond = path_at(Variations::new().set(Tag::new(b"wght"), 5000.0));
    assert_eq!(max, beyond, "clamped to the axis maximum");

    let default = path_at(Variations::new());
    let unknown = path_at(Variations::new().set(Tag::new(b"XXXX"), 1.0));
    assert_eq!(default, unknown);

    // A static font ignores variations entirely.
    let hebrew = Font::from_bytes(corpus("NotoSansHebrew-Regular.ttf"), 0).unwrap();
    let g = hebrew.glyph_id('ל').unwrap();
    let a = hebrew.instance(1000.0, &Variations::new()).unwrap();
    let b = hebrew
        .instance(1000.0, &Variations::new().set(Tag::new(b"wght"), 900.0))
        .unwrap();
    assert_eq!(a.path(g).unwrap(), b.path(g).unwrap());
}

#[test]
fn variable_metrics_follow_location() {
    // Cantarell has MVAR; ascent and descent do not vary in it, but the call
    // must succeed at any location and match the default where nothing varies.
    let font = Font::from_bytes(corpus("Cantarell-VF.otf"), 0).unwrap();
    let default = font.metrics(1000.0).unwrap();
    let bold = font
        .instance(1000.0, &Variations::new().set(Tag::new(b"wght"), 800.0))
        .unwrap()
        .metrics()
        .unwrap();
    assert_eq!(default.ascent, bold.ascent);
    assert_eq!(default.units_per_em, bold.units_per_em);
}

/// Scaled outlines are quantized to 1/64 unit (26.6 fixed point, as FreeType).
#[test]
fn outlines_scale_linearly() {
    let font = Font::from_bytes(corpus("NotoSansHebrew-Regular.ttf"), 0).unwrap();
    let g = font.glyph_id('ל').unwrap();
    let units = font.instance(1000.0, &Variations::new()).unwrap();
    let small = font.instance(10.0, &Variations::new()).unwrap();
    let a = units.path(g).unwrap().commands;
    let b = small.path(g).unwrap().commands;
    assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(&b) {
        if let (PathCommand::LineTo(x0, y0), PathCommand::LineTo(x1, y1)) = (a, b) {
            assert!((x0 / 100.0 - x1).abs() <= 1.0 / 64.0 && (y0 / 100.0 - y1).abs() <= 1.0 / 64.0);
        }
    }
    assert!((small.advance(g).unwrap() - 5.22).abs() < 1e-4);
}

#[test]
fn empty_glyph_draws_nothing_and_missing_glyph_is_an_error() {
    let font = Font::from_bytes(corpus("NotoSansHebrew-Regular.ttf"), 0).unwrap();
    let instance = font.instance(1000.0, &Variations::new()).unwrap();
    let space = font.glyph_id(' ').unwrap();
    assert!(instance.path(space).unwrap().commands.is_empty());
    assert!(instance.advance(space).unwrap() > 0.0);

    let past_end = GlyphId(font.info().glyph_count);
    assert_eq!(
        instance.path(past_end).unwrap_err(),
        Error::NoOutline(past_end)
    );
    assert_eq!(instance.advance(past_end), None);
}

#[test]
fn every_glyph_draws_with_balanced_contours() {
    struct Count {
        open: bool,
        contours: usize,
    }
    impl Pen for Count {
        fn move_to(&mut self, _: f32, _: f32) {
            assert!(!self.open, "move_to inside an open contour");
            self.open = true;
            self.contours += 1;
        }
        fn line_to(&mut self, _: f32, _: f32) {
            assert!(self.open);
        }
        fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {
            assert!(self.open);
        }
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
            assert!(self.open);
        }
        fn close(&mut self) {
            assert!(self.open, "close without move_to");
            self.open = false;
        }
    }
    for name in ["NotoSansHebrew-Regular.ttf", "Cantarell-VF.otf"] {
        let font = Font::from_bytes(corpus(name), 0).unwrap();
        let instance = font.instance(16.0, &Variations::new()).unwrap();
        let mut total = 0;
        for g in 0..font.info().glyph_count {
            let mut pen = Count {
                open: false,
                contours: 0,
            };
            instance.outline(GlyphId(g), &mut pen).unwrap();
            assert!(!pen.open, "{name} glyph {g} left a contour open");
            total += pen.contours;
        }
        assert!(total > 100, "{name}: {total} contours");
    }
}

#[test]
fn instance_rejects_invalid_sizes_and_reports_its_settings() {
    let font = Font::from_bytes(corpus("Cantarell-VF.otf"), 0).unwrap();
    assert_eq!(
        font.instance(f32::NAN, &Variations::new())
            .unwrap_err()
            .to_string(),
        "invalid font size NaN"
    );
    let instance = font.instance(12.0, &Variations::new()).unwrap();
    assert_eq!(instance.size(), 12.0);
    assert_eq!(instance.font().index(), 0);
}

#[test]
fn svg_output_for_a_real_glyph() {
    let font = Font::from_bytes(corpus("NotoSansHebrew-Regular.ttf"), 0).unwrap();
    let g = font.glyph_id('ל').unwrap();
    let path = font
        .instance(1000.0, &Variations::new())
        .unwrap()
        .path(g)
        .unwrap();
    assert_eq!(
        path.to_svg(1),
        "M126 -593L487 -593L477 -535L298 0L203 0L378 -517L34 -517L34 -749L126 -760Z"
    );
}

/// `H`'s advance at `variations` in `NotoSansVF-Subset.ttf` (axes `wght`
/// 100–400–900, then `wdth` 62.5–100–100).
fn h_advance(font: &Font, variations: &Variations) -> f32 {
    let h = font.glyph_id('H').unwrap();
    font.instance(1000.0, variations)
        .unwrap()
        .advance(h)
        .unwrap()
}

#[test]
fn coordinates_are_one_value_per_axis_in_fvar_order() {
    let font = Font::from_bytes(corpus("NotoSansVF-Subset.ttf"), 0).unwrap();
    let tags: Vec<Tag> = font.info().axes.iter().map(|a| a.tag).collect();
    assert_eq!(tags, [Tag::new(b"wght"), Tag::new(b"wdth")]);
    let wght = Tag::new(b"wght");
    let wdth = Tag::new(b"wdth");

    // Both axes, by position: the same as setting them by tag, in any order.
    let both = Variations::from_coordinates(&font, &[543.2, 81.7]).unwrap();
    assert_eq!(both.settings(), &[(wght, 543.2), (wdth, 81.7)]);
    let by_tag = Variations::new().set(wdth, 81.7).set(wght, 543.2);
    // fontTools' instancer: 650 units.
    assert_eq!(h_advance(&font, &both), 650.0);
    assert_eq!(h_advance(&font, &by_tag), 650.0);

    // Too few: the rest stay at their defaults.
    let bold = Variations::from_coordinates(&font, &[700.0]).unwrap();
    assert_eq!(bold.settings(), &[(wght, 700.0)]);
    assert_eq!(h_advance(&font, &bold), 765.0);
    let none = Variations::from_coordinates(&font, &[]).unwrap();
    assert_eq!(none, Variations::new());
    assert_eq!(h_advance(&font, &none), 741.0);

    // Out of range: clamped.
    let beyond = Variations::from_coordinates(&font, &[5000.0, 0.0]).unwrap();
    let ends = Variations::from_coordinates(&font, &[900.0, 62.5]).unwrap();
    assert_eq!(h_advance(&font, &beyond), h_advance(&font, &ends));
}

#[test]
fn too_many_or_non_finite_coordinates_are_refused() {
    let font = Font::from_bytes(corpus("NotoSansVF-Subset.ttf"), 0).unwrap();
    let err = Variations::from_coordinates(&font, &[700.0, 100.0, 1.0]).unwrap_err();
    assert_eq!(err, Error::TooManyCoordinates { given: 3, axes: 2 });
    assert_eq!(err.to_string(), "3 variation values for a font with 2 axes");

    let err = Variations::from_coordinates(&font, &[f32::NAN]).unwrap_err();
    assert!(matches!(err, Error::InvalidCoordinate { axis, value }
        if axis == Tag::new(b"wght") && value.is_nan()));
    let err = Variations::from_coordinates(&font, &[700.0, f32::INFINITY]).unwrap_err();
    assert_eq!(
        err,
        Error::InvalidCoordinate {
            axis: Tag::new(b"wdth"),
            value: f32::INFINITY
        }
    );
    assert_eq!(err.to_string(), "invalid value inf for the 'wdth' axis");

    // A static font has no axes: only an empty list fits.
    let hebrew = Font::from_bytes(corpus("NotoSansHebrew-Regular.ttf"), 0).unwrap();
    assert_eq!(
        Variations::from_coordinates(&hebrew, &[]).unwrap(),
        Variations::new()
    );
    assert_eq!(
        Variations::from_coordinates(&hebrew, &[400.0]).unwrap_err(),
        Error::TooManyCoordinates { given: 1, axes: 0 }
    );
}

#[test]
fn tags_the_font_lacks_are_ignored_when_drawing() {
    let font = Font::from_bytes(corpus("NotoSansVF-Subset.ttf"), 0).unwrap();
    let stray = Variations::new().set(Tag::new(b"opsz"), 72.0);
    assert_eq!(
        h_advance(&font, &stray),
        h_advance(&font, &Variations::new())
    );
    // Setting a tag again replaces its value.
    let twice = Variations::new()
        .set(Tag::new(b"wght"), 100.0)
        .set(Tag::new(b"wght"), 700.0);
    assert_eq!(twice.settings(), &[(Tag::new(b"wght"), 700.0)]);
    assert_eq!(h_advance(&font, &twice), 765.0);
}

#[test]
fn instances_refuse_non_finite_variation_values() {
    let font = Font::from_bytes(corpus("NotoSansVF-Subset.ttf"), 0).unwrap();
    let wght = Tag::new(b"wght");
    let nan = Variations::new().set(wght, f32::NAN);
    assert!(matches!(
        font.instance(1000.0, &nan).unwrap_err(),
        Error::InvalidCoordinate { axis, value } if axis == wght && value.is_nan()
    ));
    // Infinity is refused rather than clamped to the axis's end.
    let inf = Variations::new().set(Tag::new(b"wdth"), f32::NEG_INFINITY);
    assert_eq!(
        font.instance(1000.0, &inf).unwrap_err(),
        Error::InvalidCoordinate {
            axis: Tag::new(b"wdth"),
            value: f32::NEG_INFINITY
        }
    );
    // Even for a tag the font lacks, and on a static font: the value is a bug
    // in the caller wherever it lands.
    let stray = Variations::new()
        .set(wght, 700.0)
        .set(Tag::new(b"opsz"), f32::INFINITY);
    assert!(font.instance(1000.0, &stray).is_err());
    let hebrew = Font::from_bytes(corpus("NotoSansHebrew-Regular.ttf"), 0).unwrap();
    assert!(hebrew.instance(16.0, &nan).is_err());
    // A bad size is reported before the variations.
    assert_eq!(
        font.instance(0.0, &nan).unwrap_err(),
        Error::InvalidSize(0.0)
    );
    // Finite values, even far outside the axis, still clamp.
    let far = Variations::new().set(wght, 1.0e9);
    assert_eq!(h_advance(&font, &far), 766.0);
}
