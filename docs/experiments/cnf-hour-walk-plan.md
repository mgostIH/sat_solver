# Direct-CNF SAT-only front end: frozen plan

Freeze before timing. No solver changes. Use sequential one-worker `sat-bench run` with 2 s per arm, seeds 0–2, exact original-clause verification. Compare (1) unchanged Rust defaults, (2) same host with `--no-lucky --no-walk`, (3) reference Kissat defaults (includes lucky/local walking), (4) default host preceded by pinned single-thread YalSAT. External comparison is context, not a replacement for the paired Rust controls. No standalone YalSAT arm: stage receipts record its successes and failures inside the charged route. No UNSAT claim from this SAT-only study; main timing omits proof I/O in every arm and all observed UNSAT is `unsat_unchecked`, excluded from SAT win counts. A supplied proof path goes unchanged to fallback and may be checked using `sat-bench --proof-check`.

Route only regular native DIMACS at most 256 KiB with all nonempty clauses of the same width in 3–6, with no other input-dependent strategy. No instance identity/status/family used. Stop YalSAT at 250,000 flips or 5,000,000 mems or a 100 ms safety cutoff, default strategy and explicit seed. Verify its model before returning it, then independently verify every arm's SAT witness with sat-bench. No YalSAT UNSAT inference, including if preprocessing returns UNSAT. All misses, model rejections, setup, shape scan, output, and fallback startup are charged within the same outer 2 s cap. Raw errors and misses retained. Use per-family paired verified-SAT counts, new/lost models, capped SAT time (2 s if not verified SAT), both SAT medians and stage selected/hit/miss; report summed child user+sys and serial outer elapsed. Do not tune after timing. Criterion: a descriptive SAT boost is >=3 new paired models or >=1.25x capped SAT speedup in a predeclared SAT cohort, without more losses than wins there; broad adoption needs also a non-random transfer win with no meaningful regression on non-random controls. Otherwise label the gain narrow or absent. Stop by 23:25.

Public SATLIB: uf250-1065 and uuf250-1065 first 16 by numeric instance suffix each; flat200-479 first 12 by numeric suffix; QG all `.cnf` members. Strip only SATLIB `%` end-of-input postamble where present, before running, as harness requires strict DIMACS; preserve every byte preceding it, log raw member and input digests. Independent homogeneous mathematical transfer: Ramsey edge-color CNF avoiding monochromatic 4-cliques for n=14–18; interval 2-color van der Waerden CNF avoiding monochromatic 5-term APs for n=155, 165, 175, 177, 178. Keep all outcomes; no training/tuning. If linked panel is ready with run-blind eligible identifiers, apply the identical arms/settings to those provided direct benign CNFs without inspecting status/metrics before dispatch. No crypto/security targets.

External source: https://github.com/arminbiere/yalsat at `a0fd39f072f2d4693dd5a1977de3c3d3f69c8850`; `./configure.sh && make` (GCC 16.2.1 20261029); YalSAT SHA-256 `906731cd55a1b978380844c52668b1e4b8e52e097c8469faf121a822a79d9ddd`. Host SHA-256 `b0ddf49250e990e00882bd1b1cf1e08924a92e9e4b3cf01b4c568f8c35d459fa`; Kissat SHA-256 `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c`.

## Reproduction commands

From the study checkout, point `B` at the pinned host/harness/Kissat directory.
The first plan's “harness requires strict DIMACS” refers to this strict-DIMACS study and the unchanged host CLI; the harness itself can retry relaxed parsing. The SATLIB preparation is unchanged.

```sh
export TMPDIR=/dev/shm/cnf-hour
B=$TMPDIR/bin
D=$TMPDIR/walk
mkdir -p "$D"
git clone https://github.com/arminbiere/yalsat "$D/yalsat"
git -C "$D/yalsat" checkout --detach a0fd39f072f2d4693dd5a1977de3c3d3f69c8850
(cd "$D/yalsat" && ./configure.sh && make)
Y=$D/yalsat/yalsat
root=https://www.cs.ubc.ca/~hoos/SATLIB/Benchmarks/SAT
for p in RND3SAT/uf250-1065 RND3SAT/uuf250-1065 GCP/flat200-479 QG/QG; do
    curl -fsSL "$root/$p.tar.gz" -o "$D/${p##*/}.tar.gz"
done
uv run --no-project python scripts/cnf-hour-walk-inputs.py "$D" "$D/inputs" > "$D/inputs.tsv"
scripts/cnf-hour-walk-run.sh "$B" "$Y" "$D/primary.jsonl" "$D/cache" "$D/inputs"
uv run --no-project python scripts/cnf-hour-walk-report.py "$D/primary.jsonl" \
    --instances 76 --compact "$D/primary.tsv"
```

The current checked runner enforces the executable pins. Its pathname/model hardening was added after the frozen timing; see [the results and tracked archive](cnf-hour-walk.md) for exact historical source identity and the separate trajectory replay. To reproduce the blinded linked comparison, acquire the peer's frozen discovery originals as described in [panel provenance](cnf-hour-panel.md), then run:

```sh
scripts/cnf-hour-walk-run.sh "$B" "$Y" "$D/linked.jsonl" "$D/cache" \
    "$TMPDIR/panel/discovery/orig"
uv run --no-project python scripts/cnf-hour-walk-report.py "$D/linked.jsonl" \
    --family linked-blind --instances 25 --compact "$D/linked.tsv"
```

For an independent canonical proof check, pass the optional proof positional argument to the front and set `--proof-check` on the benchmark. The front produces no proof or UNSAT status: any such output is from the host after fallback.

```sh
"$B/sat-bench" run --jobs 1 --timeout 2 --proof-check --drat-trim "$B/drat-trim" \
    --solver "front=$PWD/scripts/cnf-hour-walk.py --host $B/sat-solver --yalsat $Y {input} {proof}" \
    --out "$D/proof-smoke.jsonl" --instances INPUT.cnf
```
