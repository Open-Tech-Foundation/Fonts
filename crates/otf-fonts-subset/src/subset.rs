//! Subsetting through `skera`.

use std::collections::{BTreeMap, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};

use otf_fonts_core::{Font, GlyphId, OutlineFormat, Tag, Variations};
use read_fonts::collections::IntSet;
use read_fonts::ps::cff::CffFontRef;
use read_fonts::types::{GlyphId as RawGlyphId, NameId, Tag as RawTag};
use read_fonts::{FontRef, ReadError, TableProvider};
use skera::{DEFAULT_DROP_TABLES, DEFAULT_LAYOUT_FEATURES, Plan, SubsetFlags, subset_font};

use crate::{Error, GlyphSet};

/// What to keep in a subset. The defaults suit embedding in a document,
/// where text is already shaped and laid out.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SubsetOptions {
    /// Keep TrueType hinting instructions and CFF hints (default `true`).
    /// Some PDF viewers use them at small sizes; without them a subset is
    /// smaller.
    pub hinting: bool,
    /// Keep the OpenType layout tables (`GSUB`, `GPOS`, `GDEF`, `BASE`,
    /// `MATH`) and every glyph they can reach from the set, so the subset
    /// can still shape text, as a web font must (default `false`: a
    /// document has already shaped its text).
    pub layout: bool,
    /// Keep every glyph at its original ID; dropped glyphs become empty
    /// (default `false`). A PDF content stream can then be written before
    /// the subset, with an identity `CIDToGIDMap`.
    pub retain_gids: bool,
    /// Inline CFF subroutines into each glyph (default `false`). Larger, but
    /// the plainest CFF for consumers that cannot follow subroutines.
    pub desubroutinize: bool,
    /// Subset even when the font's `fsType` forbids it (default `false`).
    /// Only for callers that hold the embedding rights some other way: the
    /// font's licence is what `fsType` records (proposal R4).
    pub ignore_embedding_permissions: bool,
    /// Pin a variable font's axes at this position and write a static font
    /// (default `None`: a variable font stays variable). Axes left out stay
    /// at their default; values are clamped to each axis's range. Outlines,
    /// [`widths`](Subset::widths) and font metrics are those of the
    /// position, as fontTools' instancer computes them; CFF2 outlines come
    /// out as a CID-keyed CFF font. An axis the font does not have is
    /// [`Error::UnknownAxis`]; variation data the instancer cannot pin is
    /// [`Error::Instance`].
    pub instance: Option<Variations>,
}

impl Default for SubsetOptions {
    fn default() -> Self {
        Self {
            hinting: true,
            layout: false,
            retain_gids: false,
            desubroutinize: false,
            ignore_embedding_permissions: false,
            instance: None,
        }
    }
}

impl SubsetOptions {
    /// The defaults, for embedding in a document.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`hinting`](Self::hinting).
    pub fn hinting(mut self, keep: bool) -> Self {
        self.hinting = keep;
        self
    }

    /// Sets [`layout`](Self::layout).
    pub fn layout(mut self, keep: bool) -> Self {
        self.layout = keep;
        self
    }

    /// Sets [`retain_gids`](Self::retain_gids).
    pub fn retain_gids(mut self, retain: bool) -> Self {
        self.retain_gids = retain;
        self
    }

    /// Sets [`desubroutinize`](Self::desubroutinize).
    pub fn desubroutinize(mut self, inline: bool) -> Self {
        self.desubroutinize = inline;
        self
    }

    /// Sets [`instance`](Self::instance): pin the axes at `location`.
    pub fn instance(mut self, location: &Variations) -> Self {
        self.instance = Some(location.clone());
        self
    }
}

/// A subset font and what a document needs to use it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Subset {
    /// The subset font file (TrueType or OpenType/CFF). In a PDF, embed
    /// TrueType outlines as this file, `FontFile2`. For CFF outlines embed
    /// the bare CFF instead ([`cff`](Self::cff)): readers disagree on how
    /// to find a CID-keyed font's glyphs in the whole OpenType file
    /// (`FontFile3` with subtype `OpenType`). poppler looks codes up as
    /// glyph IDs, Ghostscript as CIDs, so whenever a CID differs from its
    /// glyph ID one of them draws nothing (DECISIONS.md D30).
    pub data: Vec<u8>,
    /// How the subset stores its outlines: as the original font does,
    /// except that an instanced CFF2 font is CFF.
    pub outline_format: OutlineFormat,
    /// Design units per em; [`widths`](Self::widths) are in these units.
    pub units_per_em: u16,
    glyph_map: Vec<(GlyphId, GlyphId)>,
    to_unicode: BTreeMap<GlyphId, String>,
    widths: Vec<f32>,
    cids: Option<Vec<u32>>,
    bounds: Option<[i16; 4]>,
}

