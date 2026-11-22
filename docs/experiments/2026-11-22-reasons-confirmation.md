# 2026-11-22: confirmation plan for reason-side bumping (pre-registered)

Written before the confirmation runs. The analysis below is the only one used for the promotion decision.

## Candidate and evidence so far

`--bump-reasons` (branch `parity`, `aed5c38`; kissat-style reason-side bumping with decision-rate gating) won two independent tick-mode screening races on `dev-race` against the same binary's default (5.3 billion ticks, fixed-order waves):

| Race | Arm | W / L / T | Net wins/block [95% CI] | Log-ratio bounds |
|---|---|---|---:|---:|
| salt 3 | `--bump-reasons` | 45 / 24 / 223 | +0.072 [+0.018, +0.126] | [+0.048, +0.096] |
| salt 4 | `--bump-reasons` | 41 / 25 / 226 | +0.055 [+0.006, +0.103] | [+0.037, +0.099] |
| salt 4 | `--kissat-restarts --bump-reasons` | 39 / 20 / 233 | +0.065 [+0.019, +0.112] | [+0.051, +0.097] |

In the salt-3 factorial, `--kissat-restarts` alone (+0.010) and `--focused-vmtf` alone (−0.034) showed nothing.

## Confirmation design

- Binary `/tmp/ab-bins/parity-aed5c38`; arms `base` (default), `reasons` (`--bump-reasons`), `krestart-reasons` (`--kissat-restarts --bump-reasons`).
- Instances: `dev-confirm` (72 instances, 43 families, kissat 20–60 s; not used in the screening races) and the frozen control slice `dev-control` (40 instances, 35 families, kissat < 1 s and 1–20 s, one per family, chosen by kissat time and hash order only).
- Wall time, uncapped, 100 s timeout, seeds 0 and 1 (`--repeat 2`, `{seed}`), all arms in one `sat-bench run` at 16 jobs on an otherwise quiet machine.

## Analysis (one look)

- Primary: per (instance, seed) block, the sign of each arm against `base` with the race's tie rule (1 s or 10% of the slower run; both unsolved = tie); mean over all blocks of both cohorts, family-clustered standard error.
- Promote an arm to default only if: primary z ≥ 2.0; on `dev-control`, solved count not lower than `base` and geometric-mean time ratio (arm/base, solved by both, +0.05 s) ≤ 1.05; and no wrong answers. If both arms pass, prefer the one with fewer new flags (`reasons`) unless `krestart-reasons` has the larger z by at least 1.
- Also reported, without decision weight: solved counts and PAR-2 per cohort, SAT/UNSAT split, per-family wins/losses.
