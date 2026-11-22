# 2026-11-22: block-UIP shrinking and LBD tiers

## Question

Do block-UIP shrinking and recently-used retention for intermediate-LBD clauses reduce learnt-clause length and propagation effort on the eight diagnostic instances?

## Method

The baseline is the worktree based on `73fea64`, with shrinking off and `--tier1 2 --tier2 2`. That reproduces the old one-reduction use protection for all non-core clauses. The other arms toggle `--shrink` and `--tier2 6` independently; all use seed 0 and otherwise identical defaults. A tier-2 conflict-analysis use gives two reductions' protection instead of one. Dynamic LBD improvement promotes clauses immediately. This is not an exact reimplementation of Oh's core/local experiment.

Single-threaded solvers ran four at a time with `nice -n 19` on the Ryzen 9 9950X under concurrent benchmark load. The fixed limit is 100,000 conflicts, with external timeout 150 s. Exact command template (each hash is the corresponding `/tmp/diag/<hash>.cnf`):

```sh
/usr/bin/time -f '%e' timeout 150 nice -n 19 target/release/sat-solver --conflicts 100000 --no-model OPTIONS /tmp/diag/HASH.cnf
# base:   --no-shrink --tier1 2 --tier2 2
# shrink: --shrink    --tier1 2 --tier2 2
# tiers:  --no-shrink --tier1 2 --tier2 6
# both:   --shrink    --tier1 2 --tier2 6
```

Runs were distributed with `xargs -P4`; outputs and wall times are in `/tmp/shrink/100k/`. Average learnt length is `learnt_literals / (learnt_clauses + learnt_units)`; propagation/conflict uses the reported cumulative counters. The stats now also expose `learnt_literals_raw` (before shrinking), `learnt_literals_shrunk` (after shrinking, before minimization), `learnt_lbd_sum`, and `shrunken_blocks`; `learnt_literals` remains the final learned total. These are exploratory, single-seed measurements; CPU contention and search-path chaos preclude headline runtime claims. Existing diagnostic Kissat 4.0.4 `-s` logs (`/tmp/diag/*.kissat`) report clauses learned, but not total learned literals or an average learned-clause length, so that quantity cannot be reconstructed from them.

## Results

Each cell is **average learnt length / propagations per conflict / conflicts / wall seconds**. Except the noted SAT result, all stopped at the limit without a verdict. The four known UNSAT inputs in this table are only identified by the earlier diagnosis; no new UNSAT verdict is claimed here.

| instance | base | shrink only | tiers only | both |
|---|---:|---:|---:|---:|
| ad9eb96 (UNSAT) | 46.6 / 369 / 100000 / 4.81 | 37.9 / 360 / 100000 / 4.71 | 38.9 / 395 / 100000 / 4.60 | 32.2 / 358 / 100000 / 4.41 |
| 65138a (UNSAT) | 51.7 / 791 / 100000 / 4.97 | 16.3 / 370 / 100000 / 2.53 | 51.1 / 778 / 100000 / 6.57 | 19.2 / 451 / 100000 / 2.12 |
| 02066c (UNSAT) | 29.5 / 156 / 100000 / 1.89 | 28.7 / 149 / 100000 / 1.99 | 31.3 / 159 / 100000 / 2.06 | 29.2 / 146 / 100000 / 1.96 |
| ce4345 (SAT) | 64.8 / 4800 / 100000 / 52.78 | 55.3 / 5883 / 78005 / 46.99 (SAT) | 66.5 / 4534 / 100000 / 29.90 | 55.3 / 5884 / 100000 / 62.77 |
| 2d0c04 (SAT) | 25.9 / 53 / 100000 / 2.08 | 25.4 / 53 / 100000 / 1.93 | 26.1 / 53 / 100000 / 2.00 | 25.9 / 53 / 100000 / 2.02 |
| cb2e8b (UNSAT) | 57.1 / 16 / 100000 / 2.01 | 16.4 / 12 / 100000 / 0.46 | 59.2 / 16 / 100000 / 2.25 | 15.4 / 12 / 100000 / 0.45 |
| eddd68 (SAT) | 34.2 / 102 / 100000 / 3.72 | 25.0 / 101 / 100000 / 3.15 | 34.0 / 101 / 100000 / 4.16 | 25.4 / 102 / 100000 / 3.00 |
| a38aff (SAT) | 47.4 / 104 / 100000 / 3.53 | 16.7 / 100 / 100000 / 1.37 | 48.7 / 105 / 100000 / 2.98 | 16.6 / 99 / 100000 / 1.37 |

The SAT solver checks its own model against the original input. SAT-run comparisons at different conflict counts do not control for search-path divergence.

