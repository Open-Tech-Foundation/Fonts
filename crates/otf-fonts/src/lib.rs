//! Fonts for the Open Tech Foundation ecosystem: load, inspect and outline
//! fonts, shape and lay out text with fallback, bidi and HarfBuzz-compatible
//! shaping, subset fonts for embedding, and decode WOFF and WOFF2.
//!
//! This crate re-exports the `otf-fonts-*` crates behind feature flags, so
//! one dependency brings the parts you need. Everything from
//! [`otf-fonts-core`](otf_fonts_core) is at the top level. Shaping (feature
//! `shape`) adds [`Shaper`], [`shape_text`] and their types, with its error
//! as [`ShapeError`]; paragraph layout (feature `layout`) adds [`layout()`],
//! [`layout_spans`] for mixed styles, inline objects and nested boxes, [`Paragraph`] for
//! one line at a time, each in its own width, [`LayoutOptions`]
//! and their types (its `Style` as [`SpanStyle`], since core has a font
//! `Style`), with its error as [`LayoutError`];
//! subsetting for embedding (feature `subset`) adds [`subset()`],
//! [`GlyphSet`], [`SubsetOptions`] and [`Subset`], with its error as
//! [`SubsetError`]; web fonts (feature `woff`) add [`decode_woff`], which
//! turns WOFF and WOFF2 into OpenType for [`Font::from_bytes`], with
//! [`WoffOptions`], [`web_font_format`] and [`WoffError`]. All are on by
//! default, with `complex-scripts` (dictionary line breaking for Thai, Lao,
//! Khmer and Myanmar).
//!
//! Font matching ([`Collection`], [`Query`]) is always there. Two features
//! are off by default: `system` adds `add_system_fonts`, which finds the
//! fonts installed on the machine, and `bundled-fallback` compiles in Noto
//! Sans and symbol fonts (`add_bundled_fonts`) for machines with none.
//!
//! ```no_run
//! use otf_fonts::{Font, ShapeOptions, Shaper, Variations, shape_text};
//!
//! let font = Font::from_bytes(std::fs::read("NotoSans-Regular.ttf")?.into(), 0)?;
//! let shaper = Shaper::new(&font, &Variations::new())?;
//! let shaped = shape_text(&[shaper], "Hello, world", &ShapeOptions::new(16.0))?;
//! println!("{} wide", shaped.width());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub use otf_fonts_core::*;

#[cfg(feature = "bundled-fallback")]
pub use otf_fonts_bundled::add_to as add_bundled_fonts;
#[cfg(feature = "layout")]
pub use otf_fonts_layout::{
    Align, Atom, BaselineShift, BoxFragment, BoxProblem, DecorationBreak, EdgeSide,
    Error as LayoutError, InlineBox, InlineEdge, Layout, LayoutOptions, Line, LineHeight,
    LineLayout, LineOptions, OBJECT_REPLACEMENT, OverflowWrap, Paragraph, PositionedAtom,
    PositionedEdge, PositionedGlyph, PositionedRun, Span, SpanKind, SpanProblem,
    Style as SpanStyle, WhiteSpace, WholePixelMetrics, WordBreak, layout, layout_spans,
};
#[cfg(feature = "shape")]
pub use otf_fonts_shape::{
    BidiParagraphs, Direction, Error as ShapeError, Feature, Glyph, GlyphRun, Segment,
    ShapeOptions, ShapedParagraph, ShapedPieces, ShapedText, Shaper, shape_line, shape_segments,
    shape_text,
};
#[cfg(feature = "subset")]
pub use otf_fonts_subset::{Error as SubsetError, GlyphSet, Subset, SubsetOptions, subset};
#[cfg(feature = "system")]
pub use otf_fonts_system::{
    FileSource, Report as ScanReport, ScanOptions, add_fonts_in, add_system_fonts, font_dirs,
    set_generic_families,
};
#[cfg(feature = "woff")]
pub use otf_fonts_woff::{
    Error as WoffError, Format as WebFontFormat, Options as WoffOptions, decode as decode_woff,
    decode_with as decode_woff_with, format as web_font_format,
};
