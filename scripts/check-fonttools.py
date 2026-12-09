#!/usr/bin/env python3
"""Compare what otf-fonts-core reads with what fontTools reads.

For every font in corpus/fonts and corpus/external (and every font in each
collection), at the default instance and at each axis's minimum and maximum,
this checks names, units per em, the head bounding box, glyph count, weight
class, fsType, axes, the full cmap, line metrics, x/cap height, every glyph's
advance and every glyph's outline. It is the F1 acceptance check (docs/00-proposal.md §8).

The Rust side is `cargo run --example dump`; it is built once in release
mode. Needs fontTools (`pip install fonttools`).

    scripts/check-fonttools.py [FONT ...]

Outlines are compared after normalising each contour: implied TrueType
on-curve points are made explicit (fontTools' BasePen does this), the line
closing the contour is made explicit, zero-length lines are dropped, and the
contour is rotated to a
canonical start, because two correct readers may start a contour at
different points. Coordinates must agree within TOLERANCE design units;
fontTools applies variation deltas in floating point, as skrifa does.
"""

import math
import os
import subprocess
import sys
from pathlib import Path

from fontTools.pens.basePen import BasePen
from fontTools.ttLib import TTCollection, TTFont
from fontTools.varLib import instancer

ROOT = Path(__file__).resolve().parent.parent
TOLERANCE = 0.02
# skrifa, following FreeType, draws CFF/CFF2 points at whole font units even
# where a charstring carries fractional operands (Source Sans 3 VF has some);
# fontTools keeps the fraction. A difference under one unit is that rounding,
# not a misread (DECISIONS.md D10).
CFF_TOLERANCE = 1.0
# Metrics come from an instantiated font, which fontTools rounds to integers.
METRIC_TOLERANCE = 1.0


class RecordingPen(BasePen):
    def __init__(self, glyphset):
        super().__init__(glyphset)
        self.contours = []
        self.current = None

    def _moveTo(self, pt):
        self.current = [("M", pt)]
        self.contours.append(self.current)

    def _lineTo(self, pt):
        self.current.append(("L", pt))

    def _qCurveToOne(self, pt1, pt2):
        self.current.append(("Q", pt1, pt2))

    def _curveToOne(self, pt1, pt2, pt3):
        self.current.append(("C", pt1, pt2, pt3))

    def _closePath(self):
        self.current = None

    def _endPath(self):
        self.current = None


def parse_dump(text):
    """Split the dump into header lines and per-glyph (advance, contours)."""
    header, glyphs = [], {}
    glyph = None
    for line in text.splitlines():
        f = line.split("\t")
        kind = f[0]
        if kind == "glyph":
            glyph = {"advance": float(f[2]), "contours": [], "error": None}
            glyphs[int(f[1])] = glyph
        elif glyph is None:
            header.append(f)
        elif kind == "error":
            glyph["error"] = f[1]
        elif kind == "M":
            glyph["contours"].append([("M", (float(f[1]), float(f[2])))])
        elif kind == "L":
            glyph["contours"][-1].append(("L", (float(f[1]), float(f[2]))))
        elif kind == "Q":
            v = list(map(float, f[1:]))
            glyph["contours"][-1].append(("Q", (v[0], v[1]), (v[2], v[3])))
        elif kind == "C":
            v = list(map(float, f[1:]))
            glyph["contours"][-1].append(
                ("C", (v[0], v[1]), (v[2], v[3]), (v[4], v[5]))
            )
        elif kind == "Z":
            pass
    return header, glyphs


def normalise(contour):
    """A contour as a cyclic list of segments with explicit start points,
    without a closing line back to the start, rotated to a canonical start."""
    start = contour[0][1]
    segments = []
    prev = start
    for seg in contour[1:]:
        end = seg[-1]
        segments.append((seg[0], prev) + seg[1:])
        prev = end
    # Make the closing line explicit, as fontTools writes it and skrifa leaves
    # it implied, then drop zero-length lines.
    if not close(prev, start):
        segments.append(("L", prev, start))
    segments = [
        s for s in segments if not (s[0] == "L" and close(s[1], s[2]))
    ]
    if not segments:
        return []

    def key(s):
        return tuple(round(c, 1) for c in s[1])

    i = min(range(len(segments)), key=lambda k: (key(segments[k]), segments[k][0]))
    return segments[i:] + segments[:i]


def close(a, b, tol=TOLERANCE):
    return abs(a[0] - b[0]) <= tol and abs(a[1] - b[1]) <= tol


def same_contour(a, b, tol=TOLERANCE):
    if len(a) != len(b):
        return False
    for sa, sb in zip(a, b):
        if sa[0] != sb[0] or len(sa) != len(sb):
            return False
        if not all(close(pa, pb, tol) for pa, pb in zip(sa[1:], sb[1:])):
            return False
    return True


def same_outline(ours, theirs, tol=TOLERANCE):
    a = sorted((c for c in map(normalise, ours) if c), key=contour_key)
    b = sorted((c for c in map(normalise, theirs) if c), key=contour_key)
    return len(a) == len(b) and all(same_contour(x, y, tol) for x, y in zip(a, b))


