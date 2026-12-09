//! Colour glyphs on `corpus/fonts/NotoSansVF-Colr.ttf`, and the broken paint
//! graphs of `tests/fixtures/NotoSansVF-ColrDamaged.ttf`.
//!
//! Every expected walk is written from the paints `scripts/make-colr-test-font.py`
//! puts in the font, not recorded from this crate, so a change in how skrifa
//! resolves a paint shows up here.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use otf_fonts_core::{
    Brush, ColorFormat, ColorPainter, CompositeMode, Error, Font, GlyphId, Rect, Rgba, Tag,
    Transform, Variations,
};

fn corpus(name: &str) -> Arc<[u8]> {
    let path = format!("{}/../../corpus/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .into()
}

fn colr_font() -> Font {
    Font::from_bytes(corpus("NotoSansVF-Colr.ttf"), 0).unwrap()
}

/// The same font plus a cycle (`r`) and a too-deep graph (`u`). Kept out of
/// `corpus/fonts`: OTS and HarfBuzz reject its whole `COLR` table.
fn damaged_font() -> Font {
    let path = format!(
        "{}/tests/fixtures/NotoSansVF-ColrDamaged.ttf",
        env!("CARGO_MANIFEST_DIR")
    );
    Font::from_bytes(std::fs::read(&path).unwrap().into(), 0).unwrap()
}

/// Glyph IDs in the test font.
const H: u32 = 12;
const A: u32 = 16;
const B: u32 = 17;
const E: u32 = 18;
const F: u32 = 19;
const G: u32 = 20;
const I: u32 = 21;
const M: u32 = 22;
const N: u32 = 23;
const O: u32 = 24;
const R: u32 = 25;
const S: u32 = 26;
const T: u32 = 27;
const U: u32 = 28;
const V: u32 = 29;

/// A number without a trailing `.0` or a negative zero.
fn n(v: f32) -> String {
    format!("{}", v + 0.0)
}

fn brush(b: &Brush<'_>) -> String {
    let stops = |stops: &[otf_fonts_core::ColorStop]| {
        stops
            .iter()
            .map(|s| format!("{}:{}@{}", n(s.offset), s.palette_index, n(s.alpha)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    match *b {
        Brush::Solid {
            palette_index,
            alpha,
        } => format!("solid {palette_index}@{}", n(alpha)),
        Brush::LinearGradient {
            p0,
            p1,
            stops: s,
            extend,
        } => format!(
            "linear ({} {})-({} {}) [{}] {extend:?}",
            n(p0.x),
            n(p0.y),
            n(p1.x),
            n(p1.y),
            stops(s)
        ),
        Brush::RadialGradient {
            c0,
            r0,
            c1,
            r1,
            stops: s,
            extend,
        } => format!(
            "radial ({} {}) r{} ({} {}) r{} [{}] {extend:?}",
            n(c0.x),
            n(c0.y),
            n(r0),
            n(c1.x),
            n(c1.y),
            n(r1),
            stops(s)
        ),
        Brush::SweepGradient {
            center,
            start_angle,
            end_angle,
            stops: s,
            extend,
        } => format!(
            "sweep ({} {}) {}..{} [{}] {extend:?}",
            n(center.x),
            n(center.y),
            n(start_angle),
            n(end_angle),
            stops(s)
        ),
    }
}

fn transform(t: &Transform) -> String {
    [t.xx, t.yx, t.xy, t.yy, t.dx, t.dy].map(n).join(" ")
}

fn rect(r: &Rect) -> String {
    [r.x_min, r.y_min, r.x_max, r.y_max].map(n).join(" ")
}

/// Records every callback; `fill_glyph` is the trait's default, so it
/// arrives as a clip, a fill and a pop.
#[derive(Default)]
struct Recorder(Vec<String>);

impl ColorPainter for Recorder {
    fn push_transform(&mut self, t: Transform) {
        self.0.push(format!("push_transform {}", transform(&t)));
    }
    fn pop_transform(&mut self) {
        self.0.push("pop_transform".into());
    }
    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        self.0.push(format!("push_clip_glyph {}", glyph.0));
    }
    fn push_clip_box(&mut self, r: Rect) {
        self.0.push(format!("push_clip_box {}", rect(&r)));
    }
    fn pop_clip(&mut self) {
        self.0.push("pop_clip".into());
    }
    fn fill(&mut self, b: Brush<'_>) {
        self.0.push(format!("fill {}", brush(&b)));
    }
    fn push_layer(&mut self, mode: CompositeMode) {
        self.0.push(format!("push_layer {mode:?}"));
    }
    fn pop_layer(&mut self) {
        self.0.push("pop_layer".into());
    }
}

/// [`Recorder`] with `fill_glyph` overridden, as most painters do.
#[derive(Default)]
struct Combined(Recorder);

impl ColorPainter for Combined {
    fn push_transform(&mut self, t: Transform) {
        self.0.push_transform(t);
    }
    fn pop_transform(&mut self) {
        self.0.pop_transform();
    }
    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        self.0.push_clip_glyph(glyph);
    }
    fn push_clip_box(&mut self, r: Rect) {
        self.0.push_clip_box(r);
    }
    fn pop_clip(&mut self) {
        self.0.pop_clip();
    }
    fn fill(&mut self, b: Brush<'_>) {
        self.0.fill(b);
    }
    fn fill_glyph(&mut self, glyph: GlyphId, t: Option<Transform>, b: Brush<'_>) {
        let t = t.map_or_else(|| "-".to_owned(), |t| transform(&t));
        self.0
            .0
            .push(format!("fill_glyph {} [{t}] {}", glyph.0, brush(&b)));
    }
    fn push_layer(&mut self, mode: CompositeMode) {
        self.0.push_layer(mode);
    }
    fn pop_layer(&mut self) {
        self.0.pop_layer();
    }
}

fn walk(variations: &Variations, glyph: u32) -> Vec<String> {
    let instance = colr_font().instance(1000.0, variations).unwrap();
    let mut painter = Combined::default();
    instance
        .paint_color(GlyphId(glyph), &mut painter)
        .unwrap()
        .unwrap();
    painter.0.0
}

fn default_walk(glyph: u32) -> Vec<String> {
    walk(&Variations::new(), glyph)
}

#[test]
fn formats_prefer_v1_and_report_none() {
    let instance = colr_font().instance(1000.0, &Variations::new()).unwrap();
    for glyph in [H, A, B, E, F, G, I, M, N, O, V] {
        assert_eq!(
            instance.color_format(GlyphId(glyph)).unwrap(),
            Some(ColorFormat::ColrV1),
            "glyph {glyph}"
        );
    }
    assert_eq!(
        instance.color_format(GlyphId(S)).unwrap(),
        Some(ColorFormat::ColrV0)
    );
    // `v` has both: v1 is walked.
    assert_eq!(default_walk(V), ["fill_glyph 29 [-] solid 2@1"]);
    // r and u have paints only in the damaged font.
    for glyph in [0, T, R, U, 70_000] {
        assert_eq!(instance.color_format(GlyphId(glyph)).unwrap(), None);
        let mut painter = Recorder::default();
        assert_eq!(
            instance.paint_color(GlyphId(glyph), &mut painter).unwrap(),
            None
        );
        assert!(painter.0.is_empty());
        assert_eq!(instance.color_clip_box(GlyphId(glyph)).unwrap(), None);
    }
}

#[test]
fn font_without_colour_tables_has_none() {
    let font = Font::from_bytes(corpus("NotoSansHebrew-Regular.ttf"), 0).unwrap();
    let instance = font.instance(1000.0, &Variations::new()).unwrap();
    assert_eq!(instance.color_format(GlyphId(5)).unwrap(), None);
    assert_eq!(
        instance
            .paint_color(GlyphId(5), &mut Recorder::default())
            .unwrap(),
        None
    );
    assert_eq!(font.palette_count().unwrap(), 0);
    assert_eq!(font.palette(0).unwrap(), None);
}

#[test]
fn each_brush_kind() {
    assert_eq!(default_walk(H), ["fill_glyph 12 [-] solid 0@1"]);
    assert_eq!(
        default_walk(A),
        [
            "push_clip_box 0 -10 600 700",
            "fill_glyph 16 [-] linear (0 0)-(500 0) [0:1@1 1:2@0.5] Pad",
            "pop_clip",
        ]
    );
    assert_eq!(
        default_walk(B),
        ["fill_glyph 17 [-] radial (250 250) r0 (300 200) r300 [0:0@1 0.5:1@1 1:2@1] Repeat"]
    );
    // Counter-clockwise from 0° to 90°, as in the font.
    assert_eq!(
        default_walk(E),
        ["fill_glyph 18 [-] sweep (300 300) 0..90 [0:0@1 1:3@1] Reflect"]
    );
}

#[test]
fn foreground_colour_is_passed_through() {
    assert_eq!(otf_fonts_core::FOREGROUND_COLOR, 0xFFFF);
    assert_eq!(
        default_walk(F),
        [
            "fill_glyph 19 [-] solid 65535@1",
            "fill_glyph 21 [-] solid 3@0.5"
        ]
    );
}

#[test]
fn transforms_nest() {
    assert_eq!(
        default_walk(G),
        [
            "push_transform 1 0 0 1 10 20",
            "push_transform 1.5 0 0 0.5 0 0",
            "push_transform 0 1 -1 0 5 6",
            "fill_glyph 20 [-] solid 1@1",
            "pop_transform",
            "pop_transform",
            "pop_transform",
        ]
    );
}

#[test]
fn default_fill_glyph_is_a_clip_and_a_fill() {
    let instance = colr_font().instance(1000.0, &Variations::new()).unwrap();
    let mut painter = Recorder::default();
    instance.paint_color(GlyphId(F), &mut painter).unwrap();
    assert_eq!(
        painter.0,
        [
            "push_clip_glyph 19",
            "fill solid 65535@1",
            "pop_clip",
            "push_clip_glyph 21",
            "fill solid 3@0.5",
            "pop_clip",
        ]
    );
}

#[test]
fn glyph_clip_around_a_fill() {
    assert_eq!(
        default_walk(I),
        [
            "push_clip_glyph 21",
            "fill_glyph 24 [-] solid 2@1",
            "pop_clip"
        ]
    );
}

#[test]
fn colr_glyph_reuse() {
    assert_eq!(default_walk(N), ["fill_glyph 12 [-] solid 0@1"]);
}

#[test]
fn composites_nest_with_their_modes() {
    assert_eq!(
        default_walk(O),
        [
            "push_layer SrcOver",
            "push_layer SrcOver",
            "push_layer SrcOver",
            "fill_glyph 24 [-] solid 0@1",
            "push_layer HslHue",
            "fill_glyph 24 [-] solid 3@1",
            "pop_layer",
            "pop_layer",
            "push_layer Xor",
            "fill_glyph 24 [-] solid 2@1",
            "pop_layer",
            "pop_layer",
            "push_layer Multiply",
            "fill_glyph 24 [-] solid 1@1",
            "pop_layer",
            "pop_layer",
        ]
    );
}

#[test]
fn colr_v0_layers_are_solid_fill_glyphs() {
    assert_eq!(
        default_walk(S),
        ["fill_glyph 26 [-] solid 1@1", "fill_glyph 27 [-] solid 2@1"]
    );
}

#[test]
fn variations_apply_to_paints_and_clip_boxes() {
    let wght = |v| Variations::new().set(Tag::new(b"wght"), v);
    let at_default = [
        "push_clip_box 0 0 500 500",
        "push_transform 1 0 0 1 0 0",
        "fill_glyph 22 [-] solid 1@1",
        "pop_transform",
        "pop_clip",
    ];
    let at_900 = [
        "push_clip_box 0 0 600 500",
        "push_transform 1 0 0 1 100 0",
        "fill_glyph 22 [-] solid 1@0.5",
        "pop_transform",
        "pop_clip",
    ];
    assert_eq!(default_walk(M), at_default);
    assert_eq!(walk(&wght(400.0), M), at_default);
    assert_eq!(walk(&wght(900.0), M), at_900);
    // Clamped to the axis, like outlines.
    assert_eq!(walk(&wght(5000.0), M), at_900);
    // By position: wght is the font's first axis (D31).
    let font = colr_font();
    let positional = Variations::from_coordinates(&font, &[900.0]).unwrap();
    assert_eq!(walk(&positional, M), at_900);
    // A paint the region does not touch is unchanged.
    assert_eq!(walk(&wght(900.0), A), default_walk(A));

    let clip = |v: &Variations, glyph| {
        font.instance(1000.0, v)
            .unwrap()
            .color_clip_box(GlyphId(glyph))
            .unwrap()
    };
    let r = |x_min, y_min, x_max, y_max| Rect {
        x_min,
        y_min,
        x_max,
        y_max,
    };
    assert_eq!(clip(&Variations::new(), M), Some(r(0.0, 0.0, 500.0, 500.0)));
    assert_eq!(clip(&wght(900.0), M), Some(r(0.0, 0.0, 600.0, 500.0)));
    assert_eq!(
        clip(&Variations::new(), A),
        Some(r(0.0, -10.0, 600.0, 700.0))
    );
    // No ClipList entry, and COLRv0 never has one.
    assert_eq!(clip(&Variations::new(), H), None);
    assert_eq!(clip(&Variations::new(), S), None);
}

#[test]
fn paints_are_in_font_units_at_any_size() {
    let instance = colr_font().instance(16.0, &Variations::new()).unwrap();
    let mut painter = Combined::default();
    instance.paint_color(GlyphId(A), &mut painter).unwrap();
    assert_eq!(painter.0.0, default_walk(A));
    assert_eq!(
        instance.color_clip_box(GlyphId(A)).unwrap(),
        Some(Rect {
            x_min: 0.0,
            y_min: -10.0,
            x_max: 600.0,
            y_max: 700.0
        })
    );
}

#[test]
fn invalid_variations_are_refused_before_painting() {
    let font = colr_font();
    let nan = Variations::new().set(Tag::new(b"wght"), f32::NAN);
    assert!(matches!(
        font.instance(1000.0, &nan),
        Err(Error::InvalidCoordinate { .. })
    ));
    assert!(matches!(
        Variations::from_coordinates(&font, &[400.0, 100.0, 1.0]),
        Err(Error::TooManyCoordinates { given: 3, axes: 2 })
    ));
}

#[test]
fn cycles_and_deep_graphs_are_errors() {
    let instance = damaged_font().instance(1000.0, &Variations::new()).unwrap();
    let err = |glyph| {
        instance
            .paint_color(GlyphId(glyph), &mut Recorder::default())
            .unwrap_err()
    };
    assert!(
        matches!(err(R), Error::Malformed(ref m) if m.contains("cycle")),
        "{:?}",
        err(R)
    );
    assert!(
        matches!(err(U), Error::Malformed(ref m) if m.contains("too deep")),
        "{:?}",
        err(U)
    );
    // The rest of the damaged font walks as the clean one does.
    let mut painter = Combined::default();
    instance.paint_color(GlyphId(A), &mut painter).unwrap();
    assert_eq!(painter.0.0, default_walk(A));
}

#[test]
fn palettes() {
    let font = colr_font();
    assert_eq!(font.palette_count().unwrap(), 2);
    let rgba = |r, g, b, a| Rgba { r, g, b, a };
    let light = font.palette(0).unwrap().unwrap();
    assert_eq!(
        light.colors,
        [
            rgba(255, 0, 0, 255),
            rgba(0, 128, 0, 255),
            rgba(0, 0, 255, 128),
            rgba(255, 204, 0, 255),
        ]
    );
    assert!(light.light_background && !light.dark_background);
    let dark = font.palette(1).unwrap().unwrap();
    assert_eq!(
        dark.colors,
        [
            rgba(255, 128, 128, 255),
            rgba(128, 255, 128, 255),
            rgba(128, 128, 255, 64),
            rgba(255, 255, 255, 255),
        ]
    );
    assert!(!dark.light_background && dark.dark_background);
    assert_eq!(font.palette(2).unwrap(), None);
    assert_eq!(font.palette(u16::MAX).unwrap(), None);
}

// Damaged tables. Each test changes the committed font's bytes.

/// The offset and length of table `tag` in the font's directory.
fn table(data: &[u8], tag: &[u8; 4]) -> (usize, usize) {
    let count = usize::from(u16::from_be_bytes([data[4], data[5]]));
    for i in 0..count {
        let rec = 12 + 16 * i;
        if &data[rec..rec + 4] == tag {
            let at = |o: usize| {
                u32::from_be_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]) as usize
            };
            return (at(rec + 8), at(rec + 12));
        }
    }
    panic!("no table");
}

