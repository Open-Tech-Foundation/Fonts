#!/usr/bin/env python3
"""Make the symbol fonts bundled in otf-fonts-bundled from the symbol list.

`crates/otf-fonts-bundled/symbols.txt` lists the symbols to bundle beyond
Noto Sans. Each is taken from the first of these that has it, all from
notofonts.github.io at the commit Noto Sans comes from, OFL-1.1 with no
Reserved Font Name:

  Noto Sans Symbols 2  ->  fonts/NotoSansSymbols2-Subset.ttf
  Noto Sans Math       ->  fonts/NotoSansMath-Subset.ttf
  Noto Sans Symbols    ->  fonts/NotoSansSymbols-Subset.ttf

Each subset is made with this repository's own subsetter (the
otf-fonts-subset `subset` example, default options: hinting kept, layout
tables dropped). The script downloads the three sources, checks their
SHA-256, and fails if a listed symbol is already in Noto Sans, is in no
source, or names a source other than the one it comes from.

    uv run --with fonttools==4.69.1 scripts/make-bundled-symbols.py [--fill]

`--fill` first rewrites symbols.txt so that lines given as a bare
`U+XXXX` get their character, Unicode name and source. The fonts are
committed; rerun this after editing the list, and update the SHA-256 sums
in crates/otf-fonts-bundled/README.md.
"""

import hashlib
import subprocess
import sys
import tempfile
import unicodedata
import urllib.request
from pathlib import Path

from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parent.parent
CRATE = ROOT / "crates" / "otf-fonts-bundled"
LIST = CRATE / "symbols.txt"
COMMIT = "7a35fe3411ec512a8a0ed9f9e7ace74a24ea3444"
URL = f"https://raw.githubusercontent.com/notofonts/notofonts.github.io/{COMMIT}/fonts"
# (name in symbols.txt, upstream path, SHA-256), in order of preference.
SOURCES = [
    ("Symbols2", "NotoSansSymbols2/full/ttf/NotoSansSymbols2-Regular.ttf",
     "3ce38effdb615dd929c8b0f52768dfa2cd21f206e3824bc7df61e4074b41ae52"),
    ("Math", "NotoSansMath/full/ttf/NotoSansMath-Regular.ttf",
     "7283c396e9b22699bb542d9631030dc804a7e5b954f193d8f8f5b5f1162fbc61"),
    ("Symbols", "NotoSansSymbols/full/ttf/NotoSansSymbols-Regular.ttf",
     "0088617baec0e8ac47e022cc1f38695f772301c9ef6d1f24a785abbef1e05d79"),
]


def fetch(path: str, sha256: str, into: Path) -> Path:
    out = into / Path(path).name
    data = urllib.request.urlopen(f"{URL}/{path}", timeout=60).read()
    got = hashlib.sha256(data).hexdigest()
    if got != sha256:
        sys.exit(f"{path}: SHA-256 {got}, expected {sha256}")
    out.write_bytes(data)
    return out


def main() -> None:
    fill = "--fill" in sys.argv[1:]
    sans = TTFont(CRATE / "fonts" / "NotoSans-Regular.ttf", lazy=True).getBestCmap()
    with tempfile.TemporaryDirectory() as tmp:
        files = {name: fetch(path, sha, Path(tmp)) for name, path, sha in SOURCES}
        cmaps = {name: TTFont(f, lazy=True).getBestCmap() for name, f in files.items()}

        errors, picked, lines = [], {name: [] for name in files}, []
        for n, line in enumerate(LIST.read_text().split("\n"), 1):
            if not line.startswith("U+"):
                lines.append(line)
                continue
            fields = line.split("\t")
            cp = int(fields[0][2:].strip(), 16)
            source = next((s for s, cm in cmaps.items() if cp in cm), None)
            if cp in sans:
                errors.append(f"line {n}: U+{cp:04X} is already in Noto Sans")
            elif source is None:
                errors.append(f"line {n}: U+{cp:04X} is in no source font")
            elif len(fields) >= 4 and fields[3] != source:
                errors.append(f"line {n}: U+{cp:04X} comes from {source}, not {fields[3]}")
            else:
                picked[source].append(cp)
                if len(fields) < 4:
                    note = fields[4:] if len(fields) > 4 else []
                    fields = [f"U+{cp:04X}", chr(cp), unicodedata.name(chr(cp), "?"), source, *note]
            lines.append("\t".join(fields))
        if errors:
            sys.exit("\n".join(errors))
        if fill:
            LIST.write_text("\n".join(lines))

        for name, cps in picked.items():
            out = CRATE / "fonts" / f"NotoSans{name}-Subset.ttf"
            subprocess.run(
                ["cargo", "run", "-q", "--release", "-p", "otf-fonts-subset",
                 "--example", "subset", "--", str(files[name]), str(out),
                 "--text", "".join(chr(c) for c in cps)],
                cwd=ROOT, check=True, stdout=subprocess.DEVNULL,
            )
            got = set(TTFont(out, lazy=True).getBestCmap())
            if not set(cps) <= got:
                sys.exit(f"{out.name}: lost {sorted(set(cps) - got)}")
            sha = hashlib.sha256(out.read_bytes()).hexdigest()
            print(f"{out.name}: {len(cps)} symbols, {out.stat().st_size} bytes, {sha}")


if __name__ == "__main__":
    main()