impl Subset {
    /// The new ID of an original glyph, or `None` if it was not kept.
    pub fn new_glyph(&self, old: GlyphId) -> Option<GlyphId> {
        let i = self.glyph_map.binary_search_by_key(&old, |m| m.0).ok()?;
        self.glyph_map.get(i).map(|m| m.1)
    }

    /// Every kept glyph as (original ID, new ID), in original ID order.
    /// Besides the requested glyphs this holds `.notdef` and any glyph they
    /// need: the components of a composite glyph, or a `seac` accent.
    pub fn glyph_map(&self) -> &[(GlyphId, GlyphId)] {
        &self.glyph_map
    }

    /// How many glyphs the subset has, including `.notdef`. With
    /// [`retain_gids`](SubsetOptions::retain_gids) this is one more than the
    /// highest kept original ID.
    pub fn glyph_count(&self) -> u32 {
        u32::try_from(self.widths.len()).unwrap_or(u32::MAX)
    }

    /// The text each new glyph stands for, in new ID order: the text given
    /// in the [`GlyphSet`], else the character the font maps to the glyph.
    /// Glyphs with no text (`.notdef`, components, the extra glyphs of a
    /// cluster) are absent. This is a PDF `ToUnicode` map.
    pub fn to_unicode(&self) -> impl Iterator<Item = (GlyphId, &str)> + '_ {
        self.to_unicode.iter().map(|(g, t)| (*g, t.as_str()))
    }

    /// Advance widths in design units, indexed by new glyph ID; `0` for an
    /// empty slot left by `retain_gids`. Scale by `1000 / units_per_em` for a
    /// PDF `W` array. A variable font's widths are at its default location,
    /// or, with [`SubsetOptions::instance`], the instance's (whole units, as
    /// its `hmtx` has them).
    pub fn widths(&self) -> &[f32] {
        &self.widths
    }

    /// The subset's bare CFF font program: its `CFF ` table, a slice of
    /// [`data`](Self::data). `None` for TrueType outlines, and for CFF2
    /// outlines left variable, which PDF cannot embed: pin them with
    /// [`SubsetOptions::instance`] to get CFF.
    ///
    /// This is what a PDF embeds for CFF outlines: `FontFile3` with subtype
    /// `CIDFontType0C` under a `CIDFontType0` font, or `Type1C` under a
    /// `Type1` font. Every reader finds a CID-keyed font's glyphs in it
    /// through its `charset`, so content streams write [`cid`](Self::cid)
    /// codes. A name-keyed CFF font is addressed by glyph ID. An instanced
    /// CFF2 font is CID-keyed with CID = glyph ID, so either works.
    pub fn cff(&self) -> Option<&[u8]> {
        let font = FontRef::new(&self.data).ok()?;
        font.table_data(RawTag::new(b"CFF "))
            .map(|data| data.as_bytes())
    }

    /// Whether the subset is a CID-keyed CFF font, whose glyphs a PDF
    /// content stream must address by CID ([`cid`](Self::cid)) rather than
    /// by glyph ID. Most CJK OpenType/CFF fonts are CID-keyed.
    pub fn is_cid_keyed(&self) -> bool {
        self.cids.is_some()
    }

    /// The CID of a new glyph: what its `charset` gives it in a CID-keyed
    /// CFF subset, the code a PDF `CIDFontType0` font uses for the glyph.
    /// `None` for a TrueType, name-keyed CFF or CFF2 subset, which is
    /// addressed by glyph ID, and for a glyph beyond the subset.
    pub fn cid(&self, new: GlyphId) -> Option<u32> {
        let i = usize::try_from(new.0).ok()?;
        self.cids.as_ref()?.get(i).copied()
    }

    /// The subset's bounding box, `[x_min, y_min, x_max, y_max]` in design
    /// units, from its `head` table: the PDF `FontBBox`. It may be the
    /// original font's box, which encloses the subset's glyphs. `None` when
    /// the font has no `head` table.
    pub fn bounds(&self) -> Option<[i16; 4]> {
        self.bounds
    }
}

