#!/usr/bin/env python3
"""Compare otf-fonts-shape with HarfBuzz.

Every case is shaped by the `shape` example and by HarfBuzz (through
uharfbuzz), and the glyph IDs, clusters, advances and offsets must be
identical: both work in integer design units here.

- `single` cases shape the whole text as one run with one font
  (`Shaper::shape`); HarfBuzz guesses direction and script the same way.
- `mixed` cases go through `shape_text`, which itemizes by bidi level, script
  and font. Each resulting run is shaped by HarfBuzz from the same substring,
  with the same font, direction and script and the surrounding text as
  context, so the check covers itemization's choices and context handling.
  Expected runs (font per range) are checked too.

It is the F2 acceptance check (docs/00-proposal.md §8). Fonts come from
corpus/fonts and corpus/external (`tsr corpus:fetch`); a case whose fonts are
not fetched is skipped and reported. Needs uharfbuzz (`pip install uharfbuzz`).

    scripts/check-harfbuzz.py
"""

import os
import subprocess
import sys
from pathlib import Path

import uharfbuzz as hb

ROOT = Path(__file__).resolve().parent.parent
EXT = "corpus/external"
NOTO = f"{EXT}/noto/fonts"

LATIN = f"{NOTO}/NotoSans/full/ttf/NotoSans-Regular.ttf"
LATIN_VF = f"{NOTO}/NotoSans/unhinted/variable-ttf/NotoSans[wdth,wght].ttf"
TAMIL = "corpus/fonts/NotoSansTamil-Regular.ttf"
ARABIC = "corpus/fonts/NotoSansArabic-Regular.ttf"
HEBREW = "corpus/fonts/NotoSansHebrew-Regular.ttf"
DEVA = f"{NOTO}/NotoSansDevanagari/full/ttf/NotoSansDevanagari-Regular.ttf"
THAI = f"{NOTO}/NotoSansThai/full/ttf/NotoSansThai-Regular.ttf"
CJK = f"{EXT}/noto-cjk/Sans/SubsetOTF/JP/NotoSansJP-Regular.otf"
CFF = f"{EXT}/source-sans/OTF/SourceSans3-Regular.otf"
LONG_CONTEXT = "corpus/fonts/LongContext-Test.ttf"
CANTARELL = "corpus/fonts/Cantarell-VF.otf"
BUNDLED = "crates/otf-fonts-bundled/fonts"
BUNDLED_SANS = f"{BUNDLED}/NotoSans-Regular.ttf"
BUNDLED_SYMBOLS = [f"{BUNDLED}/NotoSans{n}-Subset.ttf" for n in ("Symbols2", "Math", "Symbols")]

# (name, mode, fonts, text, options)
CASES = [
    ("latin kerning and ligatures", "single", [LATIN], "office affluent AVATAR To. Wavy ffi", {}),
    ("latin, CFF", "single", [CFF], "office affluent AVATAR Typography", {}),
    ("latin, CFF2 variable", "single", [CANTARELL], "Affinity of fjords, Ta Te", {}),
    ("latin, variable TrueType", "single", [LATIN_VF], "Variable fonts: Typography", {}),
    ("latin, liga off", "single", [LATIN], "office affluent", {"features": {"liga": 0}}),
    ("latin, small caps", "single", [CFF], "Small Caps 123", {"features": {"smcp": 1}}),
    ("tamil conjuncts and vowel signs", "single", [TAMIL], "வணக்கம் உலகம் ஸ்ரீ க்ஷ கொ கோ கௌ தமிழ்நாடு", {}),
    ("devanagari reph and conjuncts", "single", [DEVA], "नमस्ते दुनिया क्षत्रिय र्क द्ध श्री हिन्दी", {}),
    ("arabic joining and lam-alef", "single", [ARABIC], "مرحبا بالعالم لا إله السلام عليكم", {}),
    ("arabic digits", "single", [ARABIC], "١٢٣ ٤٥٦", {}),
    ("hebrew with points", "single", [HEBREW], "שָׁלוֹם עוֹלָם בְּרֵאשִׁית", {}),
    ("thai", "single", [THAI], "สวัสดีชาวโลก ที่นี่ น้ำ", {}),
    ("japanese", "single", [CJK], "日本語のテキスト、かな漢字。ｶﾀｶﾅ", {}),
    ("a rule over 24 letters", "single", [LONG_CONTEXT], f"a{'b' * 24} {'b' * 24}a xa{'b' * 24} a{'b' * 23}", {}),
    ("serbian locl", "single", [LATIN], "бгдпт", {"lang": "sr"}),
    (
        "devanagari in the bundled Noto Sans",
        "single",
        [BUNDLED_SANS],
        "हिन्दी भाषा में क्षत्रिय श्री द्वार, मराठी: महाराष्ट्र, नेपाली: काठमाडौं ॐ ₹१२३",
        {},
    ),
    (
        "mixed: the bundled fallback, with symbols",
        "mixed",
        [BUNDLED_SANS, *BUNDLED_SYMBOLS],
        "Paid ₹1,250 ✓ — due ≤ 30 days → ⚠ ① ★ ⌘K ☐ ● नमस्ते",
        {},
    ),
    (
        "mixed: latin, tamil, arabic",
        "mixed",
        [LATIN, TAMIL, ARABIC],
        "Invoice 1042 — வணக்கம் — مرحبا بالعالم!",
        {"expect": [(0, "Invoice 1042 — "), (1, "வணக்கம் — "), (2, "مرحبا بالعالم"), (0, "!")]},
    ),
    (
        "mixed: hebrew paragraph with latin and digits",
        "mixed",
        [HEBREW, LATIN],
        "שלום world 123 עולם",
        {},
    ),
    (
        "mixed: arabic base direction with english",
        "mixed",
        [ARABIC, LATIN],
        "قال: hello world. شكرا",
        {"rtl": True},
    ),
    (
        "mixed: devanagari, thai and japanese fallback",
        "mixed",
        [LATIN, DEVA, THAI, CJK],
        "Hi नमस्ते สวัสดี こんにちは",
        {},
    ),
]


