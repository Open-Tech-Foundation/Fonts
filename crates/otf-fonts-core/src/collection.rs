//! A set of fonts to choose from, and CSS Fonts 4 font matching over it.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, OnceLock};

use crate::matching::{Chosen, StyleValue, select};
use crate::{Descriptors, Error, Font, FontData, FontInfo, Style, Tag, Variations};

/// Where a face's bytes come from when it is first used. A [`Collection`]
/// can hold faces it has only described, such as the hundreds of fonts on a
/// system, and load each one the first time a match needs it.
/// `otf-fonts-system` implements this for files; this crate never performs
/// I/O itself.
pub trait FontSource: fmt::Debug + Send + Sync {
    /// The whole font file (a single font or a collection). An `Arc<[u8]>` or a
    /// `&'static [u8]` becomes a [`FontData`] with `into()`, without a copy.
    fn load(&self) -> Result<FontData, Error>;
}

/// The index of a face in a [`Collection`], in the order faces were added.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FaceId(pub usize);

/// A CSS generic font family. Which families each one means is set with
/// [`Collection::set_generic`]; `otf-fonts-system` sets each platform's.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Generic {
    /// `serif`
    Serif,
    /// `sans-serif`
    SansSerif,
    /// `monospace`
    Monospace,
    /// `cursive`
    Cursive,
    /// `fantasy`
    Fantasy,
    /// `system-ui`: the platform's interface font.
    SystemUi,
    /// `emoji`
    Emoji,
    /// `math`
    Math,
}

/// One entry of a [`Query`]'s family list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    /// A family name, matched case-insensitively against every family name
    /// a font gives, in any language.
    Named(String),
    /// A generic family.
    Generic(Generic),
}

/// What to look for: a list of families in order of preference, as CSS
/// `font-family`, and the weight, width and style wanted.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Query {
    /// Families in order of preference.
    pub families: Vec<Family>,
    /// Weight on the CSS scale (default 400).
    pub weight: f32,
    /// Width in percent of normal (default 100).
    pub width: f32,
    /// Style (default upright). `Oblique { angle: None }` means 14°.
    pub style: Style,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            families: Vec::new(),
            weight: 400.0,
            width: 100.0,
            style: Style::Normal,
        }
    }
}

impl Query {
    /// A query for one named family, at regular weight, width and style.
    pub fn family(name: &str) -> Self {
        Self::default().or_family(name)
    }

    /// A query for one generic family.
    pub fn generic(generic: Generic) -> Self {
        Self::default().or_generic(generic)
    }

    /// Adds a named family after those already listed.
    #[must_use]
    pub fn or_family(mut self, name: &str) -> Self {
        self.families.push(Family::Named(name.to_owned()));
        self
    }

    /// Adds a generic family after those already listed.
    #[must_use]
    pub fn or_generic(mut self, generic: Generic) -> Self {
        self.families.push(Family::Generic(generic));
        self
    }

    /// Sets the weight (CSS scale: 400 regular, 700 bold).
    #[must_use]
    pub fn weight(mut self, weight: f32) -> Self {
        self.weight = weight;
        self
    }

    /// Sets the width in percent of normal (75 condensed, 125 expanded).
    #[must_use]
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Sets the style.
    #[must_use]
    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }
}

/// A face chosen by matching, ready to use: build a `Shaper` or an
/// [`Instance`](crate::Instance) from `font` and `variations`.
#[derive(Clone, Debug)]
pub struct Match {
    /// Which face of the collection.
    pub face: FaceId,
    /// The font.
    pub font: Font,
    /// The variation settings that give the requested weight, width and
    /// style on a variable font; empty for a static one.
    pub variations: Variations,
}

#[derive(Debug)]
enum Source {
    Loaded(Font),
    Deferred {
        source: Arc<dyn FontSource>,
        index: u32,
        loaded: OnceLock<Option<Font>>,
    },
}

#[derive(Debug)]
struct Face {
    info: FontInfo,
    descriptors: Descriptors,
    /// Code point ranges the font maps, sorted and disjoint.
    coverage: Vec<(u32, u32)>,
    source: Source,
}

impl Face {
    fn font(&self) -> Option<Font> {
        match &self.source {
            Source::Loaded(font) => Some(font.clone()),
            Source::Deferred {
                source,
                index,
                loaded,
            } => loaded
                .get_or_init(|| Font::from_data(source.load().ok()?, *index).ok())
                .clone(),
        }
    }

