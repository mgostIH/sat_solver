# Robust-loss mechanism study

## Plan

Baseline: main `8b1b6f2`, Kissat 4.0.4; Ryzen 9 9950X. Study dev-race `157c7496` (multiplier, SAT), `0bc5a5c4` (unknown, SAT), and `37382b66` (xor-chain, UNSAT), using the original and renamed copies `sat-scramble seed=1..5` (polarities kept). Screen Kissat's default and leave-one-out options at 20 seconds, four concurrent local solver processes; these are exploratory shared-machine results, not locked wall-clock comparisons. Inspect Kissat pass and search counters, then transfer root-unit-complete simplified formulas in both directions and check models/proofs. Stop short of implementation if no small pass-specific mechanism is established; do not change defaults or run promotion gates.

Protocol amendment before classification: the director identified that the original five-of-five Kissat premise was based on repeated sessions on only two renamed copies. Classify each instance on copies `s3`, `s4`, and fresh `seed=11..15`, using `sat-bench run` with both solvers, 20 s wall timeout and four workers. SAT answers are model-checked; UNSAT without a proof is explicitly unchecked. At least six of seven Kissat successes is robust; otherwise report both solvers' rates and stop investigating that instance. A separate 16-job promotion gate ran during this work, so wall times can be inflated; conflict counts are preferable for comparisons.

## Seven-copy classification

The checked classification ran as:

```sh
sat-bench run --solver 'kissat=tools/bin/kissat -q {input}' \
  --solver 'ours=/home/dennis/Desktop/Coding/sat_solver/target/release/sat-solver -q {input}' \
  --instances /tmp/RobustGap/fresh --timeout 20 --jobs 4 \
  --out /tmp/RobustGap/classify.jsonl --tag RobustGap-classify
```

The native executable in this first invocation was subsequently identified as stale: unlike main it lacks `--congruence`. Its native outcomes are not evidence about current main. Repeating the native arm with `/tmp/review-bins/eqfix-merge` (SHA-256 `3f8f141c…`, byte-identical to `main-7dbadb2` according to the director), two workers, same inputs and 20-second wall timeout, yielded 0/7 for each instance. Raw records: `/tmp/RobustGap/classify-current.jsonl`. Kissat results are unaffected.

| Input | Kissat | Current native binary | Classification |
|---|---:|---:|---|
| `157c7496` | 7/7 SAT verified | 0/7 | robust |
| `0bc5a5c4` | 2/7 SAT verified | 0/7 | order-dependent |
| `37382b66` | 7/7 UNSAT unchecked | 0/7 | robust; seven separately checked proofs below |

For `0bc5a5c4`, Kissat verified seeds 11 and 12 and timed out on seeds 3, 4, 13, 14 and 15; the current native binary timed out on all seven. Its mechanism is not established, and the amended protocol stops investigation of this order-dependent instance. These timings were shared with the promotion run and the 20-second threshold is affected by contention; no general performance claim follows.

All seven XOR-chain inputs were subsequently run with `sat-bench run --solver 'kissat=tools/bin/kissat -q {input} {proof}' --instances /tmp/RobustGap/fresh/37382b66 --timeout 40 --jobs 2 --proof-check --proof-timeout 120 --out /tmp/RobustGap/proofs.jsonl`: all seven verdicts were `unsat_proof_verified`.

Persisted raw JSONL: [first classification](2026-11-23-RobustGap-classify.jsonl), [current native classification](2026-11-23-RobustGap-classify-current.jsonl), and [checked proofs](2026-11-23-RobustGap-proofs.jsonl). Formula copies and exploratory logs remain under `/tmp/RobustGap`.

## Kissat's own account

`tools/bin/kissat -v -s -n --time=20 INPUT`, original and copies 1–2, concurrently with other jobs. These are separate exploratory runs without models/proofs; checked results are above. Neither lucky nor walking reports finding a solution. The mode is the last mode-switch message before termination.

| Input | Order | Conflicts | Sweep equivalences | Substituted | BVE eliminated | XOR gates extracted, accumulated | Walks | Final mode |
|---|---|---:|---:|---:|---:|---:|---:|---|
| multiplier | original | 44,661 | 1,581 | 725 | 8,169 | 156,067 | 2 | focused |
| multiplier | s1 | 10,004 | 1,149 | 695 | 0 | 85,206 | 1 | focused |
| multiplier | s2 | 10,017 | 493 | 569 | 0 | 85,479 | 1 | focused |
| xor-chain | original | 133,671 | 4,181 | 6,124 | 1,369 | 483 | 4 | stable |
| xor-chain | s1 | 136,631 | 3,986 | 5,718 | 1,324 | 495 | 4 | stable |
| xor-chain | s2 | 142,806 | 4,150 | 6,163 | 1,389 | 504 | 4 | stable |