For completion attempts on the four UNSAT-family inputs, we ran each arm with
the same options, four jobs concurrently, using:

```sh
/usr/bin/time -f '%e' timeout 170 nice -n 19 target/release/sat-solver \
  --time-limit 150 --no-model OPTIONS /tmp/diag/HASH.cnf
```

Cells give result / conflicts / wall seconds. `U*` means the solver printed
UNSAT **without a proof check** (`unsat_unchecked`), not verified evidence;
`?` is a solver timeout. Wall times are load-sensitive.

| instance | base | shrink only | tiers only | both |
|---|---:|---:|---:|---:|
| ad9eb96 | U* / 741907 / 58.07 | U* / 612512 / 40.13 | U* / 695431 / 53.02 | U* / 622139 / 39.84 |
| 65138a | U* / 888413 / 115.57 | U* / 103770 / 2.87 | U* / 831679 / 108.95 | U* / 162999 / 4.48 |
| 02066c | ? / 1810828 / 150.00 | ? / 2052111 / 150.00 | U* / 1484765 / 142.37 | ? / 1971802 / 150.00 |
| cb2e8b | U* / 1395923 / 140.66 | ? / 15051997 / 150.01 | ? / 1578265 / 150.00 | ? / 14338522 / 150.01 |

The cb2e8b completion regression despite smaller clauses is a major risk;
the timeout runs have no completion conflict count. Raw outputs and timing
files are under `/tmp/shrink/unsat/`.

### cb2e8b follow-up

Debug assertions check that the asserting literal is the only current-level
literal, all clause literals are false, other levels are lower, backjump is
the maximum remaining level, scratch marks are cleared, and LBD and epoch
stamps match an independent recount. `level_stamp` uses epochs rather than
clearing the whole array. This run completed 200,000 conflicts without an
assertion failure (9.81 s):

```sh
CARGO_BUILD_JOBS=4 nice -n 19 cargo build -p sat-cli
nice -n 19 target/debug/sat-solver --shrink --conflicts 200000 \
  --tier1 2 --tier2 2 --no-model /tmp/diag/cb2e8b7fada420c5046f587ea754d052.cnf
```

At 500,000 conflicts, seed 0, using the same input and tier limits:

```sh
nice -n 19 target/release/sat-solver --conflicts 500000 --no-model \
  --tier1 2 --tier2 2 --no-shrink /tmp/diag/cb2e8b7fada420c5046f587ea754d052.cnf
# Repeat with --shrink instead of --no-shrink.
```

| arm | learnt length | learnt LBD | propagations/conflict | decisions/conflict | learnt units | reductions | deleted learnts |
|---|---:|---:|---:|---:|---:|---:|---:|
| off | 60.19 | 45.48 | 18.12 | 1.297 | 0 | 51 | 447647 |
| on | 18.26 | 15.25 | 12.42 | 1.286 | 0 | 51 | 450547 |

LBD is `learnt_lbd_sum / (learnt_clauses + learnt_units)`. These are different
search paths, not paired clauses. With shrinking, nearly every surviving
literal occupies a distinct decision level; this may be poorer reasoning for
this family despite lower propagation cost [INFERENCE].

Two additional seeds used the same binary and input with `--time-limit 150`,
`--seed 1` or `--seed 2`, and each shrink option; four processes ran
concurrently under `nice -n 19`. Every run returned UNKNOWN, not UNSAT:

| seed | off conflicts / seconds / units | on conflicts / seconds / units |
|---|---:|---:|
| 1 | 1664348 / 150.01 / 1 | 10999835 / 150.01 / 0 |
| 2 | 1284098 / 150.01 / 2 | 14154390 / 150.01 / 0 |

Thus the earlier apparent completion regression is one of three baseline
seeds versus zero of three shrink seeds, not a reproducible baseline solve.
The invariant checks and proof sweeps found no correctness failure, but they
do not prove the cause of the changed search trajectory. Raw logs:
`/tmp/shrink/clique/`.

