#!/bin/sh
# Replay parity checks.
#
# Phase 1 (generic reference): sample the latest 20 replays from each team-size
# folder (by numeric replay id) and require V1 to match the generic reference
# port on every frame (top-level `mm` metadata and visual-only `shk` ignored).
# Phase 2 (V1 vs V2): step the full set of unique replays and require V1 and V2
# to be bit-identical on every frame (visual-only `shk` ignored).
#
# Usage: work/check_replays.sh [REPLAYS_DIR]
set -eu
cd "$(dirname "$0")/.."
replays_dir="${1:-replays}"
replays_dir="${replays_dir%/}"

cargo build --release --offline --bench replay_bench >/dev/null
BIN=$(ls -t target/release/deps/replay_bench-* 2>/dev/null | grep -v '\.d$' | head -n 1 || true)
if [ -z "${BIN:-}" ]; then
    echo "replay_bench binary not found" >&2
    exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/seen_generic" "$tmp/seen_v2"

# Latest 20 replays per team-size folder, ordered by the trailing numeric id in
# `bonkverse-replay-<cycle>-<id>.json`.
select_generic_sample() {
    out="$1"
    : > "$out"
    dirs=0
    for dir in "$replays_dir"/*; do
        [ -d "$dir" ] || continue
        dirs=$((dirs + 1))
        find "$dir" -type f -name '*.json' -print |
            awk -F/ '{
                name = $NF;
                id = name;
                sub(/^.*-/, "", id);
                sub(/\.json$/, "", id);
                print id "\t" $0;
            }' |
            sort -k1,1nr |
            head -n 20 |
            cut -f2- >> "$out"
    done
    if [ "$dirs" -eq 0 ]; then
        find "$replays_dir" -type f -name '*.json' -print |
            awk -F/ '{
                name = $NF;
                id = name;
                sub(/^.*-/, "", id);
                sub(/\.json$/, "", id);
                print id "\t" $0;
            }' |
            sort -k1,1nr |
            head -n 20 |
            cut -f2- > "$out"
    fi
    sort -o "$out" "$out"
}

run_phase() {
    check="$1"
    list="$2"
    parity_line="$3"
    label="$4"
    seen="$5"
    count=0
    failed=0
    while IFS= read -r f; do
        [ -f "$f" ] || continue
        name=${f#"$replays_dir"/}
        h=$(sha256sum "$f" | cut -d' ' -f1)
        if [ -e "$seen/$h" ]; then
            echo "skip duplicate: $name (same as $(cat "$seen/$h"))"
            continue
        fi
        printf '%s\n' "$name" > "$seen/$h"
        count=$((count + 1))

        if ! out=$("$BIN" --check "$check" --replay "$f" 2>&1); then
            echo "FAIL $name: replay_bench exited nonzero"
            printf '%s\n' "$out"
            failed=$((failed + 1))
            continue
        fi

        line=$(printf '%s\n' "$out" | grep -F "$parity_line" | head -n 1 || true)
        if [ -z "$line" ]; then
            echo "FAIL $name: parity line missing"
            failed=$((failed + 1))
            continue
        fi
        counts=$(printf '%s\n' "$line" | sed -E 's/.*: ([0-9]+)\/([0-9]+) frames identical/\1 \2/')
        matched=${counts% *}
        total=${counts#* }
        if [ "$matched" != "$total" ]; then
            echo "FAIL $name: $matched/$total frames identical"
            printf '%s\n' "$out" | grep -E '^  first ' || true
            failed=$((failed + 1))
        else
            echo "ok   $name: $matched/$total frames identical"
        fi
    done < "$list"

    if [ "$count" -eq 0 ]; then
        echo "no replays found for $label" >&2
        return 1
    fi
    if [ "$failed" -ne 0 ]; then
        echo "$label: $failed/$count replays FAILED" >&2
        return 1
    fi
    echo "$label: all $count unique replays match"
    return 0
}

generic_list="$tmp/generic_files"
select_generic_sample "$generic_list"
full_list="$tmp/full_files"
find "$replays_dir" -type f -name '*.json' | sort > "$full_list"

phase_failed=0

echo "generic parity: latest 20 per team size ($(wc -l < "$generic_list") replays)"
if ! run_phase \
    generic \
    "$generic_list" \
    "v1 vs generic-reference (ignoring mm metadata and shk):" \
    "generic parity" \
    "$tmp/seen_generic"; then
    phase_failed=1
fi

echo
echo "v1-v2 parity: full replay set ($(wc -l < "$full_list") replays)"
if ! run_phase \
    v1-v2 \
    "$full_list" \
    "v1 vs v2 (ignoring shk):" \
    "v1-v2 parity" \
    "$tmp/seen_v2"; then
    phase_failed=1
fi

if [ "$phase_failed" -ne 0 ]; then
    exit 1
fi
