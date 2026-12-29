#!/usr/bin/env bash
# Run every fuzz target briefly: a regression gate, not a discovery campaign.
# `-max_total_time` bounds each run; any crash fails it, and so does a target
# if under 20% of its inputs got as far as what it tests, or if it does not
# report that. Each says at its top what counts. The fonts in
# corpus/fonts seed every target, with fuzz/seeds/<target> (the WOFF and
# WOFF2 fixtures for `woff`). Needs cargo-fuzz and a nightly toolchain.
#
#   scripts/fuzz.sh [seconds-per-target [target...]]   (default 30, all)
#
# With targets named, several of these can run side by side.
#
# `--target` is the nightly toolchain's host, passed explicitly: cargo-fuzz
# otherwise defaults to the triple it was itself built for, and a prebuilt
# cargo-fuzz (as CI installs) is static musl, for which no std is installed.
set -euo pipefail

seconds="${1:-30}"
shift || true
targets=("$@")
if [ ${#targets[@]} -eq 0 ]; then
    targets=(load shape_font shape_text layout layout_spans lines subset probe woff)
fi
target="$(rustc +nightly -vV | sed -n 's/^host: //p')"
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root/fuzz"
log="$(mktemp)"
trap 'rm -f "$log"' EXIT

for fuzz_target in "${targets[@]}"; do
    mkdir -p "corpus/$fuzz_target" "seeds/$fuzz_target"
    cargo +nightly fuzz run --target "$target" "$fuzz_target" \
        "corpus/$fuzz_target" "$root/corpus/fonts" "seeds/$fuzz_target" \
        -- -max_total_time="$seconds" -rss_limit_mb=2048 2>&1 | tee "$log"
    reach="$(sed -n 's/^reach: //p' "$log" | tail -n 1)"
    if [ -z "$reach" ]; then
        echo "FAIL $fuzz_target: it did not report its reach"
        exit 1
    fi
    percent="${reach##*, }"
    if [ "${percent%\%}" -lt 20 ]; then
        echo "FAIL $fuzz_target: only $reach reached what it tests; 20% must"
        exit 1
    fi
    echo "ok $fuzz_target: $reach reached what it tests"
done
