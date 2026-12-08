//! Descriptive information about a font: names, style, axes and embedding
//! rights.

use read_fonts::TableProvider;
use read_fonts::types::Tag as RawTag;
use skrifa::{FontRef, MetadataProvider, string::StringId};

use crate::Tag;

/// Longest name string kept, in characters. Name records are bounded by the
/// file size, but nothing legitimate is this long, and a cap keeps one hostile
/// record from becoming a large allocation per call.
const MAX_NAME_CHARS: usize = 1024;

/// What a font says about itself.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct FontInfo {
    /// The family name (`Noto Sans`): the typographic family (name ID 16)
    /// when present, else the legacy family (ID 1).
    pub family: Option<String>,
    /// Every family name the font gives, in every language: typographic
    /// (ID 16) and legacy (ID 1), without duplicates. Font matching accepts
    /// any of them, as CSS does.
    pub family_names: Vec<String>,
    /// The style within the family (`Bold Italic`): ID 17, else ID 2.
    pub subfamily: Option<String>,
    /// The full name (`Noto Sans Bold Italic`, ID 4).
    pub full_name: Option<String>,
    /// The PostScript name (`NotoSans-BoldItalic`, ID 6).
    pub postscript_name: Option<String>,
    /// Weight on the CSS scale, 1–1000; 400 is regular, 700 bold.
    pub weight: f32,
    /// Width as a ratio of normal: 1.0 is normal, 0.5 ultra-condensed,
    /// 2.0 ultra-expanded.
    pub stretch: f32,
    /// Upright, italic or oblique.
    pub style: Style,
    /// What the font's licence lets a document do with it, from `OS/2`
    /// `fsType`. `None` when the font has no `OS/2` table.
    pub embedding: Option<Embedding>,
    /// Design units per em.
    pub units_per_em: u16,
    /// Number of glyphs, including `.notdef`.
    pub glyph_count: u32,
    /// How glyph outlines are stored.
    pub outline_format: OutlineFormat,
    /// Every glyph has the same advance width.
    pub is_monospace: bool,
    /// Variation axes; empty for a static font.
    pub axes: Vec<Axis>,
    /// The bounding box of every glyph, `[x_min, y_min, x_max, y_max]` in
    /// design units, as the `head` table records it (a PDF `FontBBox`).
    /// For a variable font it is the default instance's. `None` when the
    /// font has no `head` table.
    pub bounds: Option<[i16; 4]>,
}

impl FontInfo {
    /// Information for a font with no readable tables.
    pub(crate) fn empty() -> Self {
        Self {
            family: None,
            family_names: Vec::new(),
            subfamily: None,
            full_name: None,
            postscript_name: None,
            weight: 400.0,
            stretch: 1.0,
            style: Style::Normal,
            embedding: None,
            units_per_em: 0,
            glyph_count: 0,
            outline_format: OutlineFormat::None,
            is_monospace: false,
            axes: Vec::new(),
            bounds: None,
        }
    }

    pub(crate) fn read(font: &FontRef<'_>) -> Self {
        let attributes = font.attributes();
        let metrics = font.metrics(
            skrifa::instance::Size::unscaled(),
            skrifa::instance::LocationRef::default(),
        );
        Self {
            family: name(
                font,
                &[StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME],
            ),
            family_names: all_names(
                font,
                &[StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME],
            ),
            subfamily: name(
                font,
                &[
                    StringId::TYPOGRAPHIC_SUBFAMILY_NAME,
                    StringId::SUBFAMILY_NAME,
                ],
            ),
            full_name: name(font, &[StringId::FULL_NAME]),
            postscript_name: name(font, &[StringId::POSTSCRIPT_NAME]),
            weight: attributes.weight.value(),
            stretch: attributes.stretch.ratio(),
            style: match attributes.style {
                skrifa::attribute::Style::Normal => Style::Normal,
                skrifa::attribute::Style::Italic => Style::Italic,
                skrifa::attribute::Style::Oblique(angle) => Style::Oblique { angle },
            },
            embedding: font
                .os2()
                .ok()
                .map(|os2| Embedding::from_fs_type(os2.fs_type())),
            units_per_em: metrics.units_per_em,
            glyph_count: metrics.glyph_count,
            outline_format: OutlineFormat::of(font),
            is_monospace: metrics.is_monospace,
            axes: font
                .axes()
                .iter()
                .map(|axis| Axis {
                    tag: Tag::from_raw(axis.tag()),
                    min: axis.min_value(),
                    default: axis.default_value(),
                    max: axis.max_value(),
                    hidden: axis.is_hidden(),
                })
                .collect(),
            bounds: font
                .head()
                .ok()
                .map(|head| [head.x_min(), head.y_min(), head.x_max(), head.y_max()]),
        }
    }
}

/// The first of `ids` that has a non-empty English (or, failing that, any)
/// string.
fn name(font: &FontRef<'_>, ids: &[StringId]) -> Option<String> {
    ids.iter().find_map(|&id| {
        let string = font.localized_strings(id).english_or_first()?;
        let text: String = string.chars().take(MAX_NAME_CHARS).collect();
        (!text.trim().is_empty()).then_some(text)
    })
}

/// Every distinct non-empty string for `ids`, in any language, up to
/// [`MAX_FAMILY_NAMES`].
fn all_names(font: &FontRef<'_>, ids: &[StringId]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for &id in ids {
        for string in font.localized_strings(id) {
            let text: String = string.chars().take(MAX_NAME_CHARS).collect();
            if !text.trim().is_empty() && !names.contains(&text) {
                names.push(text);
                if names.len() == MAX_FAMILY_NAMES {
                    return names;
                }
            }
        }
    }
    names
}

