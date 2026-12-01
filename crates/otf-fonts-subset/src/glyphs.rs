//! The glyphs a document uses, with the text each stands for.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use otf_fonts_core::{Font, GlyphId};

/// The glyphs to keep in a subset, each with the text it stands for when
/// known.
///
/// The text becomes the subset's [`to_unicode`](crate::Subset::to_unicode)
/// map, which lets a PDF reader copy and search the text. Shaping decides
/// it: a ligature `ﬃ` stands for `"ffi"`, and when a cluster such as Tamil
/// `கொ` is drawn with several glyphs, one carries the text and the others
/// carry none (`""`), so the text is not repeated.
///
/// A glyph added without text gets the character the font's `cmap` maps to
/// it, if any. A glyph used with different texts keeps the first non-empty
/// one: a PDF `ToUnicode` map has one entry per glyph.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlyphSet {
    glyphs: BTreeMap<GlyphId, Option<String>>,
}

impl GlyphSet {
    /// An empty set. A subset always keeps `.notdef` (glyph 0), with its
    /// outline only if it is in the set.
    pub fn new() -> Self {
        Self::default()
    }

    /// The glyphs `text` maps to through the font's `cmap`, each with its
    /// character, without shaping. Characters the font does not cover are
    /// skipped. Use shaped glyphs instead for scripts that need shaping, or
    /// for ligatures and kerning to survive in the subset.
    pub fn from_text(font: &Font, text: &str) -> Self {
        let mut set = Self::new();
        let mut buf = [0; 4];
        for ch in text.chars() {
            if let Some(glyph) = font.glyph_id(ch) {
                set.insert_text(glyph, ch.encode_utf8(&mut buf));
            }
        }
        set
    }

    /// Adds a glyph whose text is not known: it gets the character the
    /// font maps to it, if any.
    pub fn insert(&mut self, glyph: GlyphId) {
        self.glyphs.entry(glyph).or_insert(None);
    }

    /// Adds a glyph that stands for `text`; `""` when it is one of several
    /// glyphs drawing a cluster and another carries the text. The first
    /// non-empty text for a glyph is kept.
    pub fn insert_text(&mut self, glyph: GlyphId, text: &str) {
        match self.glyphs.entry(glyph) {
            Entry::Vacant(slot) => {
                slot.insert(Some(text.to_owned()));
            }
            Entry::Occupied(mut slot) => {
                let current = slot.get_mut();
                let replace = match current.as_deref() {
                    None => true,
                    Some(old) => old.is_empty() && !text.is_empty(),
                };
                if replace {
                    *current = Some(text.to_owned());
                }
            }
        }
    }

    /// Whether `glyph` is in the set.
    pub fn contains(&self, glyph: GlyphId) -> bool {
        self.glyphs.contains_key(&glyph)
    }

    /// The text recorded for `glyph`: `None` if it is not in the set or was
    /// added without text.
    pub fn text(&self, glyph: GlyphId) -> Option<&str> {
        self.glyphs.get(&glyph)?.as_deref()
    }

    /// How many glyphs the set holds.
    pub fn len(&self) -> usize {
        self.glyphs.len()
    }

    /// Whether the set is empty.
    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    /// The glyphs in ID order, with their text if known.
    pub fn iter(&self) -> impl Iterator<Item = (GlyphId, Option<&str>)> + '_ {
        self.glyphs.iter().map(|(g, t)| (*g, t.as_deref()))
    }
}

impl Extend<GlyphId> for GlyphSet {
    fn extend<I: IntoIterator<Item = GlyphId>>(&mut self, iter: I) {
        for glyph in iter {
            self.insert(glyph);
        }
    }
}

impl FromIterator<GlyphId> for GlyphSet {
    fn from_iter<I: IntoIterator<Item = GlyphId>>(iter: I) -> Self {
        let mut set = Self::new();
        set.extend(iter);
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_non_empty_text_wins() {
        let mut set = GlyphSet::new();
        set.insert(GlyphId(5));
        assert_eq!(set.text(GlyphId(5)), None);
        set.insert_text(GlyphId(5), "");
        assert_eq!(set.text(GlyphId(5)), Some(""));
        set.insert_text(GlyphId(5), "fi");
        assert_eq!(set.text(GlyphId(5)), Some("fi"));
        set.insert_text(GlyphId(5), "f");
        set.insert_text(GlyphId(5), "");
        set.insert(GlyphId(5));
        assert_eq!(set.text(GlyphId(5)), Some("fi"));
        assert_eq!(set.len(), 1);
    }

    #[test]
    fn collects_from_ids() {
        let set: GlyphSet = [GlyphId(3), GlyphId(1), GlyphId(3)].into_iter().collect();
        let ids: Vec<_> = set.iter().map(|(g, _)| g.0).collect();
        assert_eq!(ids, [1, 3]);
        assert!(set.contains(GlyphId(1)) && !set.contains(GlyphId(2)));
        assert!(!set.is_empty() && GlyphSet::new().is_empty());
    }
}