/// Subsets `font` to `glyphs`, for embedding.
///
/// Refuses a font whose `OS/2` `fsType` forbids subset embedding (unless
/// [`SubsetOptions::ignore_embedding_permissions`]), a glyph ID beyond the
/// font, and a font with no outlines. A variable font stays variable, its
/// widths at the default location, unless [`SubsetOptions::instance`] pins
/// it. A font from a collection comes out as a single font.
pub fn subset(font: &Font, glyphs: &GlyphSet, options: &SubsetOptions) -> Result<Subset, Error> {
    let info = font.info();
    if !options.ignore_embedding_permissions
        && let Some(embedding) = info.embedding
        && !embedding.allows_subset_embedding()
    {
        return Err(Error::NotEmbeddable(embedding));
    }
    if info.outline_format == OutlineFormat::None {
        return Err(Error::NoOutlines);
    }
    if let Some((glyph, _)) = glyphs.iter().find(|(g, _)| g.0 >= info.glyph_count) {
        return Err(Error::InvalidGlyph {
            glyph,
            count: info.glyph_count,
        });
    }
    let font_ref = FontRef::from_index(font.data(), font.index())
        .map_err(|e| Error::Font(otf_fonts_core::Error::Malformed(e.to_string())))?;
    // The subsetter needs `maxp` and panics without it (skera 0.10).
    if let Err(e) = font_ref.maxp() {
        return Err(Error::Font(match e {
            ReadError::TableIsMissing(_) => otf_fonts_core::Error::MissingTable(Tag(*b"maxp")),
            e => otf_fonts_core::Error::Malformed(format!("maxp: {e}")),
        }));
    }

    // Keep the cmap entries of the requested glyphs, and remember the first
    // character of each for glyphs added without text.
    let mut unicodes = IntSet::<u32>::empty();
    let mut cmap_text: HashMap<GlyphId, char> = HashMap::new();
    for (ch, glyph) in font.chars() {
        if glyphs.contains(glyph) {
            unicodes.insert(u32::from(ch));
            cmap_text.entry(glyph).or_insert(ch);
        }
    }
    let mut gids = IntSet::<RawGlyphId>::empty();
    for (glyph, _) in glyphs.iter() {
        gids.insert(RawGlyphId::new(glyph.0));
    }

    let (data, mut glyph_map) = guarded(|| {
        let plan = build_plan(&font_ref, &gids, &unicodes, glyphs, options);
        let map: Vec<(GlyphId, GlyphId)> = plan
            .old_to_new_glyph_mapping()
            .map(|(old, new)| (GlyphId(old.to_u32()), GlyphId(new.to_u32())))
            .collect();
        subset_font(&font_ref, &plan).map(|data| (data, map))
    })?
    .map_err(|e| Error::Subset(e.to_string()))?;
    glyph_map.sort_unstable();
    let instanced = options.instance.is_some();
    let data = match &options.instance {
        Some(location) => crate::instance::instantiate(&data, location)?,
        None => data,
    };

    let mut to_unicode = BTreeMap::new();
    for &(old, new) in &glyph_map {
        if !glyphs.contains(old) {
            continue;
        }
        let text = match glyphs.text(old) {
            Some(text) => text.to_owned(),
            None => cmap_text.get(&old).map(char::to_string).unwrap_or_default(),
        };
        if !text.is_empty() {
            to_unicode.insert(new, text);
        }
    }

    // The result must load as a font with the glyphs the map promises.
    let check = Font::from_bytes(data.clone().into(), 0)
        .map_err(|e| Error::Subset(format!("the subset does not load: {e}")))?;

    // Widths from the original at the default location, through the same
    // code that measures text for layout; an instance's from its own hmtx.
    let units_per_em = info.units_per_em;
    let (source, by_new) = if instanced {
        (&check, true)
    } else {
        (font, false)
    };
    let scaler = source.instance(f32::from(units_per_em), &Variations::new())?;
    let count = glyph_map.iter().map(|m| m.1.0 + 1).max().unwrap_or(1);
    let mut widths = vec![0.0; usize::try_from(count).unwrap_or(0)];
    for &(old, new) in &glyph_map {
        if let Some(w) = usize::try_from(new.0).ok().and_then(|i| widths.get_mut(i)) {
            *w = scaler
                .advance(if by_new { new } else { old })
                .unwrap_or(0.0);
        }
    }
    let check_count = check.info().glyph_count;
    if check_count < count {
        return Err(Error::Subset(format!(
            "the subset has {check_count} glyphs, the map needs {count}"
        )));
    }
    widths.resize(usize::try_from(check_count).unwrap_or(0), 0.0);
    let cids = cids(&data, check_count)?;
    let bounds = check.info().bounds;

    Ok(Subset {
        outline_format: check.info().outline_format,
        data,
        units_per_em,
        glyph_map,
        to_unicode,
        widths,
        cids,
        bounds,
    })
}

