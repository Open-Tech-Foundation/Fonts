#!/usr/bin/env python3
"""Check that CFF subsets embedded as PDF readers expect draw the right
glyphs in poppler and Ghostscript (docs/DECISIONS.md D30).

For each case the subset example writes a subset and its bare CFF
(`Subset::cff`). Each is embedded in a one-page PDF as a `CIDFontType0`
font with `Identity-H`, one glyph per cell:

- `bare`: `FontFile3 /CIDFontType0C` with the bare CFF and `Subset::cid`
  codes (glyph IDs for a name-keyed font). This must match the reference
  in both renderers.
- `control`: the same font with every code moved to the next glyph's.
  This must not match, which shows the comparison can tell glyphs apart.
- `opentype-cid` and `opentype-gid`: the whole subset as `FontFile3
  /OpenType`, with CID or glyph ID codes. These are reported but not
  required: readers disagree about them (D30).

The reference page draws each glyph as a filled path from fontTools'
outlines of the original font (instanced by fontTools' instancer for a
pinned case), so it does not depend on our subsetter. Pages are rendered
at 150 dpi with anti-aliasing and compared cell by cell on a blurred grey
image. A cell matches when the difference is under 0.4 of the
reference's ink: right glyphs measure up to about 0.3 (poppler hints text
but not paths), wrong ones from about 0.5.

    scripts/check-pdf-cff.py

Needs fontTools, poppler's `pdftoppm` and Ghostscript's `gs`. Source Sans 3
(name-keyed CFF) is checked when the external corpus has it
(`tsr corpus:fetch`).
"""

import io
import json
import shutil
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

from fontTools.pens.basePen import BasePen
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

ROOT = Path(__file__).resolve().parent.parent
FONTS = ROOT / "corpus" / "fonts"
EXTERNAL = ROOT / "corpus" / "external"
SIZE, X0, Y0, STEP, DPI = 40, 20, 30, 46, 150
JP_TEXT = "日本語のテキスト、漢字とかな。"

# (label, font, subset options)
CASES = [
    ("Noto Sans JP, CID-keyed", FONTS / "NotoSansJP-Subset.otf", ["--text", JP_TEXT]),
    ("Noto Sans JP, CID-keyed, retained IDs", FONTS / "NotoSansJP-Subset.otf",
     ["--text", JP_TEXT, "--retain-gids"]),
    ("Noto Sans JP, CID-keyed, desubroutinized", FONTS / "NotoSansJP-Subset.otf",
     ["--text", JP_TEXT, "--desubroutinize"]),
    ("Cantarell CFF2 pinned at wght=700", FONTS / "Cantarell-VF.otf",
     ["--text", "Hamburgefonstiv", "--instance", "wght=700"]),
    ("Source Sans 3, name-keyed",
     EXTERNAL / "source-sans/OTF/SourceSans3-Regular.otf", ["--text", "Hamburgefonstiv"]),
]


def write_pdf(path, width, content, resources, extra):
    """A one-page PDF. `extra` objects are numbered from 5 up."""
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 %d 100] /Contents 4 0 R /Resources %s >>"
        % (width, resources),
        stream(b"", content),
        *extra,
    ]
    out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for i, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n" % i + body + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    for offset in offsets:
        out += b"%010d 00000 n \n" % offset
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, xref)
    path.write_bytes(out)


def stream(entries, raw):
    packed = zlib.compress(raw)
    return (b"<< %s /Length %d /Filter /FlateDecode >>\nstream\n" % (entries, len(packed))
            + packed + b"\nendstream")


