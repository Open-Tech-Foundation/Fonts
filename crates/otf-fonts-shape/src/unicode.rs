//! Unicode properties from ICU4X, in the forms itemization needs.

use icu_properties::{
    CodePointMapData, CodePointSetData, PropertyNamesShort,
    props::{DefaultIgnorableCodePoint, GeneralCategory, Script},
};
use otf_fonts_core::Tag;

/// The script of `ch`, with `Common` (`Zyyy`) and `Inherited` (`Zinh`) left
/// for the caller to resolve from context.
pub(crate) fn script(ch: char) -> Script {
    CodePointMapData::<Script>::new().get(ch)
}

/// `Common`, `Inherited` and `Unknown` carry no script of their own: they
/// take the script of the text around them (UAX #24).
pub(crate) fn is_neutral_script(script: Script) -> bool {
    script == Script::Common || script == Script::Inherited || script == Script::Unknown
}

/// The ISO 15924 tag of a script (`Latn`, `Taml`, `Arab`); `Zyyy` if ICU has
/// no short name for it.
pub(crate) fn script_tag(script: Script) -> Tag {
    let mut tag = *b"Zyyy";
    if let Some(name) = PropertyNamesShort::<Script>::new().get_locale_script(script)
        && let Some(four) = name.as_str().as_bytes().get(..4)
    {
        tag.copy_from_slice(four);
    }
    Tag(tag)
}

/// Characters a font need not cover for a cluster to count as covered: they
/// are invisible (ZWJ, variation selectors, controls) and shapers either
/// consume them or draw nothing.
pub(crate) fn is_ignorable_for_coverage(ch: char) -> bool {
    CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(ch)
        || matches!(
            CodePointMapData::<GeneralCategory>::new().get(ch),
            GeneralCategory::Control | GeneralCategory::Format
        )
}
