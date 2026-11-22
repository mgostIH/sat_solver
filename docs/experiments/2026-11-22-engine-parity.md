# Core-engine parity with plain Kissat

## Setup

The reference is Kissat 4.0.4 with `--simplify=false --preprocess=false --lucky=false`; shrinking, minimization, eager subsumption, on-the-fly strengthening, restarts, both modes and chronological backtracking remain enabled. The baseline is the rebased `core` branch at `d720f3c`, with `--no-subsume --no-vivify` and no other inprocessing. Non-proof UNSAT results are **unsat_unchecked**. The machine is a Ryzen 9 9950X under shared load; solver processes ran at `nice -n 19` with at most six concurrently. These are deterministic-work comparisons, not wall-time claims. Scratch logs are in `/tmp/engine-parity/` and are ephemeral.

Fixed-conflict commands used seed 0 and `--conflicts 20000` or `--conflicts 100000` for ours, `--conflicts=N -s` for Kissat. Kissat occasionally overshoots by up to three conflicts. At 20k neither engine finished these instances.

## Divergence, ranked

1. **Focused restarts:** the dominant policy difference. Below, each cell is focused share of all conflicts / focused actual restarts per 1,000 focused conflicts / stable actual restarts per 1,000 stable conflicts. Our forced mode/rephase restarts are excluded. Kissat values are reconstructed from the paired mode-entry and mode-exit progress rows; their counts sum to the final totals.

| Instance | Ours | Kissat |
|---|---:|---:|
| 65138a | 56.7% / 0.44 / 0.46 | 60.4% / 65.1 / 0.63 |
| 02066c | 50.4% / 5.16 / 0.50 | 42.1% / 289.1 / 0.60 |
| ad9eb9 | 39.9% / 3.51 / 0.50 | 47.1% / 154.2 / 0.57 |
| cb2e8b | 57.0% / 2.37 / 0.46 | 54.5% / 133.9 / 0.55 |

Kissat `src/restart.c:14–47` checks `fast >= 1.1 * slow` after an interval initially of one conflict, subsequently `floor(log10(restarts + 9))`; `src/smooth.c:5–65` uses bias-corrected exponential averages with windows 33 and 100000. Our default uses 32 and 4096, a 1.25 margin, and a minimum 50 conflicts. Both stable policies use a 1024-conflict reluctant/Luby base, though the surrounding schedules differ. Kissat reuses a high-priority decision prefix (`src/restart.c:52–106`). Kissat's focused mode uses conflicts and its stable mode uses a tick budget tied to the preceding focused phase (`src/mode.c:69–100`); our initial focused phase uses conflicts then both modes use doubling tick budgets. Mode shares are not consistently stable-heavy at 20k.
2. **Learnt database/reduction:** at 20k ours performs 6 reductions versus Kissat 9. Kissat retains 7,695–9,543 redundant clauses on the four instances; our raw learnt and deletion counters cannot be directly subtracted when root simplification also deletes original clauses. Kissat uses dynamically recomputed glue tiers (`src/tiers.c:6–51`); ours uses fixed tiers. This is a plausible but unisolated search-quality difference.
3. **Chronological backtracking:** Kissat uses it for only 34, 20, 1 and 0 conflicts, respectively, in the four 20k runs. It is unlikely to explain the large common restart discrepancy by itself.

At 20k, ours/Kissat propagations per conflict are 442/687 (65138a), 131/207 (02066c), 306/336 (ad9eb9), and 12.1/12.5 (cb2e8b). At 100k they are 451/564, 146/194, 358/357 and 12.1/12.2, respectively. These trajectories **do not** support the initial hypothesis that ours consistently propagates 4–6 times more per conflict. The earlier plain ablation also disabled shrinking, so it is not this learning-enabled reference.

## Instruction counts and sampled hot symbols

`nice -n 19 perf stat -x, -e instructions:u,cycles:u` ran the same frozen baseline and Kissat commands, including parsing. Instructions per conflict / per propagation / cycles per instruction:

| Instance | Limit | Ours | Kissat |
|---|---:|---:|---:|
| 65138a | 20k | 199510 / 451 / 0.548 | 229637 / 334 / 0.557 |
| 65138a | 100k | 240594 / 534 / 0.664 | 228257 / 405 / 0.677 |
| 02066c | 20k | 105522 / 806 / 0.785 | 125900 / 608 / 1.004 |
| 02066c | 100k | 158555 / 1086 / 0.961 | 168135 / 867 / 0.970 |
| ad9eb9 | 20k | 201962 / 661 / 0.773 | 210772 / 628 / 0.754 |
| ad9eb9 | 100k | 291590 / 814 / 0.809 | 272673 / 763 / 0.825 |
| cb2e8b | 20k | 38444 / 3188 / 0.540 | 47077 / 3770 / 0.556 |
| cb2e8b | 100k | 43077 / 3559 / 0.519 | 65948 / 5385 / 0.406 |

