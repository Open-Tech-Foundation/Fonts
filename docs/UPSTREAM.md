# Upstream bugs

Bugs found in our dependencies, how we work around them and whether they have
been reported. Add an entry when a bug is found and update it when it is
reported or fixed. Keep the workaround until a fixed version is pinned and its
reproducer passes without it.

## skera 0.10.0 (googlefonts/fontations)

Found by the `subset` fuzz target (DECISIONS.md D20). Each reproducer is a
damaged font in `fuzz/seeds/subset/`, and
`known_subsetter_panics_are_contained` in `crates/otf-fonts-subset/tests/subset.rs`
replays all of them. The fuzz target picks options from the input's length
(`len & 1`: drop hinting, `& 2`: keep layout, `& 4`: retain glyph IDs,
`& 8`: desubroutinize) and keeps the glyphs of `"Ag fi வணக்கம் مرحبا"` plus
the first 24 glyph IDs.

**Workaround for all five:** `otf_fonts_subset::subset` runs skera under
`catch_unwind` and returns `Error::Subset`. This needs `panic = "unwind"`.

**Status:** not yet reported upstream.

| # | Site | Reproducer | Panics in | Trigger |
|---|---|---|---|---|
| 1 | `src/lib.rs:1251` | `skera-maxp-missing` | every build | `get_font_num_glyphs` calls `.expect("Error reading maximum profile table")` when `maxp` is missing or unreadable |
| 2 | `src/lib.rs:650` | `skera-glyph-map-unwrap` | every build | `Plan::new_impl` calls `glyph_map.get(&old_gid).unwrap()` on a Unicode-to-glyph entry whose glyph was not kept; a damaged `cmap` maps a code point to such a glyph |
| 3 | `src/cmap.rs:1380` | `skera-cmap12-overflow` | overflow checks on | `Cmap12::collect_unicodes`: `gid + end - start` underflows when a group's `end_char_code` is below its `start_char_code` |
| 4 | `src/cmap.rs:1346` | `skera-cmap4-overflow` | overflow checks on | Format 4 `collect_unicodes`: `range_offset / 2 + (cp - start) + i - seg_count` underflows for a small `idRangeOffset` |
| 5 | `src/glyf_loca.rs:260` | `skera-glyf-end-points-overflow` | overflow checks on | `SimpleSubsetGlyph::new`: `end_pts_of_contours().last() + 1` overflows `u16` when the last end point is 65535 |

"Overflow checks on" covers debug builds and release builds with
`overflow-checks = true`, which ES-Runtime uses. Without overflow checks the
arithmetic wraps: there is no panic, but the result is still wrong.

**Extra workaround for #1:** `subset` checks that `maxp` can be read before it
calls skera, and returns `Error::Font` instead (`crates/otf-fonts-subset/src/subset.rs`).