    fn covers(&self, ch: char) -> bool {
        let cp = u32::from(ch);
        let i = self.coverage.partition_point(|r| r.1 < cp);
        self.coverage.get(i).is_some_and(|r| r.0 <= cp)
    }
}

/// The fonts available to text, and CSS Fonts 4 matching over them.
///
/// Faces are kept in the order they are added; when two faces match equally
/// the earlier one wins, so the same collection always gives the same
/// answer. Cloning is cheap (faces are shared) and a collection can be used
/// from many threads; a deferred face is loaded once, by whichever thread
/// needs it first.
#[derive(Clone, Debug, Default)]
pub struct Collection {
    faces: Vec<Arc<Face>>,
    /// Case-folded family name → faces, in order added.
    families: HashMap<String, Vec<usize>>,
    /// Families in the order their first face was added, for fallback.
    family_order: Vec<String>,
    generics: HashMap<Generic, Vec<String>>,
}

impl Collection {
    /// An empty collection.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a loaded font, described by its own tables.
    pub fn add(&mut self, font: Font) -> FaceId {
        let info = font.info();
        let descriptors = descriptors_of(&info);
        let coverage = coverage_of(&font);
        self.push(info, None, descriptors, coverage, Source::Loaded(font))
    }

    /// Adds every font in a font file (one, or each of a collection).
    pub fn add_data(&mut self, data: Arc<[u8]>) -> Result<Vec<FaceId>, Error> {
        self.add_file(data.into())
    }

    /// [`add_data`](Self::add_data) for a file that is part of the program,
    /// which is not copied. See [`Font::from_static`].
    pub fn add_static(&mut self, data: &'static [u8]) -> Result<Vec<FaceId>, Error> {
        self.add_file(data.into())
    }

    fn add_file(&mut self, data: FontData) -> Result<Vec<FaceId>, Error> {
        let count = Font::count(&data)?;
        if count == 0 {
            return Ok(Vec::new());
        }
        let first = Font::from_data(data, 0)?;
        // Every face shares the file, so its fingerprint is computed once.
        let fonts = (1..count)
            .map(|index| first.sibling(index))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(core::iter::once(first)
            .chain(fonts)
            .map(|font| self.add(font))
            .collect())
    }

    /// Adds a font under a family name and descriptors of the caller's
    /// choosing instead of the font's own, as CSS `@font-face` does: the
    /// face matches only `family`, and only the weights, widths and styles
    /// in `descriptors`.
    pub fn add_as(&mut self, font: Font, family: &str, descriptors: Descriptors) -> FaceId {
        let info = font.info();
        let coverage = coverage_of(&font);
        let names = vec![family.to_owned()];
        self.push(
            info,
            Some(names),
            descriptors,
            coverage,
            Source::Loaded(font),
        )
    }

    /// Adds a face whose bytes are loaded from `source` only when a match
    /// first needs them. `probe` is the same face (font `index` of the
    /// file), loaded from enough of the file to describe it: at least its
    /// `name`, `OS/2`, `head`, `maxp`, `cmap` and, for a variable font,
    /// `fvar`. If `source` later fails to load, matching passes the face
    /// over.
    pub fn add_deferred(
        &mut self,
        probe: &Font,
        source: Arc<dyn FontSource>,
        index: u32,
    ) -> FaceId {
        let info = probe.info();
        let descriptors = descriptors_of(&info);
        let coverage = coverage_of(probe);
        let source = Source::Deferred {
            source,
            index,
            loaded: OnceLock::new(),
        };
        self.push(info, None, descriptors, coverage, source)
    }

    fn push(
        &mut self,
        info: FontInfo,
        names: Option<Vec<String>>,
        descriptors: Descriptors,
        coverage: Vec<(u32, u32)>,
        source: Source,
    ) -> FaceId {
        let id = self.faces.len();
        let names = names.unwrap_or_else(|| info.family_names.clone());
        let mut keys: Vec<String> = names.iter().map(|n| fold(n)).collect();
        keys.dedup();
        for key in keys {
            let faces = self.families.entry(key.clone()).or_default();
            if faces.last() != Some(&id) {
                if faces.is_empty() {
                    self.family_order.push(key);
                }
                faces.push(id);
            }
        }
        self.faces.push(Arc::new(Face {
            info,
            descriptors,
            coverage,
            source,
        }));
        FaceId(id)
    }