/// Each glyph's CID, by glyph ID, when `data` is a CID-keyed CFF font.
fn cids(data: &[u8], glyph_count: u32) -> Result<Option<Vec<u32>>, Error> {
    let bad = |what: &str| Error::Subset(format!("the subset's CFF {what} does not read"));
    let font = FontRef::new(data).map_err(|_| bad("font"))?;
    let Some(cff) = font.table_data(RawTag::new(b"CFF ")) else {
        return Ok(None);
    };
    let cff = CffFontRef::new_cff(cff.as_bytes(), 0, None).map_err(|_| bad("table"))?;
    if !cff.is_cid() {
        return Ok(None);
    }
    let charset = cff.charset().ok_or_else(|| bad("charset"))?;
    (0..glyph_count)
        .map(|g| {
            charset
                .string_id(RawGlyphId::new(g))
                .map(|sid| u32::from(sid.to_u16()))
                .ok_or_else(|| bad("charset"))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn build_plan(
    font: &FontRef<'_>,
    gids: &IntSet<RawGlyphId>,
    unicodes: &IntSet<u32>,
    glyphs: &GlyphSet,
    options: &SubsetOptions,
) -> Plan {
    let mut flags = SubsetFlags::default();
    if !options.hinting {
        flags |= SubsetFlags::SUBSET_FLAGS_NO_HINTING;
    }
    if options.retain_gids {
        flags |= SubsetFlags::SUBSET_FLAGS_RETAIN_GIDS;
    }
    if options.desubroutinize {
        flags |= SubsetFlags::SUBSET_FLAGS_DESUBROUTINIZE;
    }
    if glyphs.contains(GlyphId(0)) {
        // Text the fonts did not cover is drawn with .notdef: keep its box.
        flags |= SubsetFlags::SUBSET_FLAGS_NOTDEF_OUTLINE;
    }
    let mut drop_tables: IntSet<RawTag> = DEFAULT_DROP_TABLES.iter().copied().collect();
    if !options.layout {
        // Exactly the glyphs asked for: no glyphs reachable only through
        // substitutions, and no mirrored brackets.
        flags |= SubsetFlags::SUBSET_FLAGS_NO_LAYOUT_CLOSURE;
        flags |= SubsetFlags::SUBSET_FLAGS_NO_BIDI_CLOSURE;
        for tag in [b"GSUB", b"GPOS", b"GDEF", b"BASE", b"MATH", b"JSTF"] {
            drop_tables.insert(RawTag::new(tag));
        }
    }
    let mut layout_scripts = IntSet::<RawTag>::empty();
    layout_scripts.invert();
    let layout_features: IntSet<RawTag> = DEFAULT_LAYOUT_FEATURES.iter().copied().collect();
    // hb-subset's defaults: names 0–6 (copyright to PostScript name), in
    // English (Windows language 0x0409).
    let mut name_ids = IntSet::<NameId>::empty();
    name_ids.insert_range(NameId::from(0)..=NameId::from(6));
    let mut name_languages = IntSet::<u16>::empty();
    name_languages.insert(0x0409);
    Plan::new(
        gids,
        unicodes,
        font,
        flags,
        &drop_tables,
        &layout_scripts,
        &layout_features,
        &name_ids,
        &name_languages,
    )
}

/// Runs the subsetter, turning a panic inside it into an error: it is a
/// large port of C++ code and fonts are hostile input (proposal P2), and
/// fuzzing finds panics in it (D20). This needs `panic = "unwind"`, Rust's
/// default; with `panic = "abort"` such a font aborts the process.
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, Error> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|_| Error::Subset(PANIC.to_owned()))
}

/// The message of the error a panic in the subsetter becomes.
pub(crate) const PANIC: &str = "internal error in the subsetter";
