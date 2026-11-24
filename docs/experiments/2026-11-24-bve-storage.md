# Reuse resolution storage without changing the search

Baseline: clean `c587084`, release profile. The [ElimCost comparison](2026-11-24-ElimCost.md#where-the-cycles-go) measured 764k–2.43M pair-buffer growths at 50k conflicts on three development instances with the alternative schedule; the test-configuration excess cost vs Kissat reproduced on five renamings. Main still builds and drops a fresh literal vector for each pair in the default BVE loop. Hypothesis: build sorted resolvents directly into a reusable contiguous batch instead. No change to the hash function, collision checks, attempted pairs, ordering, work charges, cutoff or inference. Rejected pairs must leave no literals visible to either duplicate detection or commit; the batch stays private until a whole pivot passes its budget check.

Plan before measuring: use the three ElimCost inputs (test-configuration `65138afd`, termination-analysis `5ba5f821`, hardware-model-checking `546f8e06`) on the same five dev-race renamings (11, 12, 13, 14, 1000). Run the default CLI at 1,000 conflicts to capture initial elimination and startup without diluting it with a long search. Pin one process to CPU 15; compare alternating baseline/candidate runs with `perf stat` (whole-process elapsed time, retired user instructions, cycles). Require identical status, model if any, and non-time statistics in every cell; report per-family ratios, not a claim about coverage. Keep if instructions fall in the panel aggregate, median paired wall time improves, and no family median slows by more than 5%. Otherwise record the negative result. Check the workspace tests and proof-checked generated dev suite against Kissat. No heuristic or new default is under test.

Secondary check, specified before running the panel: use all 40 seed-1 inputs from the existing [SpeedCensus](2026-11-24-SpeedCensus.md) (one per available family or unlabelled bucket, deliberately selected as solvable on an older build). Run baseline, candidate and a baseline twin at 20 s in one locked 13-worker invocation, without proof I/O. Report SAT/UNSAT/combined solved and PAR-2, including timeouts, and distinguish speed changes from twin variation. This is an exploratory complete-solve comparison, not a promotion gate or an independent sample of frontier instances.

## Implementation and reproduction

`Solver::eliminate` now retains the positive/negative occurrence scratch and a flat literal batch with accepted ranges for one round. A rejected partial clause sits outside the accepted prefix: the next pair overwrites it, and neither collision checks, proof output nor the commit charge can see it. Exact sorted-literal comparison is still mandatory on a hash hit. There is no new setting or inference rule.

Review caught a lifetime regression in the first build: a large rejected candidate's capacity could survive into arena compaction. The final build releases all four buffers as the candidate loop exits. Second review found no further issues. This does not bound the capacity by the final accepted batch size: scratch retains its high-water capacity *during* a round.

Ryzen 9 9950X, Fedora x86_64, rustc 1.100.0, perf 7.3.4. Built both arms with `cargo build --locked --release -p sat-cli` in the same tmpfs-backed worktree. SHA-256 of baseline: `b076eec632c4cacfe7a3829184676e3c29660959e1730c657aa54356ffd63f41`; reviewed candidate: `476bc73c2bf0279cbe2514355c964979168732883f24ecaa0ee89bd12fd97ab5`. The measurement lane runs one solver at a time, with four pairs per input, switching order by the parity of (zero-based repeat + copy index + instance index). The wall timer is monotonic around the entire command, including `perf` startup. Strip only `*_seconds` and `sweep_queries_per_second` statistic lines when comparing stdout; require exact equality across arms **and repeats** for a given input.

```sh
D=/tmp/bve-storage/final
# ARM = baseline or candidate; CNF = /tmp/sat-bench-scr/s${seed}/${GBD_hash}.cnf
LC_ALL=C taskset -c 15 perf stat --no-big-num -x ';' -e instructions:u,cycles:u \
  -o "$stat" -- "$D/$ARM" --conflicts 1000 "$CNF"

# Complete-solve panel: seed=1 renamings, file names are the original GBD hashes.
# See 2026-11-24-SpeedCensus-decomposition.tsv for both original and renamed hashes.
scripts/queue.sh add 3 bve-storage-panel-final target/release/sat-bench run \
  --solver "baseline=$D/baseline {input}" --solver "candidate=$D/candidate {input}" \
  --solver "twin=$D/baseline {input}" --instances /tmp/SpeedCensus/copy1 \
  --timeout 20 --jobs 13 --out "$D/panel.jsonl" --tag bve-storage-panel-final
scripts/queue.sh add 3 bve-storage-proof-final target/release/sat-bench run \
  --solver "candidate=$D/candidate {input} {proof}" --solver 'kissat=tools/bin/kissat -q {input} {proof}' \
  --instances benchmarks/generated/dev --timeout 20 --proof-check --proof-timeout 120 \
  --jobs 13 --out "$D/proofs.jsonl" --tag bve-storage-final
scripts/queue.sh run
```

## Correctness

`cargo test --workspace --locked`: 209 passed, including assumption sessions, differential checking, proof checking and duplicate resolvents. `cargo fmt --all -- --check` passed. The [generated dev proof lane](2026-11-24-bve-storage-proofs.jsonl) gave the reviewed candidate and Kissat 4.0.4 each 16 verified SAT models and 12 verified DRAT proofs; both timed out on `tseitin-unsat-v100.cnf`. Zero wrong verdicts or disagreements. This run verifies answers; proof I/O and the parallel worker count are not a timing comparison.

## Fixed search horizon, reviewed build `d674c7c`

Twenty pairs per row (five renamed copies, four repeats per copy). Times are separate medians in ms; ratios are medians **within pairs**, candidate/baseline.

| GBD input | Baseline ms | Candidate ms | Wall ratio | User instructions ratio | User cycles ratio |
|---|---:|---:|---:|---:|---:|
| `65138afd`, test-configuration | 97.6 | 88.9 | 0.911 | 0.888 | 0.899 |
| `5ba5f821`, termination-analysis | 73.3 | 68.4 | 0.940 | 0.907 | 0.927 |
| `546f8e06`, hardware-model-checking | 855.2 | 826.2 | 0.963 | 0.952 | 0.962 |

All 120 CLI runs reached the conflict cutoff (`UNKNOWN`), with identical non-time output for each input, including nonzero committed resolvents. Wall time fell in 58/60 pairs (median −6.0%); total retired instructions over the panel fell 6.2% (60/60 lower). **Keep:** the storage change clears all three pre-specified criteria. These are whole-process measurements through the first 1,000 conflicts, not isolated BVE timings or evidence of increased solved count. [Raw pairs](2026-11-24-bve-storage-timing.jsonl).

The pre-review build gave a median wall ratio of 0.933 on this test and solved the same 37/40 on the secondary panel. It was superseded, not pooled with the reviewed build. Its raw lanes are in `runs/bve-storage-prereview-{timing,panel,proofs}.jsonl`; the final lanes are in `runs/bve-storage-{timing,panel,proofs}.jsonl` and alongside this note.

## Complete solves, 40-family/bucket development panel

| Arm | SAT / 22 | UNSAT / 18 (unchecked) | Total / 40 | PAR-2 SAT, s | PAR-2 UNSAT, s | PAR-2 all, s |
|---|---:|---:|---:|---:|---:|---:|
| Baseline | 19 | 18 | 37 | 10.58 | 4.19 | 7.70 |
| Baseline twin | 19 | 18 | 37 | 10.60 | 4.27 | 7.75 |
| Candidate | 19 | 18 | 37 | 10.60 | 4.20 | 7.72 |

Same three timeouts in every arm. SAT models were checked; all 18 UNSAT answers per arm are `unsat_unchecked` in this no-proof timing lane. Geometric-mean time ratio on the 37 commonly solved inputs: candidate/baseline 0.997, twin/baseline 1.009. The combined PAR-2 sits between the baseline twins: **no demonstrated overall speedup on this panel**. [Raw records](2026-11-24-bve-storage-panel.jsonl); status cohort from `copy1_sha256`, `family` and `status` in [the census TSV](2026-11-24-SpeedCensus-decomposition.tsv).
