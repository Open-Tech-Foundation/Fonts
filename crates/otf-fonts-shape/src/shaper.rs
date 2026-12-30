//! Shaping one run of text with one font.

use core::fmt;
use core::ops::Range;
use std::sync::{Arc, Mutex};

use harfrust::{Buffer, ShapePlan, ShapePlanKey, ShaperFont};
use otf_fonts_core::{Font, GlyphId, Tag, Variations};
use read_fonts::model;

use crate::Error;

/// Characters of context passed to the shaper on each side of a run, so
/// joining and reordering at run boundaries see their neighbours. HarfBuzz
/// keeps at most 5.
const CONTEXT_CHARS: usize = 5;

/// Shape plans kept per shaper. A plan depends on direction, script,
/// language and features; a document rarely uses more than a handful of
/// combinations per font, and building a plan costs more than shaping a short
/// run with it.
const PLAN_CACHE_SIZE: usize = 16;

/// A font prepared for shaping at one position in its variation space.
///
/// Building a `Shaper` resolves the variation settings once; shaping with it
/// is then cheap. It is immutable, cheap to clone and can be shared across
/// threads; create one per font and location and reuse it.
#[derive(Clone)]
pub struct Shaper {
    font: Font,
    model: model::Font,
    units_per_em: f32,
    /// Most recently used first. Shared by clones.
    plans: Arc<Mutex<Vec<Arc<ShapePlan>>>>,
}

impl Shaper {
    /// Prepares `font` for shaping at `variations` (ignored by a static font).
    ///
    /// A NaN or infinite variation value is
    /// [`InvalidCoordinate`](otf_fonts_core::Error::InvalidCoordinate), as in
    /// [`Font::instance`].
    pub fn new(font: &Font, variations: &Variations) -> Result<Self, Error> {
        if let Some(&(axis, value)) = variations.settings().iter().find(|(_, v)| !v.is_finite()) {
            return Err(Error::Font(otf_fonts_core::Error::InvalidCoordinate {
                axis,
                value,
            }));
        }
        let data: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(SharedBytes(font.data().clone()));
        let default = model::Font::new(model::Blob::from(data), font.index())
            .ok_or(Error::Font(otf_fonts_core::Error::NotAFont))?;
        let model = if variations.settings().is_empty() {
            default
        } else {
            default
                .instance_builder()
                .variations(variations.settings().iter().map(|(tag, value)| {
                    model::Variation::new(read_fonts::types::Tag::new(&tag.0), *value)
                }))
                .build()
        };
        let units_per_em = f32::from(model.units_per_em());
        if units_per_em <= 0.0 {
            return Err(Error::Font(otf_fonts_core::Error::Malformed(
                "head.unitsPerEm is zero".into(),
            )));
        }
        Ok(Self {
            font: font.clone(),
            model,
            units_per_em,
            plans: Arc::new(Mutex::new(Vec::new())),
        })
    }

    /// The font this shaper uses.
    pub fn font(&self) -> &Font {
        &self.font
    }

    /// The font maps `ch` to a glyph.
    pub fn covers(&self, ch: char) -> bool {
        self.model.charmap().map_unicode(ch).is_some()
    }

    /// Shapes `text` as a single run: one font, one direction, one script.
    ///
    /// Use [`shape_text`](crate::shape_text) for text that may mix scripts,
    /// directions or fonts. Here the direction and script come from
    /// `options`; when unset they are guessed as HarfBuzz does: the script
    /// from the first character that has one, the direction from the script
    /// (so Arabic digits alone shape right to left). Clusters are byte
    /// offsets into `text`.
    pub fn shape(&self, text: &str, options: &ShapeOptions) -> Result<Vec<Glyph>, Error> {
        options.check(text)?;
        let script = options
            .script
            .or_else(|| crate::itemize::first_script(text));
        self.shape_range(text, 0..text.len(), options.direction, script, options)
    }

    /// Shapes `text[range]` with the text around it as context. Clusters are
    /// byte offsets into the whole of `text`.
    pub(crate) fn shape_range(
        &self,
        text: &str,
        range: Range<usize>,
        direction: Option<Direction>,
        script: Option<Tag>,
        options: &ShapeOptions,
    ) -> Result<Vec<Glyph>, Error> {
        Runs::default().shape(self, text, range, direction, script, options)
    }
}

/// Shapes runs one after the other, and keeps what they can share: the buffer,
/// and what a font and its options need. Setting those up takes longer than
/// shaping a run of a few characters.
#[derive(Default)]
pub(crate) struct Runs<'a> {
    buffer: Buffer,
    /// For the fonts and options used last, the latest first.
    ready: Vec<Ready<'a>>,
}

/// A font and options, ready to shape with.
struct Ready<'a> {
    shaper: &'a Shaper,
    options: &'a ShapeOptions,
    font: ShaperFont<'a, 'a>,
    language: Option<harfrust::Language>,
    features: Vec<harfrust::Feature>,
    /// The plan used last.
    plan: Option<Arc<ShapePlan>>,
}