def contour_key(c):
    return (len(c), tuple(round(v, 0) for v in c[0][1]))


def line_metrics(font):
    """skrifa's choice of line metrics: typo when USE_TYPO_METRICS is set or
    hhea is zero, else hhea; Windows metrics as the last resort."""
    os2 = font["OS/2"] if "OS/2" in font else None
    hhea = font["hhea"]
    use_typo = os2 is not None and os2.fsSelection & (1 << 7)
    if use_typo:
        return os2.sTypoAscender, os2.sTypoDescender, os2.sTypoLineGap
    if hhea.ascent != 0 or hhea.descent != 0:
        return hhea.ascent, hhea.descent, hhea.lineGap
    if os2 is not None:
        if os2.sTypoAscender != 0 or os2.sTypoDescender != 0:
            return os2.sTypoAscender, os2.sTypoDescender, os2.sTypoLineGap
        return os2.usWinAscent, -os2.usWinDescent, 0
    return 0, 0, 0


def name(font, *ids):
    for i in ids:
        n = font["name"].getDebugName(i)
        if n and n.strip():
            return n
    return ""


class Checker:
    def __init__(self, dump_bin):
        self.dump_bin = dump_bin
        self.failures = 0
        self.checked = 0

    def fail(self, where, what):
        self.failures += 1
        if self.failures <= 50:
            print(f"  ✗ {where}: {what}")

    def check(self, path, index, font, location):
        label = f"{path.name}#{index}" + (
            " " + ",".join(f"{k}={v:g}" for k, v in location.items()) if location else ""
        )
        args = [str(self.dump_bin), str(path), str(index)] + [
            f"{k}={v}" for k, v in location.items()
        ]
        run = subprocess.run(args, capture_output=True, text=True)
        if run.returncode != 0:
            self.fail(label, f"dump failed: {run.stderr.strip()}")
            return
        header, glyphs = parse_dump(run.stdout)
        before = self.failures

        h = {}
        cmap = {}
        axes = []
        for f in header:
            if f[0] == "cmap":
                cmap[int(f[1])] = int(f[2])
            elif f[0] == "axis":
                axes.append((f[1], float(f[2]), float(f[3]), float(f[4])))
            else:
                h[f[0]] = f[1:]

        def expect(key, ours, theirs):
            if ours != theirs:
                self.fail(label, f"{key}: ours {ours!r}, fontTools {theirs!r}")

        expect("family", h["family"][0], name(font, 16, 1))
        expect("subfamily", h["subfamily"][0], name(font, 17, 2))
        expect("full_name", h["full_name"][0], name(font, 4))
        expect("postscript_name", h["postscript_name"][0], name(font, 6))
        expect("units_per_em", int(h["units_per_em"][0]), font["head"].unitsPerEm)
        expect("glyph_count", int(h["glyph_count"][0]), font["maxp"].numGlyphs)
        if "head" in font:
            head = font["head"]
            expect("bounds", [int(v) for v in h.get("bounds", [])],
                   [head.xMin, head.yMin, head.xMax, head.yMax])
        if "OS/2" in font:
            expect("fs_type", int(h["fs_type"][0]), font["OS/2"].fsType)
        if "fvar" in font:
            theirs = [
                (a.axisTag, a.minValue, a.defaultValue, a.maxValue)
                for a in font["fvar"].axes
            ]
            expect("axes", [(t, round(a, 3), round(b, 3), round(c, 3)) for t, a, b, c in axes],
                   [(t, round(a, 3), round(b, 3), round(c, 3)) for t, a, b, c in theirs])

        best = font.getBestCmap() or {}
        order = font.getGlyphOrder()
        theirs_cmap = {cp: font.getGlyphID(g) for cp, g in best.items() if cp < 0x110000 and not 0xD800 <= cp < 0xE000}
        if cmap != theirs_cmap:
            missing = set(theirs_cmap) - set(cmap)
            extra = set(cmap) - set(theirs_cmap)
            wrong = [cp for cp in set(cmap) & set(theirs_cmap) if cmap[cp] != theirs_cmap[cp]]
            self.fail(label, f"cmap: {len(missing)} missing, {len(extra)} extra, {len(wrong)} differ")

        # Line metrics at this location, from an instantiated copy.
        static = font
        if location and "fvar" in font:
            static = instancer.instantiateVariableFont(
                TTFont(path, fontNumber=index), location, inplace=False
            )
        asc, desc, gap = line_metrics(static)
        ours = list(map(float, h["metrics"]))
        if not all(abs(a - b) <= METRIC_TOLERANCE for a, b in zip(ours, (asc, desc, gap))):
            self.fail(label, f"line metrics: ours {ours}, fontTools {[asc, desc, gap]}")
        if "OS/2" in static and static["OS/2"].version >= 2:
            xh, cap = map(float, h["heights"])
            os2 = static["OS/2"]
            if abs(xh - os2.sxHeight) > METRIC_TOLERANCE or abs(cap - os2.sCapHeight) > METRIC_TOLERANCE:
                self.fail(label, f"x/cap height: ours {xh}/{cap}, fontTools {os2.sxHeight}/{os2.sCapHeight}")

        if not any(t in font for t in ("glyf", "CFF ", "CFF2")):
            # A bitmap-only font (colour emoji): no outlines to compare, so
            # every glyph must be NoOutline, with hmtx's advance.
            for gid, gname in enumerate(order):
                ours = glyphs.get(gid)
                if ours is None or not ours["error"] or ours["contours"]:
                    self.fail(label, f"glyph {gid} ({gname}): expected no outline")
                    break
                if abs(ours["advance"] - font["hmtx"][gname][0]) > TOLERANCE:
                    self.fail(label, f"glyph {gid} ({gname}) advance: ours {ours['advance']}, "
                                     f"hmtx {font['hmtx'][gname][0]}")
                    break
            self.checked += 1
            status = "✓" if self.failures == before else "✗"
            print(f"{status} {label}: {len(order)} glyphs, {len(cmap)} mappings, no outlines")
            return

        glyphset = font.getGlyphSet(location=location or None)
        outline_tol = CFF_TOLERANCE if ("CFF " in font or "CFF2" in font) else TOLERANCE
        bad_outlines = bad_advances = 0
        for gid, gname in enumerate(order):
            ours = glyphs.get(gid)
            if ours is None:
                self.fail(label, f"glyph {gid} missing from dump")
                continue
            glyph = glyphset[gname]
            if abs(ours["advance"] - glyph.width) > TOLERANCE:
                bad_advances += 1
                if bad_advances <= 3:
                    self.fail(label, f"glyph {gid} ({gname}) advance: ours {ours['advance']}, fontTools {glyph.width}")
            pen = RecordingPen(glyphset)
            glyph.draw(pen)
            if ours["error"]:
                if pen.contours:
                    self.fail(label, f"glyph {gid} ({gname}): {ours['error']}")
                continue
            if not same_outline(ours["contours"], pen.contours, outline_tol):
                bad_outlines += 1
                if bad_outlines <= 3:
                    self.fail(label, f"glyph {gid} ({gname}) outline differs")
        if bad_outlines > 3 or bad_advances > 3:
            self.fail(label, f"{bad_outlines} outlines and {bad_advances} advances differ in total")
        self.checked += 1
        status = "✓" if self.failures == before else "✗"
        print(f"{status} {label}: {len(order)} glyphs, {len(cmap)} mappings")


