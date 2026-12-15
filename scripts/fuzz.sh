#!/usr/bin/env bash
# Run every fuzz target briefly: a regression gate, not a discovery campaign.
# `-max_total_time` bounds each run; any crash fails it. The fonts in
# corpus/fonts seed every target, with fuzz/seeds/<target> (the WOFF and
# WOFF2 fixtures for `woff`). Needs cargo-fuzz and a nightly toolchain.
#
#   scripts/fuzz.sh [seconds-per-target]   (default 30)
#
# `--target` is the nightly toolchain's host, passed explicitly: cargo-fuzz
# otherwise defaults to the triple it was itself built for, and a prebuilt
# cargo-fuzz (as CI installs) is static musl, for which no std is installed.
set -euo pipefail

seconds="${1:-30}"
target="$(rustc +nightly -vV | sed -n 's/^host: //p')"
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root/fuzz"

for fuzz_target in load shape_font shape_text layout layout_spans subset probe woff; do
    mkdir -p "corpus/$fuzz_target" "seeds/$fuzz_target"
    cargo +nightly fuzz run --target "$target" "$fuzz_target" \
        "corpus/$fuzz_target" "$root/corpus/fonts" "seeds/$fuzz_target" \
        -- -max_total_time="$seconds" -rss_limit_mb=2048
done