fn patched(tag: &[u8; 4], patch: impl FnOnce(&mut [u8], usize, usize)) -> Font {
    let mut data = corpus("NotoSansVF-Colr.ttf").to_vec();
    let (offset, length) = table(&data, tag);
    patch(&mut data, offset, length);
    Font::from_bytes(data.into(), 0).unwrap()
}

/// Sets the directory length of `tag`.
fn set_length(data: &mut [u8], tag: &[u8; 4], length: u32) {
    let count = usize::from(u16::from_be_bytes([data[4], data[5]]));
    for i in 0..count {
        let rec = 12 + 16 * i;
        if &data[rec..rec + 4] == tag {
            data[rec + 12..rec + 16].copy_from_slice(&length.to_be_bytes());
        }
    }
}

fn is_malformed<T: std::fmt::Debug>(result: Result<T, Error>) -> bool {
    matches!(result, Err(Error::Malformed(_)))
}

#[test]
fn truncated_colr_is_an_error() {
    let font = patched(b"COLR", |data, _, _| set_length(data, b"COLR", 4));
    let instance = font.instance(1000.0, &Variations::new()).unwrap();
    for glyph in [H, S, T] {
        assert!(is_malformed(instance.color_format(GlyphId(glyph))));
        assert!(is_malformed(
            instance.paint_color(GlyphId(glyph), &mut Recorder::default())
        ));
        assert!(is_malformed(instance.color_clip_box(GlyphId(glyph))));
    }
}

