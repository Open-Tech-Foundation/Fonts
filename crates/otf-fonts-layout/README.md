<div align="center">

# otf-fonts-layout

***Lay out paragraphs: line breaking, wrapping, bidi, alignment and ellipsis***

[crates.io](https://crates.io/crates/otf-fonts-layout) | [Docs](https://docs.rs/otf-fonts-layout) | [Fonts](https://github.com/Open-Tech-Foundation/Fonts)

</div>

<div align="right">

*An [Open Tech Foundation](https://opentechf.org/) project*

</div>

> Text and a font stack in, positioned glyphs out: lines broken at UAX #14
> opportunities to fit a width, each reordered for display on its own, aligned
> or justified, with an ellipsis where text is cut. Plain styled text, not
> HTML or CSS: what PDF creation, text boxes and canvas text need.

> [!TIP]
> **Want everything in one dependency?** Use [`otf-fonts`](https://crates.io/crates/otf-fonts):
> it re-exports this crate with shaping and font loading.

## Use it

```rust
use otf_fonts_core::{Font, Variations};
use otf_fonts_layout::{Align, LayoutOptions, layout};
use otf_fonts_shape::Shaper;

let load = |path: &str| -> Result<Shaper, Box<dyn std::error::Error>> {
    let font = Font::from_bytes(std::fs::read(path)?.into(), 0)?;
    Ok(Shaper::new(&font, &Variations::new())?)
};
let stack = [load("NotoSans-Regular.ttf")?, load("NotoSansArabic-Regular.ttf")?];

let options = LayoutOptions::new(12.0).width(200.0).align(Align::Justify).max_lines(4, "…");
let block = layout(&stack, "Invoice 1042: paid in full — شكرا لك", &options)?;
for line in &block.lines {
    for run in &line.runs {
        for glyph in &run.glyphs {
            // Draw glyph.id from stack[run.font] with its origin at (glyph.x, glyph.y).
        }
    }
}
println!("{} lines, {} × {}", block.lines.len(), block.width, block.height);
```

Coordinates start at the top left with y growing downwards, as in a canvas;
each glyph's `y` is on its line's baseline.

### Mixed styles and inline objects

`layout_spans` lays out one paragraph whose spans differ in fonts, size,
letter spacing, features, language and line height, with inline objects (images,
inline blocks) written as U+FFFC, following CSS's line box rules. Each span
carries a `tag` of your own (a colour, a link) that comes back as the run's
`span` index. Stacks compare by identity: build one stack per style and
share it, since separately built stacks never shape together:

```rust
use otf_fonts_layout::{Atom, LayoutOptions, LineHeight, Span, Style, layout_spans};

let text = "Pay now \u{FFFC} or later";
// The paragraph's own style: the strut every line fits, and the ellipsis.
let base = Style::new(&regular, 12.0).line_height(LineHeight::Fixed(18.0));
let spans = [
    Span::text(0..4, Style::new(&regular, 12.0)),
    Span::text(4..8, Style::new(&bold, 16.0).line_height(LineHeight::Fixed(24.0))).tag(RED),
    Span::atom(8..11, Atom::new(24.0, 18.0, 4.0)),
    Span::text(11..text.len(), Style::new(&regular, 12.0)),
];
let block = layout_spans(text, &base, &spans, &[], &LayoutOptions::new(12.0).width(200.0))?;
for line in &block.lines {
    for run in &line.runs {
        // spans[run.span?] has the style and tag; draw from its stack[run.font].
        // The ellipsis (run.span == None) is in the base style.
        // run.underline and run.strikeout place decorations.
    }
    for atom in &line.atoms {
        // Draw the object from (atom.x, atom.baseline - atom.ascent).
    }
}
```

### Inline boxes

An `InlineBox` puts margin, border and padding around a range of the text,
whatever spans are inside. Boxes may nest but not partly overlap. Each line
lists its pieces of them, outer before inner, ready to paint:

```rust
use otf_fonts_layout::{DecorationBreak, InlineBox, InlineEdge};

let side = InlineEdge::new(0.0, 1.0, 4.0); // margin, border, padding
let boxes = [
    InlineBox::new(0..text.len())
        .edges(side, side)
        .decoration_break(DecorationBreak::Clone),
    InlineBox::new(4..7).edges(side, side),
];
let block = layout_spans(text, &base, &spans, &boxes, &options)?;
for line in &block.lines {
    for piece in &line.boxes {
        // Fill piece.border_box() in the colour of boxes[piece.index]; draw a
        // border at each of piece.left and piece.right that is there.
    }
}
```

The positions are horizontal; the height comes from the box's own font.

A box may be empty, such as a padded `<span></span>`: `InlineBox::new(4..4)`
takes the room of its edges there. At the edge of another box it is outside
it, unless `.inside(index)` puts it in the box at that index of the list.

A box is in the paragraph's direction, with its start edge on the left in
left-to-right text. For an element with its own `dir`, set `.direction(…)`: the
start edge of a right-to-left box is on its right. The order of the text comes
from bidi control characters: put U+2067 before its text and U+2069 after it, as
spans with `.inserted_controls(true)`, so that spaces before them can still
disappear at the end of a line.

### One line at a time

`Paragraph` prepares a text once and lays out each line in a width of its
own, such as beside a float. Trying a line changes nothing, so it can be
tried again when its height turns out to reach where there is less room:

```rust
use otf_fonts_layout::{LineOptions, Paragraph};

// The same arguments as layout_spans.
let paragraph = Paragraph::new(text, &base, &spans, &boxes, &options)?;
let (mut at, mut top) = (0, 0.0);
let (mut x, mut width) = room_between(top, top); // yours: free of floats
while let Some(laid) = paragraph.line(at, &LineOptions::new(width).at(x, top))? {
    let bottom = top + laid.line.height;
    let beside = room_between(top, bottom);
    if beside.1 < width {
        (x, width) = beside;
        continue;
    }
    // Draw laid.line. For the last line there is room for, set
    // LineOptions::last, and it ends with the ellipsis if text is left.
    at = laid.next;
    top = bottom;
    (x, width) = room_between(top, top);
}
```

A line costs the same in a paragraph of any length: its glyphs come from the
paragraph's, and it is shaped again only if it starts or ends where a break
changes the shaping.

A `Paragraph` borrows the text and the fonts. That is what to use when it is laid
out and dropped. To store one, such as from frame to frame in a user interface, so
that a new width costs only the lines, call `into_owned`:

```rust
let kept: Paragraph<'static> = paragraph.into_owned();
```

It has a copy of the text and shares the fonts, which costs next to nothing beside
preparing the paragraph.

`Paragraph::min_content_width` and `Paragraph::max_content_width` give the
widest piece that no line break divides, and the widest line without
wrapping, for sizing a box to its text. As in CSS, the breaks inside words
of `OverflowWrap::Anywhere`, the default here, make the first smaller, and
those of `BreakWord` do not. The first is the furthest the text reaches at
width 0, and the second is no less, also where a negative margin, object or
indent takes a line back.

### Language

A style's `language` picks the font's glyphs and the line breaking rules for
its text; without one it takes the paragraph's:

```rust
use otf_fonts_layout::{Span, Style};

let text = "fişek, office";
let style = Style::new(&regular, 12.0);
let spans = [
    Span::text(0..6, style.language("tr")), // keeps the dot: no `fi` ligature, if the font knows Turkish
    Span::text(6..text.len(), style.language("en")),
];
```

### White space and breaking

`white_space`, `word_break`, `overflow_wrap` and `word_spacing` are those of
CSS, and can differ by span:

```rust
use otf_fonts_layout::{InlineBox, Span, Style, WhiteSpace};

let text = "call +1 555 0100 today";
let style = Style::new(&regular, 12.0);
let spans = [
    Span::text(0..5, style),
    Span::text(5..16, style.white_space(WhiteSpace::NoWrap)), // stays on one line
    Span::text(16..text.len(), style),
];
// For each element that sets its own: which text it holds.
let boxes = [InlineBox::new(5..16).white_space(WhiteSpace::NoWrap)];
```

Collapsing spaces, and turning line feeds into spaces, stays with the caller.

## API

| Item | Purpose |
| --- | --- |
| `layout` | Lay out text across a font stack, in one style |
| `layout_spans`, `Span`, `Style`, `Atom` | Lay out a paragraph of mixed styles and inline objects; spans tile the text and carry a caller's tag |
| `Paragraph`, `LineOptions`, `LineLayout` | Prepare a paragraph once, then lay out any line of it in any width; its smallest and largest widths |
| `LayoutOptions` | Size and shaping, width, alignment (of the last line too), first line's indent, line height, line limit, ellipsis, `white_space`, `word_break`, `overflow_wrap`, tab size, a limit on the work |
| `Align`, `LineHeight` | Start, end, left, right, centre, justify; normal, relative or fixed line height |
| `Layout`, `Line` | Lines with their text range, position, width, baseline and metrics; block size, whether text was cut, uncovered text; `glyph_texts` gives each glyph's text for a PDF `ToUnicode` map or a font subset |
| `PositionedRun`, `PositionedGlyph` | Runs in visual order with a font and span each, and the font's underline and strikeout; glyphs at their final position |
| `WholePixelMetrics` | A font's ascent, descent, line gap and leading as `LayoutOptions::whole_pixels` rounds them |
| `PositionedAtom` | An inline object's place on its line |
| `BaselineShift` | A text span's or atom's `vertical-align`: sub, super, middle or a length |
| `InlineBox`, `InlineEdge` | Margin, border and padding around a range of the text; boxes nest |
| `BoxFragment`, `PositionedEdge`, `EdgeSide` | A box's piece on a line: its margin, border, padding and content extents, and the edges it draws |
| `DecorationBreak` | CSS `box-decoration-break`: a wrapped box's edges once (`Slice`) or on every line (`Clone`) |
| `WhiteSpace` | CSS `white-space`: whether lines wrap, and whether spaces at their end are removed, kept or hang |
| `WordBreak` | CSS `word-break`: normal, break-all or keep-all |
| `OverflowWrap` | CSS `overflow-wrap`: normal, anywhere or break-word |
| `Error` | Shaping errors, invalid widths, spacing or line positions, invalid spans (`SpanProblem`) and invalid boxes (`BoxProblem`) |

## Behaviour

| Topic | Rule |
| --- | --- |
| **Line breaks** | UAX #14 for Unicode 18 (ICU4X), matching every line of Unicode's `LineBreakTest.txt`; hard breaks at line feed, CR LF, U+2028, U+2029 |
| **Wrapping** | Greedy fill; spaces at the end of a line are removed, kept or hang, by `white_space`; a word wider than the line breaks between grapheme clusters, or overflows with `OverflowWrap::Normal`; `word_break` adds breaks between letters (`BreakAll`) or keeps CJK words whole (`KeepAll`) |
| **Bidi** | Levels per paragraph, rules L1 and L2 per line, so trailing spaces and run order are right for each line |
| **Alignment** | Start and end follow each paragraph's direction; justify widens word spaces on all but a paragraph's last line |
| **Ellipsis** | With `max_lines`, or `no_wrap` and a width: text is cut at a grapheme boundary and the ellipsis placed at the line's end in its direction |
| **Line height** | As CSS: the base style is a strut on every line; each style on the line brings its own line height, shared above and below its first font's ascent and descent (half-leading), so fallback fonts never make a fixed-height line taller; `Normal` also counts the fallback fonts in use; a baseline shift moves the box and the line grows to fit; atoms bring their ascent and descent; the line covers them all |
| **Inline boxes** | A box's start edge stays with its first character and its end edge with its last visible one, at every nesting level, so no break separates them; a box over several lines has its start on the first and its end on the last, or both on every line that shows some of it (`DecorationBreak::Clone`); edges sit on the paragraph's start and end sides; text does not shape across an edge |
| **Spans** | Bidi and line breaking over the whole paragraph; spans whose styles shape alike shape together, so kerning and ligatures survive a colour change; the ellipsis is in the base style |
| **Language** | Per span, else the paragraph's: language-specific glyphs, and for Chinese and Japanese the breaks of CSS `line-break: normal` (before small kana, `ー`, `〜`, `゠`); spans in different languages never shape together |
| **Mixed settings** | After a space, the `white_space` of the space decides whether a line can wrap; between other characters, that of the innermost box around both that sets it, else the spans' if they agree, else the paragraph's (CSS Text 3 §5.1); for `word_break` and `overflow_wrap`, the text before decides |
| **Tabs** | Stops every `tab_size` spaces of the first font of the tab's style |

## Features

| Feature | Default | Adds |
| --- | --- | --- |
| `complex-scripts` | Yes | Dictionary line breaking for Thai, Lao, Khmer and Myanmar, which do not put spaces between words. Without it they break only at spaces and punctuation |

## Part of Fonts

| Crate | Role |
| --- | --- |
| [`otf-fonts`](https://crates.io/crates/otf-fonts) | The facade most users want |
| [`otf-fonts-core`](https://crates.io/crates/otf-fonts-core) | Load, inspect, metrics, cmap, outlines, variations |
| [`otf-fonts-shape`](https://crates.io/crates/otf-fonts-shape) | Shaping, itemization, bidi, fallback |
| [`otf-fonts-layout`](https://crates.io/crates/otf-fonts-layout) | Paragraph layout |
| [`otf-fonts-subset`](https://crates.io/crates/otf-fonts-subset) | Subsetting for embedding |
| [`otf-fonts-woff`](https://crates.io/crates/otf-fonts-woff) | WOFF and WOFF2 decoding |

## License

Apache-2.0 — see [LICENSE](https://github.com/Open-Tech-Foundation/Fonts/blob/main/LICENSE).