def font_pdf(path, width, codes, program, subtype, bounds):
    content = b"BT /F1 %d Tf\n" % SIZE
    for i, code in enumerate(codes):
        content += b"1 0 0 1 %d %d Tm <%04X> Tj\n" % (X0 + STEP * i, Y0, code)
    content += b"ET"
    write_pdf(path, width, content, b"<< /Font << /F1 5 0 R >> >>", [
        b"<< /Type /Font /Subtype /Type0 /BaseFont /Sub /Encoding /Identity-H "
        b"/DescendantFonts [6 0 R] >>",
        b"<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Sub /CIDSystemInfo << /Registry (Adobe) "
        b"/Ordering (Identity) /Supplement 0 >> /FontDescriptor 7 0 R /DW 1000 >>",
        b"<< /Type /FontDescriptor /FontName /Sub /Flags 4 /FontBBox [%d %d %d %d] /ItalicAngle 0 "
        b"/Ascent 880 /Descent -120 /CapHeight 700 /StemV 80 /FontFile3 8 0 R >>" % tuple(bounds),
        stream(b"/Subtype /" + subtype, program),
    ])


class PdfPen(BasePen):
    """Glyph outlines as PDF path operators, scaled to SIZE at `dx`."""

    def __init__(self, glyph_set, dx, upem):
        super().__init__(glyph_set)
        self.ops, self.dx, self.scale = [], dx, SIZE / upem

    def point(self, pt):
        return "%.3f %.3f" % (self.dx + pt[0] * self.scale, Y0 + pt[1] * self.scale)

    def _moveTo(self, pt):
        self.ops.append(self.point(pt) + " m")

    def _lineTo(self, pt):
        self.ops.append(self.point(pt) + " l")

    def _curveToOne(self, a, b, c):
        self.ops.append(f"{self.point(a)} {self.point(b)} {self.point(c)} c")

    def _closePath(self):
        self.ops.append("h")


def reference_pdf(path, width, original, old_gids):
    order, glyph_set = original.getGlyphOrder(), original.getGlyphSet()
    upem = original["head"].unitsPerEm
    ops = []
    for i, old in enumerate(old_gids):
        pen = PdfPen(glyph_set, X0 + STEP * i, upem)
        glyph_set[order[old]].draw(pen)
        ops += pen.ops + ["f"]
    write_pdf(path, width, "\n".join(ops).encode(), b"<< >>", [])


def render(pdf, engine, work):
    """The page as rows of grey values, 0 black to 255 white."""
    out = work / f"{pdf.stem}.{engine}.pgm"
    if engine == "poppler":
        cmd = ["pdftoppm", "-r", str(DPI), "-gray", "-singlefile", str(pdf), str(out.with_suffix(""))]
    else:
        cmd = ["gs", "-q", "-dNOPAUSE", "-dBATCH", "-dSAFER", "-dTextAlphaBits=4",
               "-dGraphicsAlphaBits=4", "-sDEVICE=pgmraw", f"-r{DPI}", f"-sOutputFile={out}", str(pdf)]
    subprocess.run(cmd, capture_output=True, check=False)
    if not out.exists():
        return None
    return read_pgm(out)


def read_pgm(path):
    data = path.read_bytes()
    fields, i = [], 0
    while len(fields) < 4:
        while data[i:i + 1].isspace():
            i += 1
        if data[i:i + 1] == b"#":
            i = data.index(b"\n", i)
            continue
        j = i
        while not data[j:j + 1].isspace():
            j += 1
        fields.append(data[i:j])
        i = j
    width, height = int(fields[1]), int(fields[2])
    pixels = data[i + 1:i + 1 + width * height]
    return [pixels[r * width:(r + 1) * width] for r in range(height)]


def cells(image, count):
    """Per glyph cell: ink (darkness 0–1) on a grid of 4-pixel blocks, a
    blur that forgives anti-aliasing and hinting differences."""
    px_per_pt = DPI / 72
    out = []
    for i in range(count):
        left = round((X0 + STEP * i) * px_per_pt)
        right = round((X0 + STEP * (i + 1)) * px_per_pt)
        grid = []
        for top in range(0, len(image) - 3, 4):
            for x in range(left, right - 3, 4):
                block = [255 - image[top + dy][x + dx] for dy in range(4) for dx in range(4)]
                grid.append(sum(block) / (16 * 255))
        out.append(grid)
    return out


