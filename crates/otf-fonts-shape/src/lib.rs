//! Shape text: positioned glyphs from Unicode text, with script
//! itemization, bidirectional text (UAX #9) and font fallback.
//!
//! [`Shaper`] shapes a single run with a single font. [`shape_text`] takes a
//! stack of fonts in order of preference and splits mixed text into runs by
//! direction, script and font before shaping each one, the way a browser
//! does for a `font-family` list.
//!
//! ```no_run
//! use otf_fonts_core::{Font, Variations};
//! use otf_fonts_shape::{ShapeOptions, Shaper, shape_text};
//!
//! let load = |path: &str| -> Result<Shaper, Box<dyn std::error::Error>> {
//!     let font = Font::from_bytes(std::fs::read(path)?.into(), 0)?;
//!     Ok(Shaper::new(&font, &Variations::new())?)
//! };
//! let stack = [load("NotoSans-Regular.ttf")?, load("NotoSansTamil-Regular.ttf")?];
//!
//! let shaped = shape_text(&stack, "Invoice — வணக்கம்", &ShapeOptions::new(12.0))?;
//! for run in shaped.visual_runs() {
//!     println!("font {} {}: {} glyphs", run.font, run.script, run.glyphs.len());
//! }
//! println!("width {}", shaped.width());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod bidi;
mod error;
mod itemize;
mod paragraph;
mod shaper;
mod text;
mod unicode;

pub use bidi::BidiParagraphs;
pub use error::Error;
pub use paragraph::{ShapedParagraph, ShapedPieces};
pub use shaper::{Direction, Feature, Glyph, ShapeOptions, Shaper};
pub use text::{GlyphRun, Segment, ShapedText, shape_line, shape_segments, shape_text};
