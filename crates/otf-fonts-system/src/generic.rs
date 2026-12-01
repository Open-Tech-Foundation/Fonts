//! The generic families of each platform.

use otf_fonts_core::{Collection, Generic};

/// The bundled fallback family, last in every generic family's list when
/// the `bundled-fallback` feature is on: CSS generics "will always match a
/// locally installed font".
const BUNDLED: &str = "Noto Sans";

/// Sets each generic family of `collection` to the platform's usual fonts,
/// in order of preference. Families the collection lacks are passed over
/// when matching, so the lists can name fonts that may not be installed.
pub fn set_generic_families(collection: &mut Collection) {
    for (generic, families) in table() {
        let mut list: Vec<&str> = families.to_vec();
        if cfg!(feature = "bundled-fallback") {
            list.push(BUNDLED);
        }
        collection.set_generic(generic, &list);
    }
}

#[cfg(target_os = "windows")]
fn table() -> [(Generic, &'static [&'static str]); 8] {
    [
        (Generic::SansSerif, &["Arial", "Segoe UI"]),
        (Generic::Serif, &["Times New Roman", "Georgia"]),
        (Generic::Monospace, &["Consolas", "Courier New"]),
        (Generic::Cursive, &["Comic Sans MS"]),
        (Generic::Fantasy, &["Impact"]),
        (Generic::SystemUi, &["Segoe UI", "Arial"]),
        (Generic::Emoji, &["Segoe UI Emoji"]),
        (Generic::Math, &["Cambria Math"]),
    ]
}

#[cfg(target_os = "macos")]
fn table() -> [(Generic, &'static [&'static str]); 8] {
    [
        (
            Generic::SansSerif,
            &["Helvetica", "Helvetica Neue", "Arial"],
        ),
        (Generic::Serif, &["Times", "Times New Roman"]),
        (Generic::Monospace, &["Menlo", "Courier"]),
        (Generic::Cursive, &["Apple Chancery"]),
        (Generic::Fantasy, &["Papyrus"]),
        (
            Generic::SystemUi,
            &["SF Pro", "Helvetica Neue", "Helvetica"],
        ),
        (Generic::Emoji, &["Apple Color Emoji"]),
        (Generic::Math, &["STIX Two Math"]),
    ]
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn table() -> [(Generic, &'static [&'static str]); 8] {
    [
        (
            Generic::SansSerif,
            &[
                "Noto Sans",
                "DejaVu Sans",
                "Liberation Sans",
                "Cantarell",
                "Ubuntu",
            ],
        ),
        (
            Generic::Serif,
            &["Noto Serif", "DejaVu Serif", "Liberation Serif"],
        ),
        (
            Generic::Monospace,
            &[
                "Noto Sans Mono",
                "DejaVu Sans Mono",
                "Liberation Mono",
                "Ubuntu Mono",
            ],
        ),
        (Generic::Cursive, &[]),
        (Generic::Fantasy, &[]),
        (
            Generic::SystemUi,
            &["Cantarell", "Ubuntu", "Noto Sans", "DejaVu Sans"],
        ),
        (Generic::Emoji, &["Noto Color Emoji"]),
        (Generic::Math, &["Noto Sans Math", "STIX Two Math"]),
    ]
}