def compare(reference, image, count):
    """Cells (by index) that do not match the reference."""
    if image is None or len(image) != len(reference) or len(image[0]) != len(reference[0]):
        return list(range(count))
    bad = []
    for i, (want, got) in enumerate(zip(cells(reference, count), cells(image, count))):
        ink = sum(want)
        if ink == 0:
            continue
        if sum(abs(a - b) for a, b in zip(want, got)) > ink * 0.4:
            bad.append(i)
    return bad


def main():
    for tool in ("pdftoppm", "gs"):
        if not shutil.which(tool):
            sys.exit(f"needs {tool}")
    binary = ROOT / "target" / "release" / "examples" / "subset"
    subprocess.run(["cargo", "build", "--release", "-q", "-p", "otf-fonts-subset",
                    "--example", "subset"], cwd=ROOT, check=True)
    failures = checked = 0
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        for label, font_path, options in CASES:
            if not font_path.exists():
                print(f"- {label}: skipped, {font_path.relative_to(ROOT)} not fetched")
                continue
            sub_path, cff_path = work / "subset.otf", work / "subset.cff"
            run = subprocess.run([str(binary), str(font_path), str(sub_path), "--cff", str(cff_path),
                                  *options], capture_output=True, text=True)
            if run.returncode != 0:
                print(f"✗ {label}: subset failed: {run.stderr.strip()}")
                failures += 1
                continue
            info = json.loads(run.stdout)
            data, cff = sub_path.read_bytes(), cff_path.read_bytes()
            if cff != TTFont(io.BytesIO(data)).reader["CFF "]:
                print(f"✗ {label}: Subset::cff is not the subset's CFF table")
                failures += 1
            # Glyphs with text, in new ID order, and their original IDs.
            new_ids = sorted(int(g) for g in info["to_unicode"])
            old_of = {new: old for old, new in info["glyph_map"]}
            original = TTFont(font_path)
            if "--instance" in options:
                spec = options[options.index("--instance") + 1]
                location = {k: float(v) for k, v in (p.split("=") for p in spec.split(","))}
                original = instancer.instantiateVariableFont(original, location)
            cids = info["cids"]
            codes = [cids[g] for g in new_ids] if cids else new_ids
            width = X0 * 2 + STEP * len(new_ids)
            count = len(new_ids)
            pdfs = {
                "bare": (codes, cff, b"CIDFontType0C"),
                "control": (codes[1:] + codes[:1], cff, b"CIDFontType0C"),
                "opentype-cid": (codes, data, b"OpenType"),
                "opentype-gid": (new_ids, data, b"OpenType"),
            }
            reference_pdf(work / "reference.pdf", width, original, [old_of[g] for g in new_ids])
            for name, (pdf_codes, program, subtype) in pdfs.items():
                font_pdf(work / f"{name}.pdf", width, pdf_codes, program, subtype, info["bounds"])
            results = []
            for engine in ("poppler", "gs"):
                reference = render(work / "reference.pdf", engine, work)
                for name in pdfs:
                    bad = compare(reference, render(work / f"{name}.pdf", engine, work), count)
                    results.append((engine, name, bad))
            checked += 1
            status = []
            ok = True
            for engine, name, bad in results:
                if name == "bare" and bad:
                    ok = False
                    status.append(f"{engine} bare: cells {bad} differ")
                elif name == "control" and len(bad) < count:
                    ok = False
                    status.append(f"{engine} control: {count - len(bad)} wrong glyphs matched")
                elif name.startswith("opentype"):
                    status.append(f"{engine} {name} {'ok' if not bad else f'{len(bad)}/{count} wrong'}")
            failures += not ok
            print(f"{'✓' if ok else '✗'} {label}: {count} glyphs; " + "; ".join(status))
    print(f"\n{checked} subsets checked, {failures} failures")
    sys.exit(1 if failures or not checked else 0)


if __name__ == "__main__":
    main()
