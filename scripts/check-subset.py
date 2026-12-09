#!/usr/bin/env python3
"""Check otf-fonts-subset against the OpenType Sanitizer, fontTools and
HarfBuzz's hb-subset. It is the F4 acceptance check (docs/00-proposal.md §8).

For every font in corpus/fonts and corpus/external (and every font in each
collection), several glyph selections are subset with several options by
`cargo run --example subset`, and each result must:

- pass the OpenType Sanitizer (OTS), when the original does;
- load in fontTools with every table decompiled;
- draw every kept glyph exactly as the original draws it, at the default
  location and at each axis's minimum and maximum;
- keep each glyph's advance, and report it in `widths`;
- map every kept character to the new ID of its original glyph;
- give each requested glyph its character as `to_unicode` text;
- keep exactly the glyphs hb-subset keeps for the same request, with the
  same new IDs;
- report the subset's `head` bounding box, and, for a CID-keyed CFF font,
  each glyph's CID as its `charset` has it.

A font with no outlines (bitmap-only colour emoji) must be refused with
`Error::NoOutlines`'s message. A variable font the instancer refuses by design (variable `COLR`, D27)
must be refused with that reason, at every location. Every other variable
font is pinned (`--instance`) at each axis's extremes
and at one position inside the design space, and the static font must pass
OTS and match fontTools' instancer run on the same subset: every outline
(collinear points merged: fontTools' charstring specializer joins
consecutive lines), every advance, side bearing and `widths` entry, and the
`head`, `hhea`, `OS/2` and `post` values instancing changes. For CFF2
fonts, `hhea`'s side bearing extents are left out: fontTools keeps the
default instance's side bearings there, we use the instance's outlines.

Needs fontTools, uharfbuzz and opentype-sanitizer
(`pip install fonttools uharfbuzz opentype-sanitizer`).

    scripts/check-subset.py [FONT ...]
"""

import importlib.util
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

import ots
import uharfbuzz as hb
from fontTools.ttLib import TTCollection, TTFont
from fontTools.varLib import instancer

ROOT = Path(__file__).resolve().parent.parent

# Outline comparison and font discovery are shared with the F1 check.
_spec = importlib.util.spec_from_file_location("check_fonttools", ROOT / "scripts" / "check-fonttools.py")
ft = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(ft)

# Tables dropped when layout is not kept, besides hb-subset's defaults; the
# same list as otf_fonts_subset::subset.
LAYOUT_TABLES = ["GSUB", "GPOS", "GDEF", "BASE", "MATH", "JSTF"]

SAMPLE_TEXT = (
    "The quick brown fox jumps over the lazy dog 0123456789 ÀÉÎõüçñ ﬁ “—” "
    "வணக்கம் नमस्ते مرحبا שלום สวัสดี こんにちは日本語"
)