/// How many of [`Runs::ready`] are kept: enough for text that goes back and
/// forth between a few.
const READY: usize = 4;

impl<'a> Runs<'a> {
    /// See [`Shaper::shape_range`].
    pub fn shape(
        &mut self,
        shaper: &'a Shaper,
        text: &str,
        range: Range<usize>,
        direction: Option<Direction>,
        script: Option<Tag>,
        options: &'a ShapeOptions,
    ) -> Result<Vec<Glyph>, Error> {
        let run = text.get(range.clone()).ok_or(Error::InvalidRange)?;
        let (before, after) = context(text, &range);
        let ready = self
            .ready
            .iter()
            .position(|r| core::ptr::eq(r.shaper, shaper) && core::ptr::eq(r.options, options));
        match ready {
            Some(0) => {}
            Some(i) => self.ready.swap(0, i),
            None => {
                self.ready.truncate(READY - 1);
                self.ready.insert(0, Ready::new(shaper, options));
            }
        }
        let Self { buffer, ready } = self;
        let Some(ready) = ready.first_mut() else {
            return Ok(Vec::new());
        };

        buffer.clear();
        buffer.set_pre_context(before);
        buffer.push_str(run);
        buffer.set_post_context(after);
        if let Some(direction) = direction {
            buffer.set_direction(match direction {
                Direction::LeftToRight => harfrust::Direction::LeftToRight,
                Direction::RightToLeft => harfrust::Direction::RightToLeft,
            });
        }
        buffer.set_script(
            script.and_then(|tag| harfrust::Script::from_iso15924_tag(harfrust::Tag::new(&tag.0))),
        );
        buffer.set_language(ready.language.clone());
        buffer.guess_segment_properties();

        let fits = |p: &Arc<ShapePlan>| {
            p.script() == buffer.script() && p.direction() == buffer.direction()
        };
        let plan = match ready.plan.take().filter(fits) {
            Some(plan) => plan,
            None => shaper.plan(buffer, &ready.features),
        };
        let shaped = harfrust::shape(
            &ready.font,
            buffer,
            harfrust::ShapeOptions::new()
                .features(&ready.features)
                .plan(Some(&plan)),
        );
        ready.plan = Some(plan);
        shaped.map_err(|e| Error::Shaping(e.to_string()))?;

        let scale = options.size / shaper.units_per_em;
        let offset = range.start as u32;
        Ok(buffer
            .glyph_infos()
            .iter()
            .zip(buffer.glyph_positions())
            .map(|(info, pos)| Glyph {
                id: GlyphId(info.glyph_id),
                cluster: info.cluster + offset,
                x_advance: pos.x_advance as f32 * scale,
                y_advance: pos.y_advance as f32 * scale,
                x_offset: pos.x_offset as f32 * scale,
                y_offset: pos.y_offset as f32 * scale,
                unsafe_to_break: info.unsafe_to_break(),
            })
            .collect())
    }
}

impl<'a> Ready<'a> {
    fn new(shaper: &'a Shaper, options: &'a ShapeOptions) -> Self {
        let language = options.language.as_deref();
        let features = options.features.iter();
        Self {
            shaper,
            options,
            font: ShaperFont::new(&shaper.model),
            language: language.and_then(|lang| lang.parse().ok()),
            features: features
                .map(|f| harfrust::Feature::new(harfrust::Tag::new(&f.tag.0), f.value, ..))
                .collect(),
            plan: None,
        }
    }
}

impl Shaper {
    /// The cached plan for the buffer's direction, script and language and
    /// these features, building and caching it if needed.
    fn plan(&self, buffer: &Buffer, features: &[harfrust::Feature]) -> Arc<ShapePlan> {
        let key = ShapePlanKey::new(&self.model, buffer.script(), buffer.direction())
            .language(buffer.language())
            .features(features);
        // A poisoned lock only means another thread panicked mid-update;
        // the cache is then skipped, never trusted.
        if let Ok(mut plans) = self.plans.lock()
            && let Some(i) = plans.iter().position(|p| key.matches(p))
        {
            let plan = plans.remove(i);
            plans.insert(0, plan.clone());
            return plan;
        }
        let plan = Arc::new(ShapePlan::new(
            &self.model,
            buffer.direction(),
            buffer.script(),
            buffer.language(),
            features,
        ));
        if let Ok(mut plans) = self.plans.lock() {
            plans.insert(0, plan.clone());
            plans.truncate(PLAN_CACHE_SIZE);
        }
        plan
    }
}

impl fmt::Debug for Shaper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shaper").field("font", &self.font).finish()
    }
}

/// `Arc<[u8]>` as the `AsRef<[u8]>` read-fonts' `Blob` shares without copying.
struct SharedBytes(Arc<[u8]>);

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// The text before and after `range` that can change how it shapes.
pub(crate) fn context<'t>(text: &'t str, range: &Range<usize>) -> (&'t str, &'t str) {
    let before = text.get(..range.start).unwrap_or_default();
    let after = text.get(range.end..).unwrap_or_default();
    (
        last_chars(before, CONTEXT_CHARS),
        first_chars(after, CONTEXT_CHARS),
    )
}

