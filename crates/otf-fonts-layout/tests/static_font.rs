//! A font compiled into the program and the same file in an `Arc` give the
//! same shapes and lines.

#![allow(clippy::unwrap_used)]

use otf_fonts_core::{Font, Tag, Variations};
use otf_fonts_layout::{LayoutOptions, LineOptions, Paragraph, Span, Style, layout};
use otf_fonts_shape::{ShapeOptions, Shaper, shape_text};

static CANTARELL: &[u8] = include_bytes!("../../../corpus/fonts/Cantarell-VF.otf");
static HEBREW: &[u8] = include_bytes!("../../../corpus/fonts/NotoSansHebrew-Regular.ttf");

const TEXT: &str = "Waffles, office AV To שלום עולם fjord 1/2\nsecond e\u{301} line of the text";

fn stack(font: impl Fn(&'static [u8]) -> Font) -> Vec<Shaper> {
    let bold = Variations::new().set(Tag::new(b"wght"), 700.0);
    vec![
        Shaper::new(&font(CANTARELL), &bold).unwrap(),
        Shaper::new(&font(HEBREW), &Variations::new()).unwrap(),
    ]
}

#[test]
fn static_and_shared_fonts_shape_and_lay_out_alike() {
    let fixed = stack(|data| Font::from_static(data, 0).unwrap());
    let shared = stack(|data| Font::from_bytes(data.into(), 0).unwrap());

    let shaped = |fonts: &[Shaper]| {
        let shaped = shape_text(fonts, TEXT, &ShapeOptions::new(17.0)).unwrap();
        assert!(shaped.width() > 0.0);
        format!("{shaped:?}")
    };
    assert_eq!(shaped(&fixed), shaped(&shared));

    let mut options = LayoutOptions::new(17.0);
    options.width = Some(120.0);
    let lines = |fonts: &[Shaper]| format!("{:?}", layout(fonts, TEXT, &options).unwrap());
    assert_eq!(lines(&fixed), lines(&shared));

    // A kept paragraph, and a stack that has both kinds.
    let mixed = [fixed[0].clone(), shared[1].clone()];
    let line = |fonts: &[Shaper]| {
        let base = Style::new(fonts, 17.0);
        let spans = [Span::text(0..TEXT.len(), base)];
        let paragraph = Paragraph::new(TEXT, &base, &spans, &[], &options).unwrap();
        let paragraph = paragraph.into_owned();
        format!("{:?}", paragraph.line(0, &LineOptions::new(120.0)).unwrap())
    };
    assert_eq!(line(&fixed), line(&shared));
    assert_eq!(line(&mixed), line(&shared));
}