def selections(font):
    """(name, glyph ids) pairs to subset."""
    order = font.getGlyphOrder()
    cmap = font.getBestCmap() or {}
    gid = {name: i for i, name in enumerate(order)}
    text = sorted({gid[cmap[ord(c)]] for c in SAMPLE_TEXT if ord(c) in cmap})
    yield "text", text
    # Every 7th glyph and .notdef: reaches composites, accents and glyphs
    # with no character.
    step = max(1, len(order) // 300) * 7
    yield "every-7th", [0] + list(range(1, len(order), step))


def option_sets(font):
    yield []
    yield ["--no-hinting"]
    yield ["--retain-gids"]
    yield ["--layout"]
    if "CFF " in font or "CFF2" in font:
        yield ["--desubroutinize"]


def instance_locations(font):
    """Where to pin a variable font: each axis's extremes, then every axis
    at once a little way from its default."""
    if "fvar" not in font:
        return
    axes = font["fvar"].axes
    for axis in axes:
        for value in (axis.minValue, axis.maxValue):
            if value != axis.defaultValue:
                yield {axis.axisTag: value}
    inside = {}
    for axis in axes:
        end = axis.maxValue if axis.maxValue > axis.defaultValue else axis.minValue
        inside[axis.axisTag] = round(axis.defaultValue + (end - axis.defaultValue) * 0.37, 2)
    yield inside


NO_OUTLINES = "the font has no glyph outlines to subset"


def has_outlines(font):
    return any(tag in font for tag in ("glyf", "CFF ", "CFF2"))


def documented_refusal(font):
    """The error the instancer gives this font by design (D27), if any: it
    does not instance variable `COLR` data."""
    if "COLR" in font and getattr(font["COLR"], "version", 0) >= 1:
        table = font["COLR"].table
        if getattr(table, "VarStore", None) is not None:
            return "variable color glyphs (COLR) are not supported"
    return None


def merge_collinear(contours):
    """Contours with each line point that lies on the straight run from the
    point before it to the line point after it removed."""
    def between(a, b, c):
        cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        dot = (b[0] - a[0]) * (c[0] - b[0]) + (b[1] - a[1]) * (c[1] - b[1])
        return abs(cross) < 1e-6 and dot >= 0
    out = []
    for contour in contours:
        merged = [contour[0]]
        for i, seg in enumerate(contour[1:], 1):
            nxt = contour[i + 1] if i + 1 < len(contour) else None
            if (seg[0] == "L" and nxt is not None and nxt[0] == "L"
                    and between(merged[-1][-1], seg[1], nxt[1])):
                continue
            merged.append(seg)
        out.append(merged)
    return out


# Fields instancing changes, compared with fontTools' instancer.
INSTANCE_FIELDS = {
    "head": ["xMin", "yMin", "xMax", "yMax"],
    "hhea": ["ascent", "descent", "lineGap", "advanceWidthMax", "caretSlopeRise",
             "caretSlopeRun", "caretOffset"],
    "OS/2": ["xAvgCharWidth", "usWeightClass", "usWidthClass", "sTypoAscender",
             "sTypoDescender", "sTypoLineGap", "usWinAscent", "usWinDescent",
             "sxHeight", "sCapHeight", "yStrikeoutSize", "yStrikeoutPosition",
             "ySubscriptYOffset", "ySuperscriptYOffset"],
    "post": ["underlinePosition", "underlineThickness", "italicAngle"],
}
GLYF_HHEA_FIELDS = ["minLeftSideBearing", "minRightSideBearing", "xMaxExtent"]


class Checker:
    def __init__(self, subset_bin, work):
        self.bin = subset_bin
        self.work = work
        self.failures = 0
        self.checked = 0
        self.ots_cache = {}

    def fail(self, where, what):
        self.failures += 1
        if self.failures <= 60:
            print(f"  ✗ {where}: {what}")

    def ots_ok(self, path):
        out = self.work / "ots.out"
        result = ots.sanitize(str(path), str(out), capture_output=True)
        return result.returncode == 0, (result.stderr or b"").decode(errors="replace").strip()

    def original_passes_ots(self, path, index, font):
        key = (path, index)
        if key not in self.ots_cache:
            single = self.work / f"orig-{index}{path.suffix if path.suffix in ('.ttf', '.otf') else '.font'}"
            font.save(single)
            self.ots_cache[key] = self.ots_ok(single)[0]
        return self.ots_cache[key]

    def check(self, path, index, font, name, gids, options):
        label = f"{path.name}#{index} {name} {' '.join(options) or 'default'}"
        before = self.failures
        out = self.work / "subset.font"
        run = subprocess.run(
            [str(self.bin), str(path), str(out), "--index", str(index),
             "--gids", ",".join(map(str, gids)), *options],
            capture_output=True, text=True,
        )
        if not has_outlines(font):
            # A bitmap-only font (colour emoji) is refused: Error::NoOutlines.
            self.checked += 1
            if run.returncode == 0 or NO_OUTLINES not in run.stderr:
                self.fail(label, f"expected the refusal {NO_OUTLINES!r}, got: "
                                 f"{run.stderr.strip() or 'a subset'}")
            else:
                print(f"  ✓ {label}: refused as documented ({NO_OUTLINES})")
            return
        if run.returncode != 0:
            self.fail(label, f"subset failed: {run.stderr.strip()}")
            return
        info = json.loads(run.stdout)
        glyph_map = {old: new for old, new in info["glyph_map"]}
        self.checked += 1

        # OTS.
        ok, why = self.ots_ok(out)
        if not ok and self.original_passes_ots(path, index, font):
            self.fail(label, f"OTS rejects the subset: {why}")

        # fontTools reads every table.
        try:
            sub = TTFont(out, lazy=False)
            for tag in sub.keys():
                sub[tag]
        except Exception as e:  # noqa: BLE001 — any failure is a finding
            self.fail(label, f"fontTools cannot read it: {e!r}")
            return

        order = font.getGlyphOrder()
        sub_order = sub.getGlyphOrder()
        requested = set(gids)
        if not requested <= set(glyph_map):
            self.fail(label, f"requested glyphs missing from the map: {sorted(requested - set(glyph_map))[:10]}")
        if "--retain-gids" in options and any(o != n for o, n in glyph_map.items()):
            self.fail(label, "retain-gids moved a glyph")
        if len(info["widths"]) != len(sub_order):
            self.fail(label, f"{len(info['widths'])} widths for {len(sub_order)} glyphs")

        # Outlines and advances, at the default and the axis extremes.
        for location in ft.locations(font):
            theirs_set = font.getGlyphSet(location=location or None)
            ours_set = sub.getGlyphSet(location=location or None)
            for old, new in glyph_map.items():
                if old == 0 and 0 not in requested:
                    continue  # .notdef keeps its outline only when asked for
                want = ft.RecordingPen(theirs_set)
                theirs_set[order[old]].draw(want)
                got = ft.RecordingPen(ours_set)
                ours_set[sub_order[new]].draw(got)
                if not ft.same_outline(got.contours, want.contours):
                    self.fail(label, f"glyph {old}→{new} outline differs at {location or 'default'}")
                    break
        orig_hmtx, sub_hmtx = font["hmtx"], sub["hmtx"]
        for old, new in glyph_map.items():
            adv = orig_hmtx[order[old]][0]
            if sub_hmtx[sub_order[new]][0] != adv:
                self.fail(label, f"glyph {old}→{new} advance {sub_hmtx[sub_order[new]][0]} ≠ {adv}")
            if abs(info["widths"][new] - adv) > 0.01:
                self.fail(label, f"widths[{new}] = {info['widths'][new]} ≠ {adv}")

        # cmap and to_unicode.
        gid = {n: i for i, n in enumerate(order)}
        sub_gid = {n: i for i, n in enumerate(sub_order)}
        orig_cmap = font.getBestCmap() or {}
        sub_cmap = sub.getBestCmap() or {}
        first_char = {}
        for cp, gname in sorted(orig_cmap.items()):
            old = gid[gname]
            if old in requested:
                first_char.setdefault(old, cp)
                if sub_gid.get(sub_cmap.get(cp)) != glyph_map[old]:
                    self.fail(label, f"U+{cp:04X} does not map to {glyph_map[old]}")
                    break
        to_unicode = {int(k): v for k, v in info["to_unicode"].items()}
        want_text = {glyph_map[o]: chr(cp) for o, cp in first_char.items()}
        if to_unicode != want_text:
            diff = {k: (to_unicode.get(k), want_text.get(k)) for k in set(to_unicode) | set(want_text)
                    if to_unicode.get(k) != want_text.get(k)}
            self.fail(label, f"to_unicode differs (ours, want): {dict(list(diff.items())[:5])}")

        # CIDs, from the subset's charset as fontTools names its glyphs.
        cff = sub["CFF "].cff.topDictIndex[0] if "CFF " in sub else None
        if cff is not None and hasattr(cff, "ROS"):
            want_cids = [0 if n == ".notdef" else int(n[3:]) for n in sub_order]
            if info["cids"] != want_cids:
                self.fail(label, f"cids differ from the charset: {str(info['cids'])[:80]}")
        elif info["cids"] is not None:
            self.fail(label, "cids reported for a font that is not CID-keyed")
        head = sub["head"]
        if info["bounds"] != [head.xMin, head.yMin, head.xMax, head.yMax]:
            self.fail(label, f"bounds {info['bounds']} ≠ head {[head.xMin, head.yMin, head.xMax, head.yMax]}")

        # hb-subset keeps the same glyphs with the same new IDs.
        unicodes = [cp for cp, gname in orig_cmap.items() if gid[gname] in requested]
        hb_map = self.hb_plan(path, index, gids, unicodes, options)
        if hb_map is not None and hb_map != glyph_map:
            only_ours = sorted(set(glyph_map.items()) - set(hb_map.items()))[:5]
            only_hb = sorted(set(hb_map.items()) - set(glyph_map.items()))[:5]
            self.fail(label, f"glyph map differs from hb-subset: ours {only_ours} hb {only_hb}")

        status = "✓" if self.failures == before else "✗"
        print(f"{status} {label}: {len(gids)} asked, {len(glyph_map)} kept, "
              f"{os.path.getsize(out)} bytes")

    def run(self, path, index, gids, options, out):
        run = subprocess.run(
            [str(self.bin), str(path), str(out), "--index", str(index),
             "--gids", ",".join(map(str, gids)), *options],
            capture_output=True, text=True,
        )
        return run, (json.loads(run.stdout) if run.returncode == 0 else None)

    def check_instance(self, path, index, font, name, gids, options, location):
        spec = ",".join(f"{k}={v:g}" for k, v in location.items())
        label = f"{path.name}#{index} {name} {' '.join(options) or 'default'} @{spec}"
        before = self.failures
        plain_path, inst_path = self.work / "plain.font", self.work / "instance.font"
        _, plain = self.run(path, index, gids, options, plain_path)
        run, info = self.run(path, index, gids, [*options, "--instance", spec], inst_path)
        refusal = documented_refusal(font)
        if refusal is not None:
            # The instancer must refuse, with that reason, not produce a font.
            self.checked += 1
            if info is not None or refusal not in run.stderr:
                self.fail(label, f"expected the refusal {refusal!r}, got: "
                                 f"{run.stderr.strip() or 'an instance'}")
            else:
                print(f"  ✓ {label}: refused as documented ({refusal})")
            return
        if plain is None or info is None:
            self.fail(label, f"subset failed: {run.stderr.strip()}")
            return
        self.checked += 1
        if info["glyph_map"] != plain["glyph_map"]:
            self.fail(label, "instancing changed the glyph map")
        ok, why = self.ots_ok(inst_path)
        if not ok:
            self.fail(label, f"OTS rejects the instance: {why}")

        # fontTools pins every axis; ours fills the axes left out with their
        # defaults, so give it all of them.
        reference = TTFont(plain_path)
        full = {a.axisTag: location.get(a.axisTag, a.defaultValue) for a in reference["fvar"].axes}
        reference = instancer.instantiateVariableFont(reference, full)
        reference.save(self.work / "reference.font")
        ref = TTFont(self.work / "reference.font")
        ours = TTFont(inst_path)
        if "fvar" in ours or "gvar" in ours or "CFF2" in ours:
            self.fail(label, "the instance still has variation tables")
        ref_order, our_order = ref.getGlyphOrder(), ours.getGlyphOrder()
        if len(ref_order) != len(our_order):
            self.fail(label, f"{len(our_order)} glyphs, fontTools {len(ref_order)}")
            return
        ref_set, our_set = ref.getGlyphSet(), ours.getGlyphSet()
        glyf = "glyf" in ref
        kept = {new for _, new in info["glyph_map"]}
        bad = 0
        for gid, (rn, on) in enumerate(zip(ref_order, our_order)):
            want = ft.RecordingPen(ref_set)
            ref_set[rn].draw(want)
            got = ft.RecordingPen(our_set)
            our_set[on].draw(got)
            if not ft.same_outline(merge_collinear(got.contours), merge_collinear(want.contours), 0.001):
                bad += 1
                if bad <= 3:
                    self.fail(label, f"glyph {gid} outline differs from fontTools'")
            (ra, rl), (oa, ol) = ref["hmtx"][rn], ours["hmtx"][on]
            # widths are 0 for the empty slots retain-gids leaves.
            if ra != oa or info["widths"][gid] != (ra if gid in kept else 0):
                self.fail(label, f"glyph {gid} advance {oa} (widths {info['widths'][gid]}), fontTools {ra}")
            elif glyf and rl != ol:
                self.fail(label, f"glyph {gid} side bearing {ol}, fontTools {rl}")
        if bad > 3:
            self.fail(label, f"{bad} outlines differ in total")
        for table, fields in INSTANCE_FIELDS.items():
            if glyf and table == "hhea":
                fields = fields + GLYF_HHEA_FIELDS
            for field in fields:
                if table in ref and getattr(ref[table], field) != getattr(ours[table], field):
                    self.fail(label, f"{table}.{field} {getattr(ours[table], field)}, "
                                     f"fontTools {getattr(ref[table], field)}")
        if info["bounds"] != [ours["head"].xMin, ours["head"].yMin, ours["head"].xMax, ours["head"].yMax]:
            self.fail(label, "bounds do not match the instance's head")
        status = "✓" if self.failures == before else "✗"
        print(f"{status} {label}: {len(ref_order)} glyphs, {os.path.getsize(inst_path)} bytes")

    def hb_plan(self, path, index, gids, unicodes, options):
        blob = hb.Blob.from_file_path(str(path))
        face = hb.Face(blob, index)
        inp = hb.SubsetInput()
        for g in gids:
            inp.glyph_set.add(g)
        for u in unicodes:
            inp.unicode_set.add(u)
        flags = hb.SubsetFlags.DEFAULT
        if "--no-hinting" in options:
            flags |= hb.SubsetFlags.NO_HINTING
        if "--retain-gids" in options:
            flags |= hb.SubsetFlags.RETAIN_GIDS
        if "--desubroutinize" in options:
            flags |= hb.SubsetFlags.DESUBROUTINIZE
        if 0 in gids:
            flags |= hb.SubsetFlags.NOTDEF_OUTLINE
        if "--layout" not in options:
            flags |= hb.SubsetFlags.NO_LAYOUT_CLOSURE | hb.SubsetFlags.NO_BIDI_CLOSURE
            for tag in LAYOUT_TABLES:
                inp.drop_table_tag_set.add(int.from_bytes(tag.encode(), "big"))
        inp.flags = flags
        plan = hb.SubsetPlan(face, inp)
        return dict(plan.old_to_new_glyph_mapping)


def main():
    os.chdir(ROOT)
    subprocess.run(
        ["cargo", "build", "--release", "--quiet", "-p", "otf-fonts-subset", "--example", "subset"],
        check=True,
    )
    subset_bin = ROOT / "target" / "release" / "examples" / "subset"
    if sys.argv[1:]:
        paths = [Path(p).resolve() for p in sys.argv[1:]]
    else:
        paths = sorted(p for p in (ROOT / "corpus" / "fonts").iterdir())
        external = ROOT / "corpus" / "external"
        if external.is_dir():
            ft.build_collections(external)
            paths += sorted(p for p in external.rglob("*") if p.is_file() and ".git" not in p.parts)
    with tempfile.TemporaryDirectory() as work:
        checker = Checker(subset_bin, Path(work))
        for path, index, font in ft.fonts(paths):
            for name, gids in selections(font):
                for options in option_sets(font):
                    checker.check(path, index, font, name, gids, options)
                for location in instance_locations(font):
                    for options in ([], ["--retain-gids"]):
                        checker.check_instance(path, index, font, name, gids, options, location)
    print(f"\n{checker.checked} subsets checked, {checker.failures} failures")
    return 1 if checker.failures else 0


if __name__ == "__main__":
    sys.exit(main())
