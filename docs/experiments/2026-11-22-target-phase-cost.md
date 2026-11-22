# 2026-11-22: target phase propagation cost

## Question

Why does ce4345 need about 2.5 times as many propagations with default target phases as with `--target-phases off`? Are restarts repeatedly undoing identical assignments, and does stable mode show the same effect on the other seven diagnosed instances?

## Method

Baseline is `73fea64ab6d961260922b834700b81546290f4bd` plus the instrumentation preserved in commit `8dec27b9e553e160421123ed397450a8656870ac`. The first-reassignment numbers were produced with `--restart-reassignment-stats`; that instrumentation and flag were removed afterwards, so build commit `8dec27b` to reproduce the commands using the flag. Ryzen 9 9950X, Linux 7.3.4, concurrent machine load, up to four processes, all niced. This is an exploratory count comparison, not a timing benchmark. All matrix runs hit 60,000 conflicts and returned UNKNOWN. Same seed (0) unless stated. The eight files are the hashes under `/tmp/diag/` as in [gap diagnosis](2026-11-22-gap-diagnosis.md). The instrumented release binary was built with `CARGO_BUILD_JOBS=4 nice -n 19 cargo build --release`.

Exact matrix command, from the worktree root:

```sh
for f in /tmp/diag/{ad9eb9*,65138a*,02066c*,ce4345*,2d0c04*,cb2e8b*,eddd68*,a38aff*}.cnf; do
  for mode in switch stable focused; do
    for target in stable off; do printf '%s %s %s\n' "$f" "$mode" "$target"; done
  done
done | xargs -n3 -P4 sh -c '
  f=$0; m=$1; t=$2; b=${f##*/}
  nice -n 19 timeout 90 target/release/sat-solver --conflicts 60000 \
    --restart-reassignment-stats --mode "$m" --target-phases "$t" -n "$f" \
    > "/tmp/trailreuse/ours-${b%.cnf}-$m-$t.log" 2>&1'
```

Mode counters exclude root propagations outside `search`. Backjump literals include all trail literals undone (even ones queued but not propagated); levels include the asserting jump. Restarts include scheduled and forced restarts; forced means the restart policy was not due, not that no other reason was also due. The optional reassignment instrumentation records, for each literal undone at a restart, its *first* later assignment before the next restart; same means same polarity, not necessarily the same trail position or an actually reusable prefix. Unreassigned entries expire at the next restart or solve end. Mode attribution of reassignments is to the originating restart. Restart trail totals bound the direct undo work at those restarts; they do not establish how many additional later backjumps a different search path might avoid.

Kissat 4.0.4 command (options checked against `--help`):

```sh
for f in /tmp/diag/{ad9eb9*,65138a*,02066c*,ce4345*,2d0c04*,cb2e8b*,eddd68*,a38aff*}.cnf; do
  for variant in base chrono reuse target0 target2; do printf '%s %s\n' "$f" "$variant"; done
done | xargs -n2 -P4 sh -c '
  f=$0; v=$1
  case "$v" in chrono) opt=--chrono=false;; reuse) opt=--restartreusetrail=false;;
    target0) opt=--target=0;; target2) opt=--target=2;; *) opt=;; esac
  b=${f##*/}
  nice -n 19 timeout 60 /tmp/sat-bench-review.epomTi/tools/bin/kissat -s \
    --conflicts=60000 $opt "$f" > "/tmp/trailreuse/kissat-${b%.cnf}-$v.log" 2>&1'
```

Kissat checks its conflict limit at intervals and can exceed it slightly; its simplification work and search trajectories differ from ours. Its ce4345 SAT models in the base and target0 runs were independently checked against all 51,761 original clauses. Its ad9eb9 UNSAT results below are **unsat_unchecked**; no proofs were requested. Other listed runs returned UNKNOWN.

## Results

Propagations in millions at 60,000 conflicts, target stable / off (seed 0). In focused-only mode these configurations are identical by definition. Values include root propagation.

| Instance | switch | stable only | focused only |
|---|---:|---:|---:|
| ad9eb9 | 22.548 / 22.960 | 24.356 / 22.315 | 22.021 / 22.021 |
| 65138a | 50.654 / 49.888 | 39.203 / 34.447 | 46.974 / 46.974 |
| 02066c | 8.848 / 8.767 | 10.606 / 8.652 | 8.412 / 8.412 |
| ce4345 | 255.204 / 107.623 | 244.711 / 315.536 | 99.590 / 99.590 |
| 2d0c04 | 3.207 / 3.237 | 3.218 / 3.204 | 3.244 / 3.244 |
| cb2e8b | 0.942 / 0.900 | 1.010 / 0.930 | 1.041 / 1.041 |
| eddd68 | 6.126 / 6.183 | 6.055 / 6.184 | 6.114 / 6.114 |
| a38aff | 6.125 / 6.279 | 6.258 / 6.361 | 5.992 / 5.992 |