XOR counts are accumulated over closure rounds and include alternative gate output choices; they are not distinct input parity equations. An independent input scan of s1 found 70 distinct complete parity encodings, each with two inputs (three variables per constraint), and none of input arity 3 or 4.

## Leave-one-out screening

`tools/bin/kissat -s -n --time=20 OPTION INPUT` on renamed copies 1–5, up to four simultaneous processes without a lock while a promotion gate ran. These are process-time-limited exploratory runs, not controlled wall timings. `S` is a SAT claim, `U` an **unchecked** UNSAT claim, `T` unknown at the time limit; numbers are conflicts, in copy order. The classification SAT models and the seven separate UNSAT proofs above are checked, but these individual ablation outcomes were not. Full output is under `/tmp/RobustGap/<prefix>/<option>-sN.log`.

| Instance / Kissat option | s1 | s2 | s3 | s4 | s5 |
|---|---:|---:|---:|---:|---:|
| multiplier default | S10004 | S10017 | S79439 | S7130 | S10003 |
| multiplier `--stable=0` | S119723 | S91061 | S86640 | S20335 | S74381 |
| multiplier `--stable=2` | T135091 | T150300 | S11871 | T173092 | S19608 |
| multiplier `--probe=false` | S63713 | S127552 | S12362 | S19394 | S9982 |
| multiplier `--congruence=false` | S117254 | S10043 | S87904 | S61569 | S93571 |
| multiplier `--sweep=false` | S10201 | S10002 | S10001 | S10013 | S10000 |
| xor-chain default | U136631 | U142806 | U141416 | U163142 | U143277 |
| xor-chain `--probe=false` | T383243 | T504733 | T475538 | T389753 | T490319 |
| xor-chain `--sweep=false` | T498793 | T578955 | T456173 | T586713 | T512765 |
| xor-chain `--congruence=false` | U135464 | U141560 | U142569 | U173090 | U152793 |
| xor-chain `--eliminate=false` | U209949 | U210533 | U198846 | U210265 | U210295 |
| xor-chain `--factor=false` | U468645 | U308680 | U412972 | U373983 | U448562 |

The remaining switches screened were `--walkeffort=0`, `--chrono=false`, `--randec=false`, `--vivify=false`, `--vivifyirr=0`, `--substitute=false`, `--bumpreasons=false`, `--target=0`, `--phase=false`, `--tier1=1 --tier1relative=0`, `--tier2=2 --tier2relative=0`, `--reluctant=false`, `--minimize=false`, `--shrink=0`, plus all simplification passes disabled with `--simplify=true --preprocess=false --eliminate=false --vivify=false --sweep=false --congruence=false --factor=false --probe=false --substitute=false --backbone=0 --transitive=false`. For multiplier `--eliminate=false` and tier2 each timed out only on s3; the remaining single-switch runs solved 5/5. For xor-chain every completed other single-switch run solved 5/5 unchecked. The all-passes-off configuration timed out on multiplier s1–s2 and solved s3–s5; xor-chain timed out on all five.

**Multiplier mechanism not found.** Forcing stable-only loses 3/5, and focused-only raises conflicts substantially on several orders; probing and congruence also have order-dependent impacts, but removing sweeping does not prevent any of the five solves. This is not evidence that one missing pass alone explains the gap; compare the interaction of mode switching, probing, phases and search before changing the solver.

**Xor-chain mechanism.** Sweep is necessary to Kissat's observed short solution on all five orders: disabling it or the parent probing scheduler times out on all five; disabling congruence hardly changes conflicts, and BVE off increases them only about 1.3–1.5×. Factoring helps by around 2.2–3.4× but is not sufficient to account for sweep's effect. Its 495–528 accumulated XOR gate extractions have zero XOR matches on these five default runs: the evidence points to semantic sweeping, not congruence or a demonstrated need for Gaussian elimination. Substitution is not individually necessary: on s1 `--substitute=false` still solves at 141,542 conflicts, with 13,686 accumulated sweep equivalences, zero substitutions and 6,643 BVE-eliminated variables, versus 3,986 / 5,718 / 1,324 in the default. A useful next change would target the coverage and scheduling of native sweeping, after like-for-like counters and formula transfer identify the missing coverage.

## Current native pass counters