    /// Sets the families a generic family stands for, in order of
    /// preference. The first one with a face in the collection is used.
    pub fn set_generic(&mut self, generic: Generic, families: &[&str]) {
        let names = families.iter().map(|s| (*s).to_owned()).collect();
        self.generics.insert(generic, names);
    }

    /// The families a generic family stands for.
    pub fn generic(&self, generic: Generic) -> &[String] {
        self.generics.get(&generic).map_or(&[], Vec::as_slice)
    }

    /// How many faces the collection holds.
    pub fn len(&self) -> usize {
        self.faces.len()
    }

    /// Whether the collection is empty.
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// What a face says about itself (or, for one added with
    /// [`add_as`](Self::add_as), its font's own description).
    pub fn info(&self, face: FaceId) -> Option<&FontInfo> {
        self.faces.get(face.0).map(|f| &f.info)
    }

    /// A face's font, loading it from its source if it was deferred.
    /// `None` for an unknown face or one whose source fails to load.
    pub fn font(&self, face: FaceId) -> Option<Font> {
        self.faces.get(face.0)?.font()
    }

    /// Every face, in the order added.
    pub fn faces(&self) -> impl Iterator<Item = (FaceId, &FontInfo)> + '_ {
        self.faces
            .iter()
            .enumerate()
            .map(|(i, f)| (FaceId(i), &f.info))
    }

    /// Whether the collection has a family by this name (case-insensitive).
    pub fn has_family(&self, name: &str) -> bool {
        self.families.contains_key(&fold(name))
    }

    /// The face that best matches `query`: the first family in its list
    /// with any face, narrowed to one face by width, style and weight (CSS
    /// Fonts 4 §5.2). `None` if no listed family is in the collection.
    pub fn match_font(&self, query: &Query) -> Option<Match> {
        self.named_families(query)
            .find_map(|faces| self.select(&faces, query))
    }

    /// The face to draw `ch` with: the face each listed family matches, in
    /// order, if it has a glyph for `ch`; else the best face of the first
    /// family (in the order families were added) that covers `ch`. `None`
    /// if no face covers it.
    pub fn match_char(&self, query: &Query, ch: char) -> Option<Match> {
        self.named_families(query)
            .filter_map(|faces| self.select(&faces, query))
            .find(|m| self.covers(m.face, ch))
            .or_else(|| self.fallback(query, ch))
    }

    /// A font stack for `text`, best first, for shaping with fallback: the
    /// face each listed family matches, then a face for each character none
    /// of those cover, in the order such characters appear. Each face
    /// appears once. Characters no face covers are left out.
    pub fn stack(&self, query: &Query, text: &str) -> Vec<Match> {
        let mut stack: Vec<Match> = Vec::new();
        for faces in self.named_families(query) {
            if let Some(m) = self.select(&faces, query)
                && !stack.iter().any(|s| s.face == m.face)
            {
                stack.push(m);
            }
        }
        let mut missing: Vec<char> = Vec::new();
        for ch in text.chars() {
            if ch.is_control() || ch.is_whitespace() || missing.contains(&ch) {
                continue;
            }
            if stack.iter().any(|m| self.covers(m.face, ch)) {
                continue;
            }
            match self.fallback(query, ch) {
                Some(m) => stack.push(m),
                None => missing.push(ch),
            }
            if stack.len() >= MAX_STACK {
                break;
            }
        }
        stack
    }

    /// Faces of each family the query names, generics expanded, in order.
    fn named_families<'a>(&'a self, query: &'a Query) -> impl Iterator<Item = Vec<usize>> + 'a {
        query
            .families
            .iter()
            .flat_map(move |family| match family {
                Family::Named(name) => vec![fold(name)],
                Family::Generic(g) => self
                    .generic(*g)
                    .iter()
                    .map(|n| fold(n))
                    .find(|key| self.families.contains_key(key))
                    .into_iter()
                    .collect(),
            })
            .filter_map(move |key| self.families.get(&key).cloned())
    }

    fn fallback(&self, query: &Query, ch: char) -> Option<Match> {
        self.family_order.iter().find_map(|key| {
            let faces: Vec<usize> = self
                .families
                .get(key)?
                .iter()
                .copied()
                .filter(|&i| self.faces.get(i).is_some_and(|f| f.covers(ch)))
                .collect();
            self.select(&faces, query)
        })
    }

    fn covers(&self, face: FaceId, ch: char) -> bool {
        self.faces.get(face.0).is_some_and(|f| f.covers(ch))
    }

    /// Matches among `faces`; a face that fails to load is passed over.
    fn select(&self, faces: &[usize], query: &Query) -> Option<Match> {
        let mut candidates: Vec<usize> = faces.to_vec();
        while !candidates.is_empty() {
            let descriptors: Vec<&Descriptors> = candidates
                .iter()
                .filter_map(|&i| self.faces.get(i).map(|f| &f.descriptors))
                .collect();
            let (pick, chosen) = select(&descriptors, query.weight, query.width, query.style)?;
            let index = *candidates.get(pick)?;
            let face = self.faces.get(index)?;
            if let Some(font) = face.font() {
                return Some(Match {
                    face: FaceId(index),
                    variations: variations_for(&face.info, chosen),
                    font,
                });
            }
            candidates.remove(pick);
        }
        None
    }
}

