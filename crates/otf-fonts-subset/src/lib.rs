//! Subset fonts for embedding: keep the glyphs a document uses and get what
//! the document needs to refer to them.
//!
//! [`subset`] takes a [`Font`](otf_fonts_core::Font) and a [`GlyphSet`] and
//! returns a [`Subset`]: the smaller font file, the map from original to new
//! glyph IDs, the text each glyph stands for (a PDF `ToUnicode` map) and the
//! advance widths (a PDF `W` array). TrueType, OpenType/CFF (including CID
//! fonts) and CFF2 are supported, through Fontations' `skera`, a port of
//! HarfBuzz's `hb-subset`.
//!
//! A font whose `OS/2` `fsType` forbids subset embedding is refused with
//! [`Error::NotEmbeddable`]: that is the font's licence speaking.
//!
//! A variable font stays variable unless [`SubsetOptions::instance`] pins it
//! at a position on its axes: the subset is then a static font drawing that
//! instance, with that instance's widths. A CFF2 font pinned this way
//! becomes CID-keyed CFF, which every PDF reader can embed. For a CID-keyed
//! CFF subset, [`Subset::cid`] gives each glyph's CID, the code a PDF uses
//! for it.
//!
//! In a PDF, embed [`Subset::data`] for TrueType outlines (`FontFile2`), and
//! [`Subset::cff`], the bare CFF, for CFF outlines (`FontFile3`, subtype
//! `CIDFontType0C` or `Type1C`). PDF readers disagree on how to find a
//! CID-keyed font's glyphs in the whole OpenType file.
//!
//! ```no_run
//! use otf_fonts_core::Font;
//! use otf_fonts_subset::{GlyphSet, SubsetOptions, subset};
//!
//! let font = Font::from_bytes(std::fs::read("NotoSans-Regular.ttf")?.into(), 0)?;
//! let glyphs = GlyphSet::from_text(&font, "Invoice 1042");
//! let subset = subset(&font, &glyphs, &SubsetOptions::new())?;
//! std::fs::write("subset.ttf", &subset.data)?;
//! for (glyph, text) in subset.to_unicode() {
//!     println!("glyph {} is {text:?}, {} units wide", glyph.0, subset.widths()[glyph.0 as usize]);
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod error;
mod glyphs;
mod instance;
mod subset;

pub use error::Error;
pub use glyphs::GlyphSet;
pub use subset::{Subset, SubsetOptions, subset};

/// Whether `error` is a panic inside the subsetter turned into an error.
/// For tests and fuzzing; it is not part of the public API.
#[doc(hidden)]
pub fn is_internal_panic(error: &Error) -> bool {
    matches!(error, Error::Subset(m) if m == subset::PANIC)
}
