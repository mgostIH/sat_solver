#!/usr/bin/env bash
# Downloads the paper archive listed in papers/manifest.tsv into papers/.
# PDFs are not committed (most are not ours to redistribute); the manifest
# pins each one by sha256 so every checkout reads the same versions.
# Exit status: 0 if every PDF is present with the pinned hash, 1 otherwise.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MANIFEST="$ROOT/papers/manifest.tsv"
problems=0

while IFS=$'\t' read -r slug sha bytes source; do
  [[ -z "$slug" || "$slug" == \#* ]] && continue
  target="$ROOT/papers/$slug.pdf"
  if [[ -f "$target" ]] && echo "$sha  $target" | sha256sum --check --status; then
    continue
  fi
  if [[ "$source" == manual ]]; then
    echo "MANUAL   $slug: obtain it yourself (see papers/README.md) and save as papers/$slug.pdf"
    problems=$((problems + 1))
    continue
  fi
  tmp="$(mktemp)"
  if ! curl -L --fail --silent --show-error -A 'Mozilla/5.0' -o "$tmp" "$source"; then
    echo "FAILED   $slug: $source"
    rm -f "$tmp"
    problems=$((problems + 1))
    continue
  fi
  mv "$tmp" "$target"
  if echo "$sha  $target" | sha256sum --check --status; then
    echo "OK       $slug"
  else
    # Upstream served a different file (e.g. a newer arXiv version); notes may cite the pinned one.
    echo "MISMATCH $slug: kept the download, but its sha256 differs from the manifest"
    problems=$((problems + 1))
  fi
done < "$MANIFEST"

if ((problems > 0)); then
  echo "$problems paper(s) need attention"
  exit 1
fi
echo "all papers present and verified"
