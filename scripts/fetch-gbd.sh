#!/usr/bin/env bash
# Downloads the instances listed in a benchmark-set TSV from the Global Benchmark Database.
#
#   scripts/fetch-gbd.sh benchmarks/sets/dev.tsv benchmarks/gbd/dev
#   scripts/fetch-gbd.sh benchmarks/sets/candidates.tsv benchmarks/gbd/pool   # uses the split column
#
# Files are saved as <dir>[/<split>]/<hash>.cnf.xz. An instance already present elsewhere
# under benchmarks/gbd (e.g. in the candidate pool) is hard-linked instead of downloaded,
# so the sets cost no extra disk space or writes. If the TSV has a sha256 column, every
# file (new or existing) is verified against it.
# Exit status: 0 if every instance is present (and verified), 1 otherwise.
set -uo pipefail

if (($# != 2)); then
  echo "usage: $0 <set.tsv> <dir>" >&2
  exit 2
fi
TSV="$1"
DIR="$2"
JOBS="${JOBS:-8}"
GBD_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/benchmarks/gbd"

fetch_one() {
  local hash="$1" sha="$2" target="$3"
  if [[ ! -f "$target" ]]; then
    mkdir -p "$(dirname "$target")"
    local existing
    existing="$(find "$GBD_ROOT" -name "$hash.cnf.xz" -print -quit 2>/dev/null)"
    if [[ -n "$existing" ]]; then
      # Hard links need the same filesystem; fall back to an atomic copy.
      ln "$existing" "$target" 2>/dev/null || { cp "$existing" "$target.part" && mv "$target.part" "$target"; } || {
        echo "FAILED   $hash: could not link or copy $existing"
        return 1
      }
    else
      local tmp="$target.part"
      if ! curl --fail --silent --show-error --retry 3 -o "$tmp" "https://benchmark-database.de/file/$hash"; then
        echo "FAILED   $hash"
        rm -f "$tmp"
        return 1
      fi
      mv "$tmp" "$target"
    fi
  fi
  if [[ -n "$sha" ]] && ! echo "$sha  $target" | sha256sum --check --status; then
    echo "MISMATCH $hash: sha256 differs from $TSV"
    return 1
  fi
}
export -f fetch_one
export TSV GBD_ROOT

# Emit "hash|sha256|target" per row, locating columns by header name. The separator
# must not be IFS whitespace: `read` would merge consecutive tabs and drop an empty sha256.
awk -F'\t' -v dir="$DIR" '
  NR == 1 { for (i = 1; i <= NF; i++) col[$i] = i; next }
  /^#/ || NF == 0 { next }
  {
    sub_dir = ("split" in col) ? "/" $col["split"] : ""
    sha = ("sha256" in col) ? $col["sha256"] : ""
    printf "%s|%s|%s%s/%s.cnf.xz\n", $col["hash"], sha, dir, sub_dir, $col["hash"]
  }' "$TSV" |
  xargs -P "$JOBS" -d '\n' -n 1 bash -c 'IFS="|" read -r h s t <<< "$0"; fetch_one "$h" "$s" "$t"'
status=$?

if ((status != 0)); then
  echo "some instances are missing or failed verification" >&2
  exit 1
fi
echo "all instances present$(head -1 "$TSV" | grep -q sha256 && echo ' and verified')"
