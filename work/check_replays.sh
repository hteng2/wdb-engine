#!/bin/sh
# Replay parity check: step every unique replay in replays/ through the exact
# engine and the generic reference port, and require semantically identical
# state on every frame (top-level `mm` map metadata excluded, since the replay's
# recorded metadata can differ from the local map JSON's metadata).
#
# Usage: work/check_replays.sh [REPLAYS_DIR]
set -eu
cd "$(dirname "$0")/.."
replays_dir="${1:-replays}"

cargo build --release --offline --bench replay_bench >/dev/null
BIN=$(ls -t target/release/deps/replay_bench-* 2>/dev/null | grep -v '\.d$' | head -n 1 || true)
if [ -z "${BIN:-}" ]; then
    echo "replay_bench binary not found" >&2
    exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

count=0
failed=0
for f in "$replays_dir"/*.json; do
    [ -f "$f" ] || continue
    name=$(basename "$f")
    h=$(sha256sum "$f" | cut -d' ' -f1)
    if [ -e "$tmp/$h" ]; then
        echo "skip duplicate: $name (same as $(cat "$tmp/$h"))"
        continue
    fi
    printf '%s\n' "$name" >"$tmp/$h"
    count=$((count + 1))

    if ! out=$("$BIN" --replay "$f" 2>&1); then
        echo "FAIL $name: replay_bench exited nonzero"
        printf '%s\n' "$out"
        failed=$((failed + 1))
        continue
    fi

    line=$(printf '%s\n' "$out" | grep '^exact vs generic-reference (ignoring mm metadata):' | head -n 1 || true)
    v2_line=$(printf '%s\n' "$out" | grep '^exact vs v2:' | head -n 1 || true)
    if [ -z "$line" ] || [ -z "$v2_line" ]; then
        echo "FAIL $name: parity line missing"
        failed=$((failed + 1))
        continue
    fi
    counts=$(printf '%s\n' "$line" | sed -E 's/.*: ([0-9]+)\/([0-9]+) frames identical/\1 \2/')
    matched=${counts% *}
    total=${counts#* }
    v2_counts=$(printf '%s\n' "$v2_line" | sed -E 's/.*: ([0-9]+)\/([0-9]+) frames identical/\1 \2/')
    v2_matched=${v2_counts% *}
    v2_total=${v2_counts#* }
    if [ "$matched" != "$total" ] || [ "$v2_matched" != "$v2_total" ]; then
        echo "FAIL $name: exact-vs-generic $matched/$total, exact-vs-v2 $v2_matched/$v2_total frames identical"
        printf '%s\n' "$out" | grep '^  first non-mm diff' || true
        printf '%s\n' "$out" | grep '^  first diff' || true
        failed=$((failed + 1))
    else
        echo "ok   $name: generic $matched/$total, v2 $v2_matched/$v2_total frames identical"
    fi
done

if [ "$count" -eq 0 ]; then
    echo "no replays found in $replays_dir" >&2
    exit 1
fi
if [ "$failed" -ne 0 ]; then
    echo "replay parity: $failed/$count replays FAILED" >&2
    exit 1
fi
echo "replay parity: all $count unique replays match"