For comparison, `/tmp/review-bins/eqfix-merge --time-limit 12 --congruence` and separately `--sweep` were run on the same five renamed xor-chain inputs; these stop at a time limit and do not have the same conflict trajectory as Kissat. Native congruence extracted exactly 168 XOR gate representations and matched 0 on each order, versus Kissat's cumulative 495/504/489/522/528 extracted and 0 matched. Native sweep found 1,212/1,079/1,751/2,047/1,690 equivalences and 18/14/19/38/26 units; the corresponding Kissat defaults found 3,986/4,150/4,273/3,995/4,542 sweep equivalences by termination. The native runs ended UNKNOWN at 222,048/211,298/363,516/372,521/360,015 conflicts. These are different amounts of time and search work, not a matched-budget parity comparison; the low native extraction count alone does not prove missing XOR support. The seven-copy checked classification above confirms the default gap, not that `--sweep` or `--congruence` has been proof-checked.

On multiplier the same native `--sweep` runs found 411/367/499/316/282 equivalences and returned three CLI-model-verified SAT answers (s1, s3, s5); `--congruence` returned UNKNOWN on all five and counted 28,812/28,815/28,791/28,824/28,812 XOR gate representations, with zero XOR merges. This opt-in sweep outcome is a promising lead, not proof that Kissat uses the same route: Kissat itself still solves all five when sweep is off. The 12-second native runs have different trajectories and occurred under mixed load, so the counts do not measure equivalent effort.

Multiplier matching native variants (`--mode focused`, `--mode stable`, and `--no-probe`) were each run on all five copies, one solver at a time, at a 10-second internal limit. All 15 returned UNKNOWN. Conflict counts in s1–s5 order were focused 25,982/14,476/13,505/29,721/20,226; stable 28,026/25,060/19,342/25,594/23,660; no-probe 34,462/30,474/27,357/26,685/23,625. Probe rounds were 3–5 with the mode variants and zero with `--no-probe`. As these search trajectories and limits differ from Kissat's, the table does not identify the multiplier gap's mechanism.

## Simplified-formula transfer

The root-unit-complete `/tmp/satgap3/reference/build/kissat` writer (its `krite.c` prints each `solver->units` literal) was stopped at 10,000 conflicts with `--eliminate=false --substitute=false --factor=false` and `-o DUMP`; these restrictions prevent the experiment from attributing Kissat's full default simplification to the transfer. The resulting dump went to `/tmp/review-bins/eqfix-merge --time-limit 15 -n DUMP`. Conversely, the native solver exported with `--write-simplified`, using `--sweep` for xor-chain and defaults for multiplier; Kissat then ran `--simplify=false --preprocess=false --lucky=false --time=15 -s -n` on the export. The native exporter captures preprocessing only, not the subsequent search or learned clauses. Runs initially used two workers and the remainder one; shared-machine CPU limits are not clean wall-clock comparisons.

| Input / transfer | s1 | s2 | s3 | s4 | s5 |
|---|---:|---:|---:|---:|---:|
| xor-chain reference → native | T298271 | T261842 | T431128 | T447308 | T412343 |
| xor-chain native → reference | T402352 | T397713 | T392863 | T387062 | T359343 |
| multiplier reference → native | T30312 | S66007 | T34123 | T26648 | T30673 |
| multiplier native → reference | S3374 | T101091 | S10016 | S84101 | S10037 |

Here `T` is UNKNOWN at the receiving solver's limit and `S` is a SAT claim **about the dump only**, not a model checked against the original; model reconstruction information is not transferred. These results do not establish which side's full formula or search decides either instance: the reference dump disables three relevant transformations and the native dump precedes later inprocessing. They do show that Kissat's early, restricted xor-chain formula does not by itself make native search solve within the limit, and its search with inprocessing off does not solve our initial swept formula within the limit. Compare later unrestricted dumps before concluding formula versus search.

For xor-chain a second transfer retained **all default Kissat passes**: `/tmp/satgap3/reference/build/kissat -n --conflicts=100000 -o DUMP INPUT`, then `/tmp/review-bins/eqfix-merge --time-limit 20 -n DUMP`, one solver process at a time. Kissat wrote all five dumps at 100,000 or 100,001 conflicts; native search returned UNSAT on all five at 183,803 / 203,976 / 159,732 / 314,207 / 150,032 conflicts. These transfer UNSAT claims were initially unchecked; the dumped formula's separate proof checks are reported below. This strengthens the formula-side explanation: unlike either the original formula or the early restricted dumps, Kissat's later fully inprocessed formula becomes soluble by native search. It does not pinpoint which of sweep's learned clauses, substitutions, BVE or factoring creates the benefit, nor measure what native search would do if run longer on the other formulas.

Each of the five dumps was separately solved with `/tmp/review-bins/eqfix-merge {input} {proof}` through `sat-bench run --proof-check --timeout 30 --proof-timeout 120 --jobs 1`; all five were `unsat_proof_verified` against the canonicalized **dump** ([records](2026-11-23-RobustGap-transfer-proofs.jsonl)). The separately verified original-input proofs are above. The transfer proof alone is not a proof of equivalence between original and dumped formulas.
