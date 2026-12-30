//! Lay out paragraphs: line breaking (UAX #14), wrapping, bidi reordering
//! per line, alignment, justification, line height and ellipsis, on text
//! shaped with font fallback by `otf-fonts-shape`.
//!
//! This is plain styled text, not HTML or CSS: what PDF creation, text
//! boxes and canvas `fillText` with wrapping need. [`layout`] sets a
//! paragraph in one style; [`layout_spans`] in several, with inline objects
//! ([`Atom`]) and nested boxes with margins, borders and padding
//! ([`InlineBox`]), for rich text.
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

mod boxes;
mod breaks;
mod error;
mod held;
mod layout;
mod metrics;
mod options;
mod paragraph;
mod spans;
mod trailing;
mod work;
mod wrapping;

pub use boxes::{BoxProblem, DecorationBreak, InlineBox, InlineEdge};
pub use error::Error;
pub use layout::{
    BoxFragment, EdgeSide, Layout, Line, PositionedAtom, PositionedEdge, PositionedGlyph,
    PositionedRun, layout, layout_spans,
};
pub use metrics::WholePixelMetrics;
pub use options::{Align, LayoutOptions, LineHeight, OverflowWrap, WhiteSpace, WordBreak};
pub use paragraph::{LineLayout, LineOptions, Paragraph};
pub use spans::{Atom, BaselineShift, OBJECT_REPLACEMENT, Span, SpanKind, SpanProblem, Style};
