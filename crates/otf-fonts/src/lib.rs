//! Fonts for the Open Tech Foundation ecosystem: load, inspect and outline
//! fonts, and shape text with fallback, bidi and HarfBuzz-compatible shaping.
//!
//! This crate re-exports the `otf-fonts-*` crates behind feature flags, so
//! one dependency brings the parts you need. Everything from
//! [`otf-fonts-core`](otf_fonts_core) is at the top level; shaping (feature
//! `shape`, on by default) adds [`Shaper`], [`shape_text`] and their types,
//! with its error as [`ShapeError`].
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

#[cfg(feature = "shape")]
pub use otf_fonts_shape::{
    Direction, Error as ShapeError, Feature, Glyph, GlyphRun, ShapeOptions, ShapedText, Shaper,
    shape_text,
};