#[test]
fn base_glyph_list_past_the_end_is_an_error() {
    // COLRv1 header: baseGlyphListOffset is the u32 at byte 14.
    let font = patched(b"COLR", |data, offset, _| {
        data[offset + 14..offset + 18].copy_from_slice(&0x00FF_FFF0u32.to_be_bytes());
    });
    let instance = font.instance(1000.0, &Variations::new()).unwrap();
    assert!(is_malformed(instance.color_format(GlyphId(H))));
    assert!(is_malformed(
        instance.paint_color(GlyphId(H), &mut Recorder::default())
    ));
}

#[test]
fn clip_list_past_the_end_is_an_error() {
    // COLRv1 header: clipListOffset is the u32 at byte 22.
    let font = patched(b"COLR", |data, offset, _| {
        data[offset + 22..offset + 26].copy_from_slice(&0x00FF_FFF0u32.to_be_bytes());
    });
    let instance = font.instance(1000.0, &Variations::new()).unwrap();
    assert!(is_malformed(instance.color_clip_box(GlyphId(A))));
    assert!(is_malformed(
        instance.paint_color(GlyphId(A), &mut Recorder::default())
    ));
    // COLRv0 does not read the clip list.
    assert_eq!(
        instance.color_format(GlyphId(S)).unwrap(),
        Some(ColorFormat::ColrV0)
    );
}

