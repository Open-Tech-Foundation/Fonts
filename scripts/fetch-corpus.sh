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
