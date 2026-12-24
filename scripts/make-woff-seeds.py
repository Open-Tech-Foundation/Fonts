#!/usr/bin/env python3
"""Make the unpacked WOFF2 seeds of the `woff` fuzz target from the packed
ones next to them: the signature `raw2`, the rest of the header, the table
directory, and the font data without its Brotli compression. The target packs
them again, so that it can change the data itself.

    scripts/make-woff-seeds.py

Needs brotli. The seeds are committed; rerun this only to change them.
"""

import struct
from pathlib import Path

import brotli

SEEDS = Path(__file__).resolve().parent.parent / "fuzz" / "seeds" / "woff"

for path in sorted(SEEDS.glob("*.woff2")):
    data = path.read_bytes()
    (tables,) = struct.unpack(">H", data[12:14])
    (packed,) = struct.unpack(">I", data[20:24])
    at = 48

    def base128():
        global at
        while data[at] & 0x80:
            at += 1
        at += 1

    for _ in range(tables):
        flags = data[at]
        at += 5 if flags & 0x3F == 0x3F else 1
        base128()
        # glyf and loca (10, 11) are transformed by version 0, others not.
        if (flags >> 6 == 0) == (flags & 0x3F in (10, 11)):
            base128()
    out = path.with_suffix(".raw2")
    out.write_bytes(b"raw2" + data[4:at] + brotli.decompress(data[at : at + packed]))
    print(out.name, out.stat().st_size)