Different trajectories and user-space-only counts limit causal interpretation; cycle counts are sensitive to shared execution and frequency. At 100k on 65138a, `perf record -e cycles:u -F 199` sampled 634/619 events for ours/Kissat. Ours: propagate 76.61%, inlined `solve_with_assumptions` 14.65%, `cancel_until` 4.65%, heap sift 1.25%, shrink sorting 1.19%, recursive minimization 0.46%, reduction sorting 0.32%, other 0.87%. Rust inlining prevents a reliable full split of analyze, reduce, restart and decision costs from the enclosing solve symbol. Kissat: propagation 73.78%, shrink 4.30%, deduction 4.21%, analyze 1.88%, minimization 0.69%, learn 1.06%, reduce 0.33%, bump 3.34%, backtrack 2.87%, explicit decide 0.34%, other about 7.2%. Symbol attribution and sampling noise make these approximate, not whole-pipeline timings.

## Opt-in focused restarts

`--kissat-restarts` implements Kissat's focused trigger, interval and mode-specific bias-corrected averages. Its glue sample is the number of distinct non-UIP levels in the raw first-UIP clause, before minimization and shrinking (`src/deduce.c:51–67`, `src/learn.c:193–200`). A restart retains the prefix whose decisions outrank the next unassigned variable; empty assumption levels stop reuse. Root-only mode switches, rephasing and inprocessing still take precedence and force a root backtrack in this solver, so the complete surrounding engine is not identical to Kissat. The flag is off by default.

At 20k, the opt-in focused restart rates per 1,000 focused conflicts are 12.2, 315, 169 and 89.8 on 65138a, 02066c, ad9eb9 and cb2e8b, versus Kissat 65.1, 289, 154 and 133.9. Three of four are within approximately 1.5×; 65138a is not. Combining the flag with `--focused-vmtf --bump-reasons` gives 5.86, 310, 184 and 72.6, respectively. These are different trajectories; the trigger parameters have not been tuned to force a rate match.

### Glue diagnostic

On 65138a, trace instrumentation recorded raw non-UIP glue at conflicts 10,000–19,999, seed 0. It was removed from the shipping binary. Kissat recorded 9,941 samples, rather than 10,000, because not every conflict calls its learned-clause update. Lag-1 correlation pairs only adjacent conflict numbers, not samples separated by gaps.

| Engine / mode | Samples | Mean | Population SD | Lag-1 correlation |
|---|---:|---:|---:|---:|
| ours, all | 10000 | 14.866 | 8.643 | 0.562 |
| Kissat, all | 9941 | 13.895 | 7.868 | 0.793 |
| ours, focused | 6302 | 12.972 | 5.467 | 0.448 |
| Kissat, focused | 5907 | 8.485 | 2.862 | 0.652 |

Kissat's focused glue is lower and more persistent in this window; that is consistent with different EMA-trigger behavior but does not establish causality. In focused-only mode, at 20k, ours alone / combined / Kissat have 610 / 318 / 1311 actual restarts.

## Seeded conflict outcomes

Fifteen easy UNSAT dev-race instances were selected from distinct families because both baseline engines finished at seed 0 within 120 seconds; this is an explicitly easy, Kissat-calibrated and solver-screened cohort, not a representative benchmark. All four arms finished all 45 instance-seed cases within 120 seconds. Each number is an **unchecked** UNSAT solve. The base, restart and combined commands use the frozen binary with `--no-subsume --no-vivify --seed S`; restart adds `--kissat-restarts`, combined adds `--kissat-restarts --focused-vmtf --bump-reasons`. Kissat uses the reference flags above and `--seed=S`. Each cell is base / restart / combined / Kissat conflicts; many of our seed trajectories are identical.