Correctness sweep with shrinking enabled (the then-default) on the 29 generated
dev instances (the repository's generator parameters, generated under `/tmp/shrink/generated`) used:

```sh
TMPDIR=/tmp/shrink nice -n 19 target/release/sat-bench run \
  --solver 'default=target/release/sat-solver {input} {proof}' \
  --solver 'kissat=/tmp/shrink/kissat/build/kissat -q {input} {proof}' \
  --instances /tmp/shrink/generated --timeout 60 --proof-check \
  --proof-timeout 60 --drat-trim /tmp/shrink/drat-trim-bin --jobs 4 \
  --cache-dir /tmp/shrink/cache --out /tmp/shrink/generated-default.jsonl
nice -n 19 target/release/sat-bench summarize /tmp/shrink/generated-default.jsonl
```

Shrinking enabled: 27 verified (16 SAT models, 11 UNSAT proofs), 2 solver timeouts
(php-h10 and tseitin-unsat-v100), zero wrong. Kissat: 28 verified, one timeout
(tseitin-unsat-v100), zero wrong; no disagreements. A timeout is not a pass.

After selecting the final defaults (shrinking off, tier2=2), the same command
was repeated with `--out /tmp/shrink/generated-final.jsonl`. Default had
27 verified (16 SAT, 11 UNSAT), zero wrong, one solver timeout
(tseitin-unsat-v100), and one **inconclusive** proof (php-h10: drat-trim
printed `s TIMEOUT`); neither timeout counts as a pass. Kissat had 28 verified,
one solver timeout, zero wrong, and no disagreements.

The other three shrink/tier combinations were spot-checked on four UNSAT
generated inputs. All 12 proofs were verified, with no timeouts or wrong
answers:

```sh
TMPDIR=/tmp/shrink nice -n 19 target/release/sat-bench run \
  --solver 'base=target/release/sat-solver --no-shrink --tier1 2 --tier2 2 {input} {proof}' \
  --solver 'tiers=target/release/sat-solver --no-shrink --tier1 2 --tier2 6 {input} {proof}' \
  --solver 'both=target/release/sat-solver --shrink --tier1 2 --tier2 6 {input} {proof}' \
  --instances /tmp/shrink/generated/php-h7.cnf /tmp/shrink/generated/php-h8.cnf \
    /tmp/shrink/generated/tseitin-unsat-v40.cnf /tmp/shrink/generated/tseitin-unsat-v60.cnf \
  --timeout 60 --proof-check --proof-timeout 60 --drat-trim /tmp/shrink/drat-trim-bin \
  --jobs 4 --cache-dir /tmp/shrink/cache --out /tmp/shrink/generated-spot.jsonl
nice -n 19 target/release/sat-bench summarize /tmp/shrink/generated-spot.jsonl
```

## Interpretation

Shrinking alone reduced average final learnt length on all eight inputs, dramatically on 65138a, cb2e8b, and a38aff; reductions on 02066c and 2d0c04 were small. Shrinking raised propagations/conflict on ce4345 even as clause length fell. Tier-2 protection alone had mixed effects, including more propagation on ad9eb96 and little benefit elsewhere; the measurements do not support enabling it by default. Times are included only as exploratory context.

## Seeded A/B on `dev` (added after the decision above)

```sh
B=/tmp/ab-bins/main-shrink   # main at 8151fb8
REPEAT=3 scripts/ab.sh --full "base=$B -q --seed {seed} {input}" "shrink=$B -q --shrink --seed {seed} {input}" \
  "tiers=$B -q --tier2 6 --seed {seed} {input}" "both=$B -q --shrink --tier2 6 --seed {seed} {input}"
```

80 instances, 100 s, 16 jobs, seeds 0–2; raw: `runs/ab-dev-20261122T151431Z.jsonl`.

| Arm | Solved per seed | Total of 240 | SAT | UNSAT | PAR-2 all / SAT / UNSAT (s) |
|---|---|---:|---:|---:|---|
| base | 34, 36, 40 | 110 | 72 | 38 | 124.3 / 116.0 / 137.3 |
| shrink | 40, 39, 40 | 119 | 84 | 35 | 116.9 / 102.5 / 139.6 |
| tiers | 35, 39, 38 | 112 | 77 | 35 | 121.7 / 109.7 / 140.6 |
| both | 39, 42, 39 | 120 | 84 | 36 | 116.1 / 103.4 / 136.1 |

Instance-seed pairs solved by only one arm:

| Status | both ahead | base ahead | shrink ahead | base ahead (vs shrink) |
|---|---:|---:|---:|---:|
| SAT | 18 | 6 | 17 | 5 |
| UNSAT | 5 | 7 | 3 | 6 |

- Consistent losses and gains over all 3 seeds: c76f3c6c (UNSAT) went from 3/3 to 0/3 under both shrinking arms, while ec84eecb went from 1/3 to 3/3.
- cb2e8b, the single-seed concern above, was solved only by base with seed 2 (93 s); every other run timed out at 100 s.

## Decision

Superseded by the seeded A/B: shrinking and `tier2 = 6` are now on by default ("both" arm: +10 solved over 240 runs, PAR-2 −8.2 s). The gain is on SAT instances; UNSAT is roughly neutral (36 vs 38), so check c76f3c6c when tuning shrinking. The first decision, kept for the record: shrinking stayed opt-in because cb2e8b's seed-0 baseline finished while shrinking timed out, and tier2 defaulted to tier1.