/// The most faces [`Collection::stack`] returns.
const MAX_STACK: usize = 64;

/// Case folding for family names. CSS asks for Unicode default caseless
/// matching; lowercasing agrees with it except for a few characters whose
/// folding expands (`ß`), which do not occur in practice in family names.
fn fold(name: &str) -> String {
    name.trim().to_lowercase()
}

fn axis(info: &FontInfo, tag: &[u8; 4]) -> Option<(f32, f32)> {
    info.axes
        .iter()
        .find(|a| a.tag == Tag::new(tag))
        .map(|a| (a.min, a.max))
}

/// A font's own descriptors: its weight, width and style, widened to the
/// ranges of its `wght`, `wdth`, `slnt` and `ital` axes.
fn descriptors_of(info: &FontInfo) -> Descriptors {
    let mut d = Descriptors::new(info.weight, info.stretch * 100.0, info.style);
    if let Some((a, b)) = axis(info, b"wght") {
        d = d.weight_range(a, b);
    }
    if let Some((a, b)) = axis(info, b"wdth") {
        d = d.width_range(a, b);
    }
    if let Some((a, b)) = axis(info, b"slnt") {
        // slnt is counter-clockwise; CSS oblique angles are clockwise.
        d = d.oblique_range(Some((-b, -a)));
    }
    if let Some((a, b)) = axis(info, b"ital") {
        // ital 0 is upright; any value above 0 is italic.
        let upright = if a <= 0.0 {
            Some(d.oblique.unwrap_or((0.0, 0.0)))
        } else {
            d.oblique
        };
        let italic = (b > 0.0).then_some((a.max(0.0), b));
        d = d.oblique_range(upright).italic_range(italic);
    }
    d
}

/// Variation settings that give the chosen values on `info`'s axes.
fn variations_for(info: &FontInfo, chosen: Chosen) -> Variations {
    let mut v = Variations::new();
    if axis(info, b"wght").is_some() {
        v = v.set(Tag::new(b"wght"), chosen.weight);
    }
    if axis(info, b"wdth").is_some() {
        v = v.set(Tag::new(b"wdth"), chosen.width);
    }
    match chosen.style {
        StyleValue::Oblique(angle) => {
            if axis(info, b"slnt").is_some() {
                v = v.set(Tag::new(b"slnt"), -angle);
            }
            if axis(info, b"ital").is_some() {
                v = v.set(Tag::new(b"ital"), 0.0);
            }
        }
        StyleValue::Italic(value) => {
            if axis(info, b"ital").is_some() {
                v = v.set(Tag::new(b"ital"), value);
            }
        }
    }
    v
}

