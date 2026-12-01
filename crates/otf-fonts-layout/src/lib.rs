//! Lay out paragraphs: line breaking (UAX #14), wrapping, bidi reordering
//! per line, alignment, justification, line height and ellipsis, on text
//! shaped with font fallback by `otf-fonts-shape`.
//!
//! This is plain styled text, one size and font stack per call, not HTML or
//! CSS: what PDF creation, text boxes and canvas `fillText` with wrapping
//! need.
//!
//! ```no_run
//! use otf_fonts_core::{Font, Variations};
//! use otf_fonts_layout::{Align, LayoutOptions, layout};
//! use otf_fonts_shape::Shaper;
//!
//! let font = Font::from_bytes(std::fs::read("NotoSans-Regular.ttf")?.into(), 0)?;
//! let stack = [Shaper::new(&font, &Variations::new())?];
//!
//! let options = LayoutOptions::new(12.0).width(200.0).align(Align::Justify).max_lines(3, "…");
//! let block = layout(&stack, "A long paragraph to wrap…", &options)?;
//! for line in &block.lines {
//!     for run in &line.runs {
//!         for glyph in &run.glyphs {
//!             // draw glyph.id from stack[run.font] at (glyph.x, glyph.y)
//!         }
//!     }
//! }
//! println!("{} lines, {} high", block.lines.len(), block.height);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod breaks;
mod error;
mod layout;
mod options;

pub use error::Error;
pub use layout::{Layout, Line, PositionedGlyph, PositionedRun, layout};
pub use options::{Align, LayoutOptions, LineHeight};
