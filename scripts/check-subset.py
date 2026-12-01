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
  same new IDs.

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
    print(f"\n{checker.checked} subsets checked, {checker.failures} failures")
    return 1 if checker.failures else 0


if __name__ == "__main__":
    sys.exit(main())