| Hash | Family | Seed 0 | Seed 1 | Seed 2 |
|---|---|---:|---:|---:|
| 0928111a3d5d5ce05dffb83cb5982eba | cover | 27 / 27 / 33 / 28 | 27 / 27 / 33 / 28 | 27 / 27 / 33 / 28 |
| 10f58658725d26a71262cd04f3088a1d | fpga-routing | 3028 / 2515 / 2619 / 1633 | 3028 / 2515 / 2619 / 5814 | 3028 / 2515 / 2619 / 2016 |
| 19b53b597955dd41aa4d12a87d127daf | software-verification | 2358 / 2149 / 2794 / 3085 | 2358 / 2149 / 2794 / 2327 | 2358 / 2149 / 2794 / 2312 |
| 1f679d620f0051c9d9855375a9f0e11a | testpattern-generation | 33 / 33 / 39 / 23 | 33 / 33 / 39 / 23 | 33 / 33 / 39 / 23 |
| 43e1cc469be3087b024dc0b5f4b01d5c | random | 514 / 514 / 633 / 608 | 514 / 514 / 633 / 596 | 514 / 514 / 633 / 619 |
| 4a208e84509d3715094eed49ff3b5ec3 | random-modularity | 1700 / 1739 / 396 / 628 | 1700 / 1739 / 396 / 673 | 1700 / 1739 / 396 / 685 |
| 58e73745a4af8955a05855fb416bc1a7 | battleship | 70297 / 58859 / 73950 / 77262 | 71132 / 66497 / 83915 / 81189 | 68668 / 60650 / 79816 / 72939 |
| 66e6fea602d9a483b22f2f25c37ff514 | bounded-model-checking | 34173 / 35892 / 41932 / 47301 | 34444 / 37283 / 39590 / 36766 | 34340 / 35802 / 41279 / 44699 |
| 988603bd72158a0c8491d29b7c62c04e | parity-games | 2 / 2 / 2 / 2 | 2 / 2 / 2 / 2 | 2 / 2 / 2 / 2 |
| 9c34300615109a8f111055a9b48c13d6 | coloring | 2136 / 2006 / 1368 / 1361 | 2136 / 2006 / 1368 / 1618 | 2136 / 2006 / 1368 / 1434 |
| d971241ca861121371d20be1d61c15a3 | p-center | 5 / 5 / 8 / 4 | 5 / 5 / 8 / 4 | 5 / 5 / 8 / 4 |
| d9ffb5e2585e6ce8991d8772b7c46e90 | theorem-proving | 19960 / 26691 / 8441 / 7538 | 21881 / 22989 / 8441 / 6741 | 20644 / 29616 / 8441 / 8061 |
| e8f7859ed126c7d3ba82d745caf7c329 | fdmus | 13614 / 12894 / 10967 / 12962 | 14029 / 13114 / 10867 / 11312 | 14029 / 13150 / 10909 / 13508 |
| eef281381e71f6dc93955d44a380b9bb | miter | 808 / 718 / 657 / 887 | 808 / 718 / 657 / 889 | 808 / 718 / 657 / 879 |
| fd9ff36f9967a3a4f3cd6641985cf651 | modcircuits | 2727 / 1388 / 2655 / 3035 | 2727 / 1388 / 2655 / 3383 | 2727 / 1388 / 2655 / 4088 |

The geometric mean conflicts versus Kissat over these 45 pairs is 1.160× base, 1.085× restart and 1.021× combined. Relative to base, restart is 0.935× (21 wins, 9 losses, 15 ties) and combined 0.880× (21 wins, 21 losses, 3 ties). On this easy set the base is already within 1.16×, correcting the apparent 2.7–8× core gap in the earlier gap note: that note's \"plain\" also disabled Kissat shrinking and compared against our pre-shrink binary, on a different hard set. This does not establish 1.5× parity on hard instances.

On the harder 65138a, completed seed-0/1/2 unchecked base counts were 162999/163732/98045, versus 83280/97574/89502 with restart alone. The combined and Kissat runs were interrupted by the experiment cutoff, not solved or valid timeout comparisons.

## Correctness controls

The opt-in-off binary matched `/tmp/ab-bins/main-ede338a` at `--conflicts 5000 --seed 13` exactly on conflicts / decisions / propagations: 65138a 5000 / 17399 / 2878070, 02066c 5000 / 38876 / 791286, 2d0c04 5000 / 6300 / 268530, and a38aff 5000 / 9657 / 489856.

For each of `php-h7`, `php-h8`, `tseitin-unsat-v40`, and `tseitin-unsat-v60` from the generated dev fixtures, both `--kissat-restarts` and its combination with `--focused-vmtf --bump-reasons` produced UNSAT and a text DRAT proof. All eight were `s VERIFIED` by `drat-trim INPUT PROOF -t 600`; solver and checker logs are under `/tmp/engine-parity/proofs/`. The differential configurations exercise each new combination, including mode switches, assumptions and independent proof checks.

Final gates passed: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --release` (including all 16 differential tests).

Review follow-up: restoring an eliminated variable now reactivates it in the
focused VMTF cursor, including transitive restorations. A complete assignment
is not discarded by a Kissat-policy restart; decision-rate samples reset on
mode entry; and successful block-UIP replacements join the analyzed bump set.
The measurements above precede these fixes and must be remeasured in a race.

## Race arms and next steps

```text
<bin> -q --no-subsume --no-vivify --tick-limit {ticks} --seed {seed} {input}
<bin> -q --no-subsume --no-vivify --kissat-restarts --tick-limit {ticks} --seed {seed} {input}
<bin> -q --no-subsume --no-vivify --kissat-restarts --focused-vmtf --bump-reasons --tick-limit {ticks} --seed {seed} {input}
```

Race on the broader dev-race family set before considering promotion. Investigate the different mode schedules and dynamic learnt-clause tiers separately; neither is changed here. The unstable glue and branch trajectories, weak easy-cohort selection, and limited SAT controls remain risks.
