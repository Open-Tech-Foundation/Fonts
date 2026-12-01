//! Fonts for the Open Tech Foundation ecosystem: load, inspect and outline
//! fonts, shape and lay out text with fallback, bidi and HarfBuzz-compatible
//! shaping, and subset fonts for embedding.
//!
//! This crate re-exports the `otf-fonts-*` crates behind feature flags, so
//! one dependency brings the parts you need. Everything from
//! [`otf-fonts-core`](otf_fonts_core) is at the top level. Shaping (feature
//! `shape`) adds [`Shaper`], [`shape_text`] and their types, with its error
//! as [`ShapeError`]; paragraph layout (feature `layout`) adds [`layout()`],
//! [`LayoutOptions`] and their types, with its error as [`LayoutError`];
//! subsetting for embedding (feature `subset`) adds [`subset()`],
//! [`GlyphSet`], [`SubsetOptions`] and [`Subset`], with its error as
//! [`SubsetError`]. All are on by default, with `complex-scripts`
//! (dictionary line breaking for Thai, Lao, Khmer and Myanmar).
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

#[cfg(feature = "layout")]
pub use otf_fonts_layout::{
    Align, Error as LayoutError, Layout, LayoutOptions, Line, LineHeight, PositionedGlyph,
    PositionedRun, layout,
};
#[cfg(feature = "shape")]
pub use otf_fonts_shape::{
    BidiParagraphs, Direction, Error as ShapeError, Feature, Glyph, GlyphRun, ShapeOptions,
    ShapedText, Shaper, shape_line, shape_text,
};
#[cfg(feature = "subset")]
pub use otf_fonts_subset::{Error as SubsetError, GlyphSet, Subset, SubsetOptions, subset};
