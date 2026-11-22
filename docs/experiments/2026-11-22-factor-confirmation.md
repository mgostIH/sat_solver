# 2026-11-22: confirmation plan for native factoring (pre-registered)

Written before the screening race and the confirmation runs. The analysis below is the only one used for the promotion decision.

## Candidate and evidence so far

`--factor` (branch `factor2`; bounded structured variable addition after kissat's `factor.c`, proof-producing, fresh variables behind an external↔internal map). Kissat's `--factor=false` timed out on 30 of our 81 lost `dev-race` instances ([attribution](2026-11-22-lost-attribution.md)). External SBVA in front of our solver: 14 → 25 of those 81 at 60 s ([transfer](2026-11-22-factor-transfer.md)). Native, at 5.3 billion ticks: 2 → 19 of 81, 17 gains and 0 losses; `dev-control` 29 → 30 ([native](2026-11-22-factor-native.md)).

The lost cohort was selected because our default failed on it, so it favours any change (regression to the mean) and is not decision evidence here.

## Design

1. **Screening** (selection only): tick race on all of `dev-race` (292 instances), `BUDGET=ticks scripts/race.sh`, fresh salt, merged binary default vs `--factor`.
2. **Confirmation** (decision): the merged binary on `dev-confirm` (72) and `dev-control` (40), arms `base` and `factor` (`--factor`), wall time, uncapped, 100 s, seeds 0 and 1, both arms in one `sat-bench run` at 16 jobs on a quiet machine.

## Analysis (one look)

- Primary: per (instance, seed) block, the sign of `factor` against `base` with the race's tie rule (1 s or 10% of the slower run; both unsolved = tie); mean over all blocks of both cohorts, family-clustered standard error.
- Promote `--factor` to default only if: primary z ≥ 2.0; on `dev-control`, solved count not lower than `base` and geometric-mean time ratio (factor/base, solved by both, +0.05 s) ≤ 1.05; and no wrong answers.
- Reported without decision weight: the screening race, solved counts and PAR-2 per cohort, SAT/UNSAT split, per-family wins/losses, and the lost cohort at 100 s.