/// The code points a font maps, as sorted, disjoint ranges.
fn coverage_of(font: &Font) -> Vec<(u32, u32)> {
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for (ch, _) in font.chars() {
        let cp = u32::from(ch);
        match ranges.last_mut() {
            Some(last) if last.1.checked_add(1) == Some(cp) => last.1 = cp,
            Some(last) if last.1 >= cp => {}
            _ => ranges.push((cp, cp)),
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fonts the collection hands out share their file's fingerprint
    /// with the font it was given, and with each other.
    #[test]
    fn collection_fonts_share_one_fingerprint() {
        let empty: Arc<[u8]> = Arc::from(&[0u8, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][..]);
        let font = Font::from_bytes(empty.clone(), 0).unwrap();
        let mut collection = Collection::new();
        let added = collection.add(font.clone());
        let from_data = collection.add_data(empty).unwrap();
        assert_eq!(from_data.len(), 1);

        let out = collection.font(added).unwrap();
        assert!(out.shares_file(&font));
        assert_eq!(out.fingerprint(), font.fingerprint());
        // add_data loaded its own copy, which collection.font keeps sharing.
        let a = collection.font(from_data[0]).unwrap();
        let b = collection.font(from_data[0]).unwrap();
        assert!(a.shares_file(&b));
        assert!(!a.shares_file(&font));
    }

    #[derive(Debug)]
    struct Bytes(Arc<[u8]>);

    impl FontSource for Bytes {
        fn load(&self) -> Result<FontData, Error> {
            Ok(self.0.clone().into())
        }
    }

    /// The faces of one collection file, and every load of a deferred
    /// face, share one fingerprint.
    #[test]
    fn collection_and_deferred_faces_share_one_fingerprint() {
        // A `ttcf` holding two fonts with no tables, at offsets 20 and 32.
        let mut ttc = b"ttcf\0\x01\0\0\0\0\0\x02\0\0\0\x14\0\0\0\x20".to_vec();
        for _ in 0..2 {
            ttc.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        }
        let ttc: Arc<[u8]> = ttc.into();
        let mut collection = Collection::new();
        let faces = collection.add_data(ttc.clone()).unwrap();
        assert_eq!(faces.len(), 2);
        let first = collection.font(faces[0]).unwrap();
        let second = collection.font(faces[1]).unwrap();
        assert_eq!((first.index(), second.index()), (0, 1));
        assert!(first.shares_file(&second));
        assert_eq!(first.fingerprint(), second.fingerprint());

        let probe = Font::from_bytes(ttc.clone(), 1).unwrap();
        let deferred = collection.add_deferred(&probe, Arc::new(Bytes(ttc)), 1);
        let a = collection.font(deferred).unwrap();
        let b = collection.font(deferred).unwrap();
        assert!(a.shares_file(&b));
        assert_eq!(a.fingerprint(), first.fingerprint());
    }

    /// A file in the program is used where it is by every face of it, loaded at
    /// once or on first use, with one fingerprint for them all.
    #[test]
    fn faces_of_a_static_file_share_it() {
        // As above: two fonts with no tables.
        static TTC: [u8; 44] = *b"ttcf\0\x01\0\0\0\0\0\x02\0\0\0\x14\0\0\0\x20\
            \0\x01\0\0\0\0\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0\0\0";

        #[derive(Debug)]
        struct InProgram;
        impl FontSource for InProgram {
            fn load(&self) -> Result<FontData, Error> {
                Ok(TTC[..].into())
            }
        }

        let mut collection = Collection::new();
        let faces = collection.add_static(&TTC).unwrap();
        assert_eq!(faces.len(), 2);
        let first = collection.font(faces[0]).unwrap();
        let second = collection.font(faces[1]).unwrap();
        assert_eq!((first.index(), second.index()), (0, 1));
        assert!(first.shares_file(&second));

        let probe = Font::from_static(&TTC, 1).unwrap();
        let deferred = collection.add_deferred(&probe, Arc::new(InProgram), 1);
        let a = collection.font(deferred).unwrap();
        assert!(a.shares_file(&collection.font(deferred).unwrap()));
        for font in [&first, &second, &a] {
            assert!(core::ptr::eq(font.data(), &TTC[..]));
        }

        // Equal to the same file from an `Arc`.
        let copy = Font::from_bytes(Arc::from(&TTC[..]), 0).unwrap();
        assert_eq!(a.fingerprint(), copy.fingerprint());
        assert_eq!(
            collection.add_static(b"not a font").unwrap_err(),
            Error::NotAFont
        );
    }

    #[test]
    fn family_names_fold_case() {
        assert_eq!(fold("  Noto Sans "), "noto sans");
        assert_eq!(fold("NOTO SANS"), fold("noto sans"));
    }

    #[test]
    fn query_builders() {
        let q = Query::family("A")
            .or_generic(Generic::Serif)
            .weight(700.0)
            .width(75.0);
        assert_eq!(
            q.families,
            [Family::Named("A".into()), Family::Generic(Generic::Serif)]
        );
        assert_eq!((q.weight, q.width, q.style), (700.0, 75.0, Style::Normal));
    }
}
