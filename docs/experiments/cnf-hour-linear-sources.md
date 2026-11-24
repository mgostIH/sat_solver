# External native-CNF probe panel for exact-one transfer

Frozen before any linear mechanism results. This is a provenance/size screen, not a leaderboard, and is not assumed to expose recognizable exactly-one constraints merely from the problem name. Use only pre-existing benign native CNFs; do not generate, rewrite or relabel formulas. Publisher SAT/UNSAT labels are unverified metadata, not evidence.

Linked source: [`lukehutch/SAT-benchmarks` at `b295c5ebddbc691788fdc356c44f7175599c6e0a`](https://github.com/lukehutch/SAT-benchmarks/tree/b295c5ebddbc691788fdc356c44f7175599c6e0a). Fixed probe families: `picat-numberlink` (path completion), `picat-rectangle-packing`, `picat-vmtl` (vertex-magic total labeling), `knights-tour-obstacles`, and `queen-armies`. Negative controls by provenance: `satlib-dimacs-parity` (parity) and `guillochon-oeis-grid-sq-axis` (extremal grid-square avoidance). For each family, from native `cnf-orig` blobs up to 256 KiB compressed, choose the first two per publisher `sat` and `unsat` class sorted by `(compressed bytes, source path)`. If neither class exists, take the first four by that size key and mark the unavailable label. Exclude all families already sampled in the frozen linked campaign panel; in particular, its quasigroups and the walk study's SATLIB quasigroups are not reused.

Competition complement: from `benchmarks/sets/dev*.tsv` in the base study checkout, choose up to two available originals per family/status from `scheduling`, `school-timetabling`, and `set-covering`, sorted by `(published clause count, GBD ID)` after availability/size checks, excluding heldout-only records. Verify the source archive against the compressed SHA-256 pinned in the development manifest, then independently record its decoded SHA-256. `set-covering` is a coverage-vs-exactness comparison, not a promise of row equalities. No performance columns are used. For all sources, preserve the decompressed original byte-for-byte, require decoded size strictly below 8 MiB, and deduplicate by decoded SHA-256 against existing original panels and within this panel. No replacement beyond the stated ranking and limits, no solver/proof execution, total at most 50. Exact retained and rejected identities are recorded with the panel.

## Materialized panel

The [exact input manifest](cnf-hour-linear-sources.tsv) records all 31 names, publisher label, role, source path/URL or GBD manifest and track, source digest, decoded digest, bytes and DIMACS header counts. Manifest SHA-256 `aadc6d157384af8d201892df2f671fa494d80b04f9eea4eae8bc10b53026a294`. The Git tree resolved by the pinned commit is `98c431ed39a8d830244b551bf05b913c46ac326e`; linked source archives and each publisher `expected.tsv` were checked against their Git blob identities, then compressed SHA-256 and decoded SHA-256 were recorded. All 31 materialized files passed decoded SHA-256 rechecking against this manifest.

| Source | Probe/Control | Publisher SAT / UNSAT |
|---|---|---:|
| Numberlink path completion | probe | 2 / 2 |
| Rectangle packing | probe | 2 / 2 |
| Vertex-magic total labeling | probe | 2 / 2 |
| Knight tour with obstacles | probe | 2 / 2 |
| Queen armies | probe | 2 / 2 |
| Competition scheduling | probe | 1 / 0 |
| DIMACS parity | negative control | 2 / 0 |
| Grid-square avoidance | negative control | 2 / 2 |
| Competition set covering | coverage control | 2 / 2 |
| **Total** | **21 probes, 10 controls** | **17 / 14** |

Largest decoded input: 5,655,988 bytes. No development school-timetabling original met both local availability and size requirements; no substitution was made. The [exclusion manifest](cnf-hour-linear-sources-excluded.tsv) gives rejected identities and reasons, SHA-256 `44a69d5865bc481d330ac846f434c359e3d28f563b6fbb930a66ec8f2cc92398`. No exact decoded overlap was found with the linked discovery/transfer, walk, or Hall original panels.

Inputs were published atomically under `/dev/shm/cnf-hour/linear/external/*.cnf` with `manifest.tsv` and `excluded.tsv`. No solver, recognizer or proof checker was run while selecting the panel. To acquire the exact retained inputs again from the pinned URLs and the local development competition corpus, run this from the checkout:

```bash
set -euo pipefail
shopt -s nullglob
M=docs/experiments/cnf-hour-linear-sources.tsv
GBD=../sat_solver/benchmarks/gbd
OUT=$(mktemp -d /dev/shm/cnf-hour/linear-repro.XXXXXX)
mkdir "$OUT/archives"
awk -F '\t' 'NR>1 {print $1 "|" $5 "|" $7 "|" $9 "|" $10}' "$M" |
while IFS='|' read -r name source url compressed_sha decoded_sha; do
    if [[ -n $url ]]; then
        archive=$OUT/archives/$name.xz
        curl -fsSL "$url" -o "$archive"
    else
        matches=("$GBD"/dev*/"$source.cnf.xz")
        ((${#matches[@]} > 0))
        archive=${matches[0]}
    fi
    printf '%s  %s\n' "$compressed_sha" "$archive" | sha256sum -c
    xz -dc -- "$archive" > "$OUT/$name"
    printf '%s  %s\n' "$decoded_sha" "$OUT/$name" | sha256sum -c
done
cp "$M" "$OUT/manifest.tsv"
```