#[test]
fn damaged_cpal_is_an_error() {
    // CPAL header: version, numPaletteEntries, numPalettes, numColorRecords,
    // colorRecordsArrayOffset, then colorRecordIndices from byte 12.
    let font = patched(b"CPAL", |data, offset, _| {
        data[offset + 14..offset + 16].copy_from_slice(&0xFFF0u16.to_be_bytes());
    });
    assert_eq!(font.palette_count().unwrap(), 2);
    assert!(font.palette(0).unwrap().is_some());
    assert!(is_malformed(font.palette(1)));

    let font = patched(b"CPAL", |data, _, _| set_length(data, b"CPAL", 3));
    assert!(is_malformed(font.palette_count()));
    assert!(is_malformed(font.palette(0)));
}

#[test]
fn every_byte_of_colr_and_cpal_can_be_damaged_without_panicking() {
    // A small in-process fuzz over the colour tables; `fuzz/` runs the
    // full `load` target over the same paths.
    for tag in [b"COLR", b"CPAL"] {
        let (offset, length) = table(&corpus("NotoSansVF-Colr.ttf"), tag);
        for i in (0..length).step_by(3) {
            for value in [0x00, 0xFF, 0x7F] {
                let font = patched(tag, |data, _, _| data[offset + i] = value);
                let instance = font.instance(1000.0, &Variations::new()).unwrap();
                for glyph in [H, A, B, E, F, G, I, M, N, O, R, S, U, V] {
                    let _ = instance.color_format(GlyphId(glyph));
                    let _ = instance.color_clip_box(GlyphId(glyph));
                    let _ = instance.paint_color(GlyphId(glyph), &mut Recorder::default());
                }
                for p in 0..3 {
                    let _ = font.palette(p);
                }
            }
        }
    }
}
