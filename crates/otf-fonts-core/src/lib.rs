//! Load and inspect fonts: TrueType, OpenType/CFF/CFF2, collections and
//! variable fonts.
//!
//! This is the bottom of the `otf-fonts` stack (see the
//! [proposal](https://github.com/Open-Tech-Foundation/Fonts/blob/main/docs/00-proposal.md)).
//! It takes font data as bytes and never performs I/O; a malformed font is an
//! [`Error`], never a panic. Every type in the public API belongs to this
//! crate, so Fontations, which does the parsing underneath, can be upgraded
//! without breaking callers.
//!
//! ```no_run
//! use otf_fonts_core::Font;
//!
//! let bytes = std::fs::read("font.ttc")?;
//! for index in 0..Font::count(&bytes)? {
//!     let font = Font::from_bytes(bytes.clone().into(), index)?;
//!     println!("{index}: {:?}", font.info().full_name);
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod bitmap;
mod collection;
mod color;
mod data;
mod error;
mod font;
mod info;
mod matching;
mod metrics;
mod outline;
mod types;

pub use bitmap::{Bitmap, BitmapData, BitmapFormat};
pub use collection::{Collection, FaceId, Family, FontSource, Generic, Match, Query};
pub use color::{
    Brush, ColorFormat, ColorPainter, ColorStop, CompositeMode, Extend, FOREGROUND_COLOR, Palette,
    Point, Rect, Rgba, Transform,
};
pub use data::FontData;
pub use error::Error;
pub use font::Font;
pub use info::{Axis, Embedding, EmbeddingPermission, FontInfo, OutlineFormat, Style};
pub use matching::Descriptors;
pub use metrics::{Decoration, Metrics};
pub use outline::{Instance, Path, PathCommand, Pen, Variations};
pub use types::{GlyphId, Tag};
