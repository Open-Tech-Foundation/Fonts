#!/usr/bin/env python3
"""Check otf-fonts-woff against fontTools' decompression. It is the F6
acceptance check (docs/00-proposal.md §8): WOFF and WOFF2 from the corpus
must decode byte-identical to `fonttools ttLib.woff2 decompress`.

The corpus is:

- every .woff and .woff2 file in corpus/external (Adobe's Source Sans 3
  and Source Serif 4 releases: CFF, TrueType and variable fonts, made by
  their own tools);
- every font in corpus/fonts and corpus/external (each font of a
  collection too), encoded by fontTools as WOFF, and as WOFF2 with each
  set of transforms: none, glyf/loca (the default), glyf/loca and hmtx,
  and hmtx alone.

Each file is decoded by `cargo run --example decode` and by fontTools; the
outputs must be equal byte for byte. Where they differ, the first
differing table is reported.

Needs fontTools and brotli (`pip install fonttools brotli`).

    scripts/check-woff.py [FILE ...]
"""

import io
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from fontTools.ttLib import TTCollection, TTFont, woff2

ROOT = Path(__file__).resolve().parent.parent

# WOFF2 transform sets: fontTools' `transform_tables`.
TRANSFORMS = {
    "none": set(),
    "glyf": {"glyf", "loca"},
    "glyf-hmtx": {"glyf", "loca", "hmtx"},
    "hmtx": {"hmtx"},
}


def corpus_web_fonts():
    for path in sorted((ROOT / "corpus" / "external").rglob("*")):
        if path.suffix.lower() in (".woff", ".woff2") and ".git" not in path.parts:
            yield path


def corpus_fonts():
    for base in ("corpus/fonts", "corpus/external"):
        for path in sorted((ROOT / base).rglob("*")):
            if ".git" in path.parts:
                continue
            if path.suffix.lower() in (".ttf", ".otf"):
                yield path, None
            elif path.suffix.lower() in (".ttc", ".otc"):
                for i in range(len(TTCollection(path).fonts)):
                    yield path, i


def encode(path, index, work):
    """Encode one font as WOFF and as WOFF2 with each transform set."""
    font = TTFont(path, fontNumber=index if index is not None else -1)
    stem = path.stem + (f"-{index}" if index is not None else "")
    out = []
    target = work / f"{stem}.woff"
    font.flavor = "woff"
    font.save(target, reorderTables=False)
    out.append(target)
    is_ttf = "glyf" in font
    for name, tables in TRANSFORMS.items():
        if not is_ttf and name != "none" and name != "hmtx":
            continue
        font = TTFont(path, fontNumber=index if index is not None else -1)
        font.flavor = "woff2"
        font.flavorData = woff2.WOFF2FlavorData(transformedTables=tables)
        target = work / f"{stem}.{name}.woff2"
        try:
            font.save(target, reorderTables=False)
        except Exception as e:  # noqa: BLE001 - an encoder limit, not ours
            print(f"skip {target.name}: fontTools cannot encode it ({e})")
            continue
        out.append(target)
    return out


def fonttools_decode(path):
    buf = io.BytesIO()
    font = TTFont(path, recalcBBoxes=False, recalcTimestamp=False)
    font.flavor = None
    font.flavorData = None
    font.save(buf, reorderTables=True)
    return buf.getvalue()


def tables(data):
    """Table tag -> bytes of a decoded font."""
    font = TTFont(io.BytesIO(data), lazy=True)
    return {tag: font.reader[tag] for tag in font.reader.keys()}


def first_difference(want, got):
    try:
        a, b = tables(want), tables(got)
    except Exception as e:  # noqa: BLE001
        return f"our output does not load in fontTools: {e}"
    if sorted(a) != sorted(b):
        return f"tables differ: {sorted(a)} vs {sorted(b)}"
    for tag in sorted(a):
        if a[tag] != b[tag]:
            x, y = a[tag], b[tag]
            at = next((i for i in range(min(len(x), len(y))) if x[i] != y[i]), min(len(x), len(y)))
            return f"table {tag}: {len(x)} vs {len(y)} bytes, first difference at {at}"
    return "same tables, different file layout"


def main():
    if len(sys.argv) > 1:
        inputs = [Path(p).resolve() for p in sys.argv[1:]]
        work_inputs = []
    else:
        inputs = list(corpus_web_fonts())
        work_inputs = list(corpus_fonts())
    if not inputs and not work_inputs:
        print("no corpus: run scripts/fetch-corpus.sh")
        return 1

    subprocess.run(
        ["cargo", "build", "-q", "--release", "-p", "otf-fonts-woff", "--example", "decode"],
        cwd=ROOT,
        check=True,
    )
    decoder = ROOT / "target" / "release" / "examples" / "decode"

    with tempfile.TemporaryDirectory(prefix="check-woff-") as tmp:
        work = Path(tmp)
        for path, index in work_inputs:
            inputs.extend(encode(path, index, work))

        pairs = [(p, work / f"out-{i}.ttf") for i, p in enumerate(inputs)]
        args = [str(x) for pair in pairs for x in pair]
        result = subprocess.run([decoder, *args], capture_output=True, text=True)
        status = {}
        for line in result.stdout.splitlines():
            word, _, rest = line.partition(" ")
            name, _, why = rest.partition(": ")
            status[name] = (word, why)

        failures = 0
        counts = {".woff": 0, ".woff2": 0}
        for path, out in pairs:
            rel = os.path.relpath(path, ROOT) if path.is_relative_to(ROOT) else path.name
            try:
                want = fonttools_decode(path)
            except Exception as e:  # noqa: BLE001
                want, why = None, str(e)
            word, our_why = status.get(str(path), ("missing", "no output line"))
            if want is None:
                if word == "ok":
                    print(f"FAIL {rel}: fontTools refuses it ({why}) but we decoded it")
                    failures += 1
                else:
                    print(f"both refuse {rel}")
                continue
            if word != "ok":
                print(f"FAIL {rel}: {our_why}")
                failures += 1
                continue
            got = out.read_bytes()
            if got != want:
                print(f"FAIL {rel}: {first_difference(want, got)}")
                failures += 1
                continue
            counts[path.suffix.lower()] += 1

    total = sum(counts.values())
    print(
        f"{total} fonts identical to fontTools ({counts['.woff']} WOFF, "
        f"{counts['.woff2']} WOFF2), {failures} failures"
    )
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
