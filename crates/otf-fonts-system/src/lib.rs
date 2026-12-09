//! Find the fonts installed on Linux, macOS and Windows, and add them to a
//! [`Collection`].
//!
//! The standard font directories of the platform are walked (no fontconfig,
//! no platform APIs). Each font file is described from a few of its tables;
//! its bytes are read only when matching first picks one of its faces. The
//! generic families (`sans-serif`, `serif`, `monospace`, …) are set to the
//! platform's usual fonts.
//!
//! With the default `bundled-fallback` feature, Noto Sans and symbol fonts
//! compiled into the binary (`otf-fonts-bundled`) are added after the
//! system's, so text still renders where nothing is installed, such as a
//! server container.
//!
//! ```no_run
//! use otf_fonts_core::{Collection, Generic, Query};
//!
//! let mut fonts = Collection::new();
//! let report = otf_fonts_system::add_system_fonts(&mut fonts);
//! println!("{} faces from {} files", report.faces, report.files);
//! let body = fonts.match_font(&Query::generic(Generic::SansSerif).weight(700.0));
//! ```

mod generic;
mod probe;
mod scan;

use std::path::PathBuf;

use otf_fonts_core::Collection;

pub use generic::set_generic_families;
pub use scan::{FileSource, ScanOptions, font_dirs};

/// Reads the faces of a font file from `reader` (holding `len` bytes) by
/// their descriptive tables only. For fuzzing; not part of the public API.
#[doc(hidden)]
pub use probe::probe_faces;

/// What a scan found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Report {
    /// Faces added to the collection.
    pub faces: usize,
    /// Font files read.
    pub files: usize,
    /// Files that looked like fonts but could not be read, with the reason.
    pub skipped: Vec<(PathBuf, String)>,
    /// The scan stopped at [`ScanOptions::max_files`].
    pub truncated: bool,
    /// Bundled fallback faces added (feature `bundled-fallback`).
    pub bundled: usize,
}

/// Adds the platform's installed fonts to `collection` and sets its generic
/// families, then, with the `bundled-fallback` feature, the bundled fonts.
/// Never fails: an empty or unreadable font directory adds nothing, and
/// each unreadable file is listed in [`Report::skipped`].
pub fn add_system_fonts(collection: &mut Collection) -> Report {
    let mut report = add_fonts_in(collection, &ScanOptions::new());
    set_generic_families(collection);
    report.bundled = add_bundled(collection);
    report
}

/// Adds the fonts found under `options.dirs` to `collection`, in directory
/// order and then file-name order, so the same files always give the same
/// collection.
pub fn add_fonts_in(collection: &mut Collection, options: &ScanOptions) -> Report {
    scan::scan(collection, options)
}

#[cfg(feature = "bundled-fallback")]
fn add_bundled(collection: &mut Collection) -> usize {
    otf_fonts_bundled::add_to(collection).len()
}

#[cfg(not(feature = "bundled-fallback"))]
fn add_bundled(_: &mut Collection) -> usize {
    0
}