def font_path(rel):
    return ROOT / rel


def run_ours(binary, mode, fonts, text, options):
    args = [str(binary)]
    if mode == "single":
        args.append("--single")
    if options.get("rtl"):
        args.append("--rtl")
    if "lang" in options:
        args += ["--lang", options["lang"]]
    for tag, value in options.get("features", {}).items():
        args += ["--feature", f"{tag}={value}"]
    args += [str(font_path(f)) for f in fonts] + ["--", text]
    out = subprocess.run(args, capture_output=True, text=True)
    if out.returncode != 0:
        raise RuntimeError(out.stderr.strip())
    runs, missing = [], []
    for line in out.stdout.splitlines():
        f = line.split("\t")
        if f[0] == "run":
            runs.append(
                {
                    "font": int(f[1]),
                    "range": (int(f[2]), int(f[3])),
                    "level": None if f[4] == "-" else int(f[4]),
                    "script": None if f[5] == "-" else f[5],
                    "glyphs": [],
                }
            )
        elif f[0] == "missing":
            missing.append((int(f[1]), int(f[2])))
        else:
            runs[-1]["glyphs"].append(tuple(int(float(v)) for v in f))
    return runs, missing


_faces = {}


def hb_font(rel):
    if rel not in _faces:
        blob = hb.Blob.from_file_path(str(font_path(rel)))
        _faces[rel] = hb.Font(hb.Face(blob))
    return _faces[rel]


def run_hb(rel, data, start, end, direction, script, options):
    buf = hb.Buffer()
    buf.add_utf8(data, start, end - start)
    if direction:
        buf.direction = direction
    if script:
        buf.script = script
    if "lang" in options:
        buf.language = options["lang"]
    buf.guess_segment_properties()
    hb.shape(hb_font(rel), buf, options.get("features", {}))
    return [
        (i.codepoint, i.cluster, p.x_advance, p.y_advance, p.x_offset, p.y_offset)
        for i, p in zip(buf.glyph_infos, buf.glyph_positions)
    ]


def main():
    os.chdir(ROOT)
    subprocess.run(
        ["cargo", "build", "--release", "--quiet", "-p", "otf-fonts-shape", "--example", "shape"],
        check=True,
    )
    binary = ROOT / "target" / "release" / "examples" / "shape"
    failures = skipped = checked = 0
    for name, mode, fonts, text, options in CASES:
        absent = [f for f in fonts if not font_path(f).is_file()]
        if absent:
            print(f"- {name}: skipped, not fetched: {', '.join(absent)}")
            skipped += 1
            continue
        data = text.encode("utf-8")
        problems = []
        try:
            runs, missing = run_ours(binary, mode, fonts, text, options)
        except RuntimeError as e:
            problems.append(f"shape failed: {e}")
            runs, missing = [], []
        for run in runs:
            start, end = run["range"]
            if mode == "single":
                direction = "rtl" if options.get("rtl") else None
                script = None
            else:
                direction = "rtl" if run["level"] % 2 else "ltr"
                script = run["script"]
            theirs = run_hb(fonts[run["font"]], data, start, end, direction, script, options)
            if run["glyphs"] != theirs:
                problems.append(
                    f"run {data[start:end].decode()!r} (font {run['font']}):\n"
                    f"      ours     {run['glyphs'][:8]}\n      HarfBuzz {theirs[:8]}"
                )
        if "expect" in options:
            got = [(r["font"], data[r["range"][0]:r["range"][1]].decode()) for r in runs]
            if got != options["expect"]:
                problems.append(f"runs: got {got}, expected {options['expect']}")
        if missing:
            problems.append(f"missing clusters {missing}")
        checked += 1
        glyphs = sum(len(r["glyphs"]) for r in runs)
        if problems:
            failures += 1
            print(f"✗ {name}")
            for p in problems:
                print(f"    {p}")
        else:
            print(f"✓ {name}: {len(runs)} run(s), {glyphs} glyphs")
    print(f"\n{checked} cases checked, {failures} failed, {skipped} skipped")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
