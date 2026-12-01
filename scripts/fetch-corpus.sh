#!/usr/bin/env bash
# Fetch the external test corpus listed in corpus/sources.tsv into
# corpus/external/<name>, each at its pinned commit. Idempotent: a source
# already at its pinned commit is skipped.
#
#   scripts/fetch-corpus.sh [name...]     (default: every source)
#
# corpus/external is git-ignored; the small fonts in corpus/fonts are
# committed and need no fetch. Needs git 2.27+ (--filter with sparse checkout).
set -euo pipefail
# The manifest's sparse patterns (`*`) must reach git unexpanded.
set -f

root="$(cd "$(dirname "$0")/.." && pwd)"
manifest="$root/corpus/sources.tsv"
dest="$root/corpus/external"
mkdir -p "$dest"

wanted=("$@")
want() {
    [[ ${#wanted[@]} -eq 0 ]] && return 0
    local w
    for w in "${wanted[@]}"; do [[ "$w" == "$1" ]] && return 0; done
    return 1
}

while IFS=$'\t' read -r name repo commit paths; do
    [[ -z "$name" || "$name" == \#* ]] && continue
    want "$name" || continue
    dir="$dest/$name"
    # The marker records commit and paths, so changing either refetches.
    marker="$commit $paths"
    if [[ -f "$dir/.otf-fonts-commit" && "$(cat "$dir/.otf-fonts-commit")" == "$marker" ]]; then
        echo "$name: already at ${commit:0:12}"
        continue
    fi
    echo "$name: fetching $repo at ${commit:0:12}"
    rm -rf "$dir"
    git init -q "$dir"
    git -C "$dir" remote add origin "$repo"
    git -C "$dir" sparse-checkout set --no-cone $paths
    git -C "$dir" fetch -q --depth 1 --filter=blob:none origin "$commit"
    git -C "$dir" -c advice.detachedHead=false checkout -q FETCH_HEAD
    echo "$marker" > "$dir/.otf-fonts-commit"
    count="$(find "$dir" -path "$dir/.git" -prune -o -type f \( -iname '*.ttf' -o -iname '*.otf' -o -iname '*.ttc' \) -print | wc -l)"
    echo "$name: $count font files"
    if [[ "$count" -eq 0 ]]; then
        echo "$name: no fonts fetched; check the paths in $manifest" >&2
        exit 1
    fi
done < "$manifest"

# Unicode conformance data, at the Unicode version ICU4X's data carries
# (DECISIONS.md D12), checked against a pinned SHA-256.
unicode_version="18.0.0"
unicode_files=(
    "BidiCharacterTest.txt 045b24d2c8ab066951bd32fe8c6b4de34647f72b5b1c7df0265f24ab53573e01"
    "auxiliary/LineBreakTest.txt fd9ff9eca411080085b41471bba79ae19d9db2e16924f9770b8509f1affd3f95"
)
if want unicode; then
    mkdir -p "$dest/unicode"
    for entry in "${unicode_files[@]}"; do
        read -r file sum <<< "$entry"
        target="$dest/unicode/$(basename "$file")"
        if [[ -f "$target" ]] && echo "$sum  $target" | sha256sum -c --quiet - >/dev/null 2>&1; then
            echo "unicode: $(basename "$file") already at $unicode_version"
            continue
        fi
        echo "unicode: fetching $file $unicode_version"
        curl -fsSL -o "$target.tmp" "https://www.unicode.org/Public/$unicode_version/ucd/$file"
        echo "$sum  $target.tmp" | sha256sum -c --quiet -
        mv "$target.tmp" "$target"
    done
fi
