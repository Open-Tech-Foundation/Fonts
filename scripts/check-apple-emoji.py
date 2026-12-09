#!/usr/bin/env python3
"""Check `Font::bitmap`'s placement of Apple Color Emoji (`sbix`) against
macOS's own text renderer, Core Text (docs/DECISIONS.md D34).

For each emoji, the `emoji` example gives the PNG it reads from the font
and the rectangle it places it in (font units, y up). The check draws the
same glyph with Core Text at SIZE pixels per em into a transparent bitmap,
at a known baseline origin, and finds the box of its visible pixels (alpha
over a threshold). It finds the same box in our PNG, maps it through our
rectangle at the same size and origin, and requires the two boxes to agree
within TOLERANCE pixels on every side.

A control moves our rectangle right by a tenth of an em: that must not
match, for any glyph, which shows the comparison can tell placements apart.

    scripts/check-apple-emoji.py

macOS only. Needs Pillow and pyobjc (`pyobjc-framework-Quartz`,
`pyobjc-framework-CoreText`), and builds the example with cargo. The font
is the system's own and is never copied.
"""

import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FONT = Path("/System/Library/Fonts/Apple Color Emoji.ttc")
# Pixels per em: one of Apple's strikes, so neither side has to rescale
# much, and large enough that a pixel is a small fraction of a glyph.
SIZE = 96
# Canvas, and the baseline origin in it (y up, from the bottom).
CANVAS, ORIGIN = 256, (64, 64)
ALPHA = 64
TOLERANCE = 2.0
CONTROL_SHIFT = 0.1  # of an em
EMOJI = "😀😂😍🤔😎👍👋🙏💪👀🐶🐱🦊🐼🌍🌈🔥💧🍎🍕🎉🎈⚽🚗🏠💡📚✅"


def ours(out_dir):
    """Runs the example: (PostScript name, units per em, glyph lines)."""
    run = subprocess.run(
        ["cargo", "run", "--quiet", "--release", "-p", "otf-fonts-core", "--example", "emoji",
         "--", str(FONT), "0", EMOJI, str(SIZE), str(out_dir)],
        cwd=ROOT, check=True, capture_output=True, text=True,
    )
    name, upem, glyphs = None, None, []
    for line in run.stdout.splitlines():
        fields = line.split("\t")
        if fields[0] == "postscript_name":
            name = fields[1]
        elif fields[0] == "units_per_em":
            upem = float(fields[1])
        elif fields[0] == "glyph":
            code, gid = fields[1], int(fields[2])
            rect = tuple(float(v) for v in fields[7:11])
            glyphs.append((code, gid, rect))
        elif fields[0] == "missing":
            sys.exit(f"{fields[1]}: no bitmap from otf-fonts")
    return name, upem, glyphs


def ink_box_of_png(path):
    """(left, top, right, bottom) of visible pixels in image pixels, rows
    from the top, and the image size."""
    from PIL import Image

    image = Image.open(path).convert("RGBA")
    alpha = image.getchannel("A").point(lambda a: 255 if a > ALPHA else 0)
    return alpha.getbbox(), image.size


def our_box(png, rect, upem, shift=0.0):
    """Our visible box on the canvas, y up: (x_min, y_min, x_max, y_max)."""
    (left, top, right, bottom), (width, height) = ink_box_of_png(png)
    scale = SIZE / upem
    x0 = ORIGIN[0] + (rect[0] + shift * upem) * scale
    y0 = ORIGIN[1] + rect[1] * scale
    x1 = ORIGIN[0] + (rect[2] + shift * upem) * scale
    y1 = ORIGIN[1] + rect[3] * scale
    sx, sy = (x1 - x0) / width, (y1 - y0) / height
    # Image rows run down from the rectangle's top.
    return (x0 + left * sx, y1 - bottom * sy, x0 + right * sx, y1 - top * sy)


def core_text_font(postscript_name):
    """The face of the system file with this PostScript name, at SIZE."""
    import CoreText
    from Foundation import NSURL

    url = NSURL.fileURLWithPath_(str(FONT))
    for descriptor in CoreText.CTFontManagerCreateFontDescriptorsFromURL(url) or []:
        name = CoreText.CTFontDescriptorCopyAttribute(descriptor, CoreText.kCTFontNameAttribute)
        if name == postscript_name:
            return CoreText.CTFontCreateWithFontDescriptor(descriptor, SIZE, None)
    sys.exit(f"Core Text has no face named {postscript_name} in {FONT}")


def core_text_box(font, gid):
    """Core Text's visible box on the canvas, y up, or None."""
    import CoreText
    import Quartz

    space = Quartz.CGColorSpaceCreateWithName(Quartz.kCGColorSpaceSRGB)
    context = Quartz.CGBitmapContextCreate(
        None, CANVAS, CANVAS, 8, CANVAS * 4, space, Quartz.kCGImageAlphaPremultipliedLast
    )
    # Bitmap contexts are y up from the bottom-left, like the font.
    CoreText.CTFontDrawGlyphs(font, [gid], [Quartz.CGPointMake(*ORIGIN)], 1, context)
    image = Quartz.CGBitmapContextCreateImage(context)
    row_bytes = Quartz.CGImageGetBytesPerRow(image)
    data = bytes(Quartz.CGDataProviderCopyData(Quartz.CGImageGetDataProvider(image)))
    rows = [
        r for r in range(CANVAS)
        if any(data[r * row_bytes + c * 4 + 3] > ALPHA for c in range(CANVAS))
    ]
    cols = [
        c for c in range(CANVAS)
        if any(data[r * row_bytes + c * 4 + 3] > ALPHA for r in rows)
    ]
    if not rows:
        return None
    # Memory rows run from the top: row r covers y from CANVAS-r-1 to CANVAS-r.
    return (min(cols), CANVAS - max(rows) - 1, max(cols) + 1, CANVAS - min(rows))


def close(a, b):
    return a is not None and all(abs(p - q) <= TOLERANCE for p, q in zip(a, b))


def main():
    if not FONT.exists():
        sys.exit(f"{FONT} not found: this check runs on macOS")
    with tempfile.TemporaryDirectory() as tmp:
        name, upem, glyphs = ours(Path(tmp))
        font = core_text_font(name)
        failures = 0
        for code, gid, rect in glyphs:
            png = Path(tmp) / f"{code}.png"
            reference = core_text_box(font, gid)
            placed = our_box(png, rect, upem)
            control = our_box(png, rect, upem, CONTROL_SHIFT)
            ok, control_ok = close(placed, reference), not close(control, reference)
            fmt = lambda box: "none" if box is None else " ".join(f"{v:7.2f}" for v in box)
            print(f"{'ok  ' if ok and control_ok else 'FAIL'} {code} glyph {gid}: "
                  f"Core Text {fmt(reference)} | ours {fmt(placed)}"
                  + ("" if control_ok else " | control matched"))
            failures += not (ok and control_ok)
        print(f"{len(glyphs)} emoji, {failures} failures (tolerance {TOLERANCE} px at {SIZE} ppem)")
        sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