fn last_chars(s: &str, n: usize) -> &str {
    let start = s
        .char_indices()
        .rev()
        .nth(n.saturating_sub(1))
        .map_or(0, |(i, _)| i);
    s.get(start..).unwrap_or_default()
}

fn first_chars(s: &str, n: usize) -> &str {
    let end = s.char_indices().nth(n).map_or(s.len(), |(i, _)| i);
    s.get(..end).unwrap_or_default()
}

/// Horizontal text direction.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Left to right: Latin, Tamil, Devanagari, CJK.
    LeftToRight,
    /// Right to left: Arabic, Hebrew.
    RightToLeft,
}

impl Direction {
    /// The direction of a bidi embedding level: even levels are left to
    /// right, odd ones right to left.
    pub fn from_level(level: u8) -> Self {
        if level.is_multiple_of(2) {
            Self::LeftToRight
        } else {
            Self::RightToLeft
        }
    }
}

/// An OpenType feature setting: `liga` off, `smcp` on, `salt` 2.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Feature {
    /// The feature tag.
    pub tag: Tag,
    /// 0 turns the feature off, 1 on; higher values pick an alternate.
    pub value: u32,
}

impl Feature {
    /// A feature setting for the whole text.
    pub const fn new(tag: Tag, value: u32) -> Self {
        Self { tag, value }
    }
}

/// How to shape: size, features, and optionally a forced direction, script
/// and language.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ShapeOptions {
    /// Font size in units per em; positions come out in the same units.
    pub size: f32,
    /// Feature settings on top of the shaper's defaults for the script.
    pub features: Vec<Feature>,
    /// The base direction. `None` lets [`shape_text`](crate::shape_text)
    /// take the paragraph direction from the first strong character (UAX #9
    /// rules P2–P3, left to right if there is none), and lets
    /// [`Shaper::shape`] take it from the script, as HarfBuzz does.
    pub direction: Option<Direction>,
    /// The script, as an ISO 15924 tag, for [`Shaper::shape`]. `None`
    /// detects it. [`shape_text`](crate::shape_text) always detects scripts
    /// per run and ignores this.
    pub script: Option<Tag>,
    /// The BCP 47 language (`ta`, `sr`, `tr`), which selects
    /// language-specific forms. `None` uses the script's defaults.
    pub language: Option<String>,
    /// Longest text accepted, in bytes; longer text is [`Error::TooLong`]
    /// rather than unbounded work. Default 1 MiB.
    pub max_len: usize,
}

impl ShapeOptions {
    /// Shaping at `size` with default features, detected direction and
    /// script, and no language.
    pub fn new(size: f32) -> Self {
        Self {
            size,
            features: Vec::new(),
            direction: None,
            script: None,
            language: None,
            max_len: 1 << 20,
        }
    }

    /// Adds a feature setting.
    #[must_use]
    pub fn feature(mut self, tag: Tag, value: u32) -> Self {
        self.features.push(Feature::new(tag, value));
        self
    }

    /// Forces the base direction.
    #[must_use]
    pub fn direction(mut self, direction: Direction) -> Self {
        self.direction = Some(direction);
        self
    }

    /// Forces the script (ISO 15924 tag) for [`Shaper::shape`].
    #[must_use]
    pub fn script(mut self, script: Tag) -> Self {
        self.script = Some(script);
        self
    }

    /// Sets the BCP 47 language.
    #[must_use]
    pub fn language(mut self, language: impl Into<String>) -> Self {
        self.language = Some(language.into());
        self
    }

    pub(crate) fn check(&self, text: &str) -> Result<(), Error> {
        if !(self.size.is_finite() && self.size > 0.0) {
            return Err(Error::Font(otf_fonts_core::Error::InvalidSize(self.size)));
        }
        if text.len() > self.max_len {
            return Err(Error::TooLong {
                len: text.len(),
                max: self.max_len,
            });
        }
        Ok(())
    }
}

/// One positioned glyph.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Glyph {
    /// The glyph in the run's font. `GlyphId::NOTDEF` where the font has no
    /// glyph for the text.
    pub id: GlyphId,
    /// Byte offset of the first character of the text this glyph came from.
    /// Glyphs that share a cluster form one unbreakable unit.
    pub cluster: u32,
    /// How far to move the pen after this glyph, horizontally.
    pub x_advance: f32,
    /// How far to move the pen after this glyph, vertically (0 for
    /// horizontal text).
    pub y_advance: f32,
    /// Horizontal shift from the pen position where the glyph is drawn.
    pub x_offset: f32,
    /// Vertical shift from the pen position where the glyph is drawn.
    pub y_offset: f32,
    /// Breaking a line before this glyph changes how it shapes, so a line
    /// broken here must be shaped again.
    pub unsafe_to_break: bool,
}