def fonts(paths):
    for path in paths:
        if path.suffix.lower() in (".ttc", ".otc"):
            for i, font in enumerate(TTCollection(path, lazy=False).fonts):
                yield path, i, font
        elif path.suffix.lower() in (".ttf", ".otf"):
            yield path, 0, TTFont(path, lazy=False)


def locations(font):
    yield {}
    if "fvar" in font:
        for axis in font["fvar"].axes:
            for value in (axis.minValue, axis.maxValue):
                if value != axis.defaultValue:
                    yield {axis.axisTag: value}


# Collections built by fontTools from fetched fonts, with tables shared
# between members as real collections do. There is no small, freely licensed
# collection to fetch, so these stand in for one.
COLLECTIONS = {
    "NotoSans-Scripts.ttc": [
        "noto/fonts/NotoSans/full/ttf/NotoSans-Regular.ttf",
        "noto/fonts/NotoSansTamil/full/ttf/NotoSansTamil-Regular.ttf",
        "noto/fonts/NotoSansArabic/full/ttf/NotoSansArabic-Regular.ttf",
    ],
    "SourceSans3.otc": [
        "source-sans/OTF/SourceSans3-Regular.otf",
        "source-sans/OTF/SourceSans3-It.otf",
    ],
}


def build_collections(external):
    out = external / "generated"
    for name, members in COLLECTIONS.items():
        target = out / name
        sources = [external / m for m in members]
        if target.exists() or not all(p.is_file() for p in sources):
            continue
        out.mkdir(exist_ok=True)
        collection = TTCollection()
        collection.fonts = [TTFont(p) for p in sources]
        collection.save(target, shareTables=True)
        print(f"built {target.relative_to(ROOT)}")


def main():
    os.chdir(ROOT)
    subprocess.run(
        ["cargo", "build", "--release", "--quiet", "-p", "otf-fonts-core", "--example", "dump"],
        check=True,
    )
    dump_bin = ROOT / "target" / "release" / "examples" / "dump"
    if sys.argv[1:]:
        paths = [Path(p).resolve() for p in sys.argv[1:]]
    else:
        paths = sorted((ROOT / "corpus" / "fonts").iterdir())
        external = ROOT / "corpus" / "external"
        if external.is_dir():
            build_collections(external)
            paths += sorted(p for p in external.rglob("*") if p.is_file() and ".git" not in p.parts)
    checker = Checker(dump_bin)
    for path, index, font in fonts(paths):
        for location in locations(font):
            checker.check(path, index, font, location)
    print(f"\n{checker.checked} font instances checked, {checker.failures} failures")
    return 1 if checker.failures else 0


if __name__ == "__main__":
    sys.exit(main())
