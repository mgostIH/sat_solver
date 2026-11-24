#!/usr/bin/env bash
# Print the hash manifest for the exact archived SMT-LIB members; do not run a solver.
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")/../docs/experiments" && pwd)
root=${1:-/dev/shm/typed-study/proof}
archive=${2:-$root/QF_BV.tar.zst}
IFS=$'\t' read -r url sha256 bytes < <(tail -n +2 "$here/typed-proof-archive.tsv")
mkdir -p -- "$root" "$(dirname -- "$archive")"
if [[ ! -f "$archive" ]]; then
    curl --fail --location --retry 2 --connect-timeout 10 --continue-at - \
        --output "$archive.part" "$url" >&2
    mv -- "$archive.part" "$archive"
fi
if [[ $(stat -c '%s' "$archive") != "$bytes" ]]; then
    printf 'Wrong archive size: %s\n' "$archive" >&2
    exit 1
fi
printf '%s  %s\n' "$sha256" "$archive" | sha256sum --check --status
fetch="$here/typed-proof-fetch.tsv"
tar --zstd -xf "$archive" -C "$root" --strip-components=2 --no-recursion \
    --verbatim-files-from -T <(awk -F '\t' 'NR>1 {print "non-incremental/QF_BV/" $3}' "$fetch")
printf 'split\tsource\tpath\tsha256\n'
while IFS=$'\t' read -r split source path; do
    digest=$(sha256sum -- "$root/$path")
    printf '%s\t%s\t%s\t%s\n' "$split" "$source" "$path" "${digest%% *}"
done < <(tail -n +2 "$fetch")