/// The most family names kept per font: a font has a handful; a damaged
/// `name` table can claim thousands.
const MAX_FAMILY_NAMES: usize = 64;

/// Upright, italic or oblique.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum Style {
    /// Upright.
    #[default]
    Normal,
    /// A true italic, usually with its own letterforms.
    Italic,
    /// A slanted upright, at `angle` degrees counter-clockwise from vertical
    /// when the font says.
    Oblique {
        /// The slant, if known.
        angle: Option<f32>,
    },
}

/// How a font stores its glyph outlines.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutlineFormat {
    /// Quadratic outlines in `glyf`.
    TrueType,
    /// Cubic outlines in `CFF ` (OpenType/CFF).
    Cff,
    /// Cubic outlines in `CFF2`, usually a variable font.
    Cff2,
    /// No outline table: a bitmap-only or empty font.
    None,
}

impl OutlineFormat {
    fn of(font: &FontRef<'_>) -> Self {
        let has = |tag: &[u8; 4]| font.table_data(RawTag::new(tag)).is_some();
        if has(b"glyf") {
            Self::TrueType
        } else if has(b"CFF2") {
            Self::Cff2
        } else if has(b"CFF ") {
            Self::Cff
        } else {
            Self::None
        }
    }
}

/// One variation axis of a variable font, in user units (the `wght` axis runs
/// on the CSS weight scale, for example).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Axis {
    /// The axis tag: `wght`, `wdth`, `slnt`, `ital`, `opsz` or a custom one.
    pub tag: Tag,
    /// Lowest value.
    pub min: f32,
    /// Value of the default instance.
    pub default: f32,
    /// Highest value.
    pub max: f32,
    /// The font asks for the axis not to be offered in a user interface.
    pub hidden: bool,
}

/// Embedding rights from the `OS/2` table's `fsType` field.
///
/// These record what the font's licence allows when a document carries the
/// font, as a PDF does. Honour them by default (proposal R4).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Embedding {
    /// How the font may be used once embedded.
    pub permission: EmbeddingPermission,
    /// The font must be embedded whole, never subset (bit 8).
    pub no_subsetting: bool,
    /// Only bitmaps may be embedded, never outlines (bit 9).
    pub bitmap_only: bool,
    /// The raw `fsType` value.
    pub fs_type: u16,
}

impl Embedding {
    /// Reads `fsType`. A conforming font sets at most one of bits 1–3; when
    /// several are set the least restrictive wins, as the OpenType
    /// specification directs.
    pub fn from_fs_type(fs_type: u16) -> Self {
        let permission = if fs_type & 0x0008 != 0 {
            EmbeddingPermission::Editable
        } else if fs_type & 0x0004 != 0 {
            EmbeddingPermission::PreviewAndPrint
        } else if fs_type & 0x0002 != 0 {
            EmbeddingPermission::Restricted
        } else {
            EmbeddingPermission::Installable
        };
        Self {
            permission,
            no_subsetting: fs_type & 0x0100 != 0,
            bitmap_only: fs_type & 0x0200 != 0,
            fs_type,
        }
    }

    /// The outlines may be embedded in a document at all.
    pub fn allows_embedding(&self) -> bool {
        self.permission != EmbeddingPermission::Restricted && !self.bitmap_only
    }

    /// The outlines may be embedded as a subset, as PDF creation does.
    pub fn allows_subset_embedding(&self) -> bool {
        self.allows_embedding() && !self.no_subsetting
    }
}

/// The usage permission in `fsType` bits 0–3.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EmbeddingPermission {
    /// No restriction (value 0).
    Installable,
    /// Must not be embedded or exchanged without the owner's permission
    /// (bit 1).
    Restricted,
    /// May be embedded to view and print, read-only (bit 2).
    PreviewAndPrint,
    /// May be embedded to view, print and edit (bit 3).
    Editable,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fs_type_permissions() {
        let p = |v| Embedding::from_fs_type(v).permission;
        assert_eq!(p(0x0000), EmbeddingPermission::Installable);
        assert_eq!(p(0x0002), EmbeddingPermission::Restricted);
        assert_eq!(p(0x0004), EmbeddingPermission::PreviewAndPrint);
        assert_eq!(p(0x0008), EmbeddingPermission::Editable);
        // Reserved bit 0 alone grants nothing extra.
        assert_eq!(p(0x0001), EmbeddingPermission::Installable);
    }

    #[test]
    fn fs_type_least_restrictive_bit_wins() {
        let p = |v| Embedding::from_fs_type(v).permission;
        assert_eq!(p(0x0002 | 0x0004), EmbeddingPermission::PreviewAndPrint);
        assert_eq!(p(0x0002 | 0x0008), EmbeddingPermission::Editable);
        assert_eq!(p(0x000E), EmbeddingPermission::Editable);
    }

    #[test]
    fn fs_type_flags_gate_embedding() {
        let installable = Embedding::from_fs_type(0);
        assert!(installable.allows_embedding());
        assert!(installable.allows_subset_embedding());

        let restricted = Embedding::from_fs_type(0x0002);
        assert!(!restricted.allows_embedding());
        assert!(!restricted.allows_subset_embedding());

        let whole_only = Embedding::from_fs_type(0x0004 | 0x0100);
        assert!(whole_only.no_subsetting);
        assert!(whole_only.allows_embedding());
        assert!(!whole_only.allows_subset_embedding());

        let bitmaps = Embedding::from_fs_type(0x0200);
        assert!(bitmaps.bitmap_only);
        assert!(!bitmaps.allows_embedding());
        assert_eq!(bitmaps.fs_type, 0x0200);
    }
}