Detailed ce4345 switch-mode counters (all are totals over 60,000 conflicts):

| Target | Mode | conflicts | decisions | propagations | backjump levels | backjump literals | restarts (forced) | restart undone | first reassigned / same |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| stable | focused | 36,330 | 121,006 | 160,323,089 | 115,952 | 160,743,926 | 141 (10) | 361,529 | 356,846 / 349,370 |
| stable | stable | 23,670 | 44,507 | 94,880,700 | 43,808 | 95,368,794 | 20 (9) | 46,842 | 46,756 / 40,427 |
| off | focused | 30,316 | 119,032 | 46,470,240 | 112,261 | 46,708,214 | 141 (10) | 290,035 | 282,956 / 265,126 |
| off | stable | 29,684 | 61,751 | 61,152,737 | 60,996 | 61,689,781 | 21 (8) | 44,966 | 44,764 / 39,884 |

The target-on run has 10 mode switches and 10 rephases; off has 9 and 10. In focused mode, propagations per conflict are 4,413 versus 1,533, and per decision 1,325 versus 390. In stable mode they are 4,009 versus 2,060 per conflict and 2,132 versus 990 per decision. Differences in focused mode occur **after** prior stable phases and therefore do not mean the focused heuristic itself reads target phases. The respective backjump-literal totals are 256,112,720 versus 108,397,995; levels are 159,760 versus 173,257. The target-on run thus undoes much larger trail segments despite fewer levels undone overall. Only 408,371 versus 335,001 literals are undone at restarts, including forced events; even perfect direct reuse of every restart literal is tiny compared to the 147,580,812 propagation difference. This does not measure how many backjump-undone assignments later recur.

Additional ce4345 sensitivity runs used exactly:

```sh
f=/tmp/diag/ce4345ce697134021029c2686d5eb04c.cnf
for s in 1 2 3; do for m in switch stable; do for t in stable off; do
  printf '%s %s %s %s\n' "$f" "$s" "$m" "$t"
done; done; done | xargs -n4 -P4 sh -c '
  f=$0; s=$1; m=$2; t=$3
  nice -n 19 timeout 90 target/release/sat-solver --conflicts 60000 \
    --restart-reassignment-stats --seed "$s" --mode "$m" --target-phases "$t" -n "$f" \
    > "/tmp/trailreuse/seed-$s-$m-$t.log" 2>&1'
for t in stable off; do
  nice -n 19 timeout 90 target/release/sat-solver --conflicts 60000 \
    --restart-reassignment-stats --rephase-int 0 --target-phases "$t" -n "$f" \
    > "/tmp/trailreuse/no-rephase-$t.log" 2>&1
done
```

| Seed | switch target stable / off, propagations | stable-only target stable / off, propagations |
|---:|---:|---:|
| 0 | 255,203,886 / 107,623,074 | 244,711,004 / 315,535,716 |
| 1 | 278,959,205 / 102,641,986 | 252,199,583 / 330,035,471 |
| 2 | 301,271,064 / 93,169,705 | 55,752,240 SAT at 18,357 conflicts / 330,035,471 |
| 3 | 290,410,922 / 97,391,165 | 42,822,679 SAT at 15,047 conflicts / 330,035,471 |

Other entries reached 60,000 conflicts. `sat-solver` checks each SAT model against the original CNF. Seed can change local-search walks even with random branching disabled. With seed 0 and `--rephase-int 0` the switch-mode result **reverses**: target stable 92,120,561, target off 287,624,725 propagations, both at 60,000 conflicts. This is evidence of an interaction with the rephase/walk machinery, not evidence that either configuration wins in general.

Disabling walk but retaining rephasing changes the outcome again: target stable reaches model-checked SAT at 36,014 conflicts and 161,112,203 propagations, while off remains UNKNOWN at 60,000 conflicts and 96,823,432 propagations. These controls also reproduce the default and no-rephase propagation counts exactly with first-reassignment tracking disabled. Exact command:

```sh
f=/tmp/diag/ce4345ce697134021029c2686d5eb04c.cnf
for options in default no-walk no-rephase; do for t in stable off; do
  printf '%s %s %s\n' "$f" "$options" "$t"
done; done | xargs -n3 -P4 sh -c '
  f=$0; o=$1; t=$2
  case "$o" in no-walk) opt=--no-walk;; no-rephase) opt=--rephase-int=0;; *) opt=;; esac
  nice -n 19 timeout 90 target/release/sat-solver --conflicts 60000 $opt \
    --target-phases "$t" -n "$f" > "/tmp/trailreuse/control-$o-$t.log" 2>&1'
```

Correctness sweep on the 29 instances generated with the commands in `scripts/gen-dev-suite.sh`, directed to `/tmp/trailreuse/generated` instead of the repository:

```sh
TMPDIR=/tmp/trailreuse/bench-tmp nice -n 19 target/release/sat-bench run \
  --solver 'ours=target/release/sat-solver {input} {proof}' \
  --solver 'tracked=target/release/sat-solver --restart-reassignment-stats {input} {proof}' \
  --solver 'kissat=/tmp/sat-bench-review.epomTi/tools/bin/kissat -q {input} {proof}' \
  --instances /tmp/trailreuse/generated --timeout 60 --out /tmp/trailreuse/proof-suite.jsonl \
  --jobs 4 --proof-check --proof-timeout 60 \
  --drat-trim /tmp/sat-bench-review.epomTi/tools/bin/drat-trim \
  --cache-dir /tmp/trailreuse/cache --tag trailreuse
target/release/sat-bench summarize /tmp/trailreuse/proof-suite.jsonl
```

The summary reports zero wrong answers and no disagreements. Ours had 27 verified and 2 unknown/timeouts; tracked had 27 verified, 1 unknown and 1 proof-inconclusive; Kissat had 28 verified and 1 timeout. The tracked php-h10 proof checker printed `s TIMEOUT` at 60 seconds and is **not** a pass. A separate rerun with a longer proof limit verified it:

```sh
TMPDIR=/tmp/trailreuse/bench-tmp nice -n 19 target/release/sat-bench run \
  --solver 'tracked=target/release/sat-solver --restart-reassignment-stats {input} {proof}' \
  --instances /tmp/trailreuse/generated/php-h10.cnf --timeout 180 \
  --out /tmp/trailreuse/php-proof.jsonl --jobs 1 --proof-check --proof-timeout 600 \
  --drat-trim /tmp/sat-bench-review.epomTi/tools/bin/drat-trim \
  --cache-dir /tmp/trailreuse/cache --tag trailreuse-recheck
```

The rerun returned `unsat_proof_verified` and `s VERIFIED` after 81.18 seconds of checking; this is a separate result, not a retroactive change to the first run.


Kissat propagations (millions) and conflicts (thousands), `base / --chrono=false / --restartreusetrail=false / --target=0 / --target=2`; `S` = model-checked SAT, `U*` = unsat_unchecked, otherwise UNKNOWN. These are independent, potentially divergent search trajectories, not per-mechanism causal savings.

| Instance | base | no chrono | no reuse | target 0 | target 2 |
|---|---|---|---|---|---|
| ad9eb9 | 7.521 / 34.060 U* | 7.521 / 34.060 U* | 8.320 / 33.914 U* | 7.962 / 34.028 U* | 6.516 / 21.627 U* |
| 65138a | 31.407 / 60.000 | 30.544 / 60.000 | 39.472 / 60.002 | 33.415 / 60.001 | 32.212 / 60.002 |
| 02066c | 9.232 / 60.003 | 9.346 / 60.000 | 9.000 / 60.000 | 9.254 / 60.001 | 8.993 / 60.001 |
| ce4345 | 32.786 / 36.488 S | 39.590 / 60.001 | 44.686 / 60.001 | 34.674 / 46.056 S | 59.576 / 60.000 |
| 2d0c04 | 3.333 / 60.002 | 3.333 / 60.002 | 3.382 / 60.000 | 3.348 / 60.000 | 3.337 / 60.000 |
| cb2e8b | 2.690 / 60.000 | 2.690 / 60.000 | 2.959 / 60.000 | 2.650 / 60.001 | 2.783 / 60.002 |
| eddd68 | 8.950 / 60.002 | 8.950 / 60.002 | 9.007 / 60.000 | 9.004 / 60.000 | 9.063 / 60.000 |
| a38aff | 14.759 / 60.000 | 15.341 / 60.000 | 15.610 / 60.000 | 15.416 / 60.000 | 15.063 / 60.000 |

Kissat reports 226 chronological backtracks on ce4345 base, versus 0 without chrono; its three SAT-instance ablations do not solve within the limit, so the base's lower absolute propagation count is not a like-for-like 60k comparison. Kissat uses preprocessing, inprocessing, different decisions and learning; these ablations do not isolate a fix for our solver.

## Interpretation

The claimed stable-mode-specific overhead is not reproducible as a general rule: ce4345 stable-only actually performs fewer propagations with target phases enabled, while the switch-mode run does far more, including in later focused phases. The largest stable-only increases among the other instances here are 22.6% on 02066c and 13.8% on 65138a, not 2.5×; on others effects are modest or negative. A changed trajectory, including mode budgets in propagation/long-clause ticks and rephasing/walk, is a plausible explanation for the interaction; the present aggregate counters do not identify a unique causal mechanism or prove which repeated backjump assignments could be saved.

## Decision

Do not implement trail reuse or chronological backtracking on this evidence. Restarts directly account for too little work on ce4345 to address the observed gap, while chronological backtracking changes propagation, analysis and proof invariants and would require its own controlled experiment. Keep search defaults unchanged. Cheap per-mode backjump and restart counters remain available; first-reassignment tracking was removed because it added work in the assignment hot path.
