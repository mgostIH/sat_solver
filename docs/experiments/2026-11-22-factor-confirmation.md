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

## Results

Binary `main-ec51f51` (merge of `factor2`; default trajectory identical to `main-f64b6b2`). Raw: `runs/confirm-factor.jsonl`.

**Screening** (salt 6, 292 blocks, 69 families, 5.3 billion ticks): 30 wins / 20 losses / 242 ties, net +0.034 per block [−0.021, 0.090], undecided; mean log-ratio bounds [+0.042, +0.088].

**Confirmation: not promoted.** Primary: 43 wins / 37 losses over 224 blocks, mean +0.027, family-clustered SE 0.054, z = 0.49 (threshold 2.0). No wrong answers. `--factor` stays opt-in.

| Cohort | Blocks | Solved base → factor | PAR-2 base → factor | Time ratio, both solved |
|---|---:|---:|---:|---:|
| dev-confirm | 144 | 91 → 95 | 96.7 → 91.0 | 1.046 |
| dev-control | 80 | 69 → 72 | 32.3 → 25.5 | 0.927 |

UNSAT solved 96 → 104, SAT 64 → 63. Solve flips (gain/loss) by family: register-allocation 6/0, school-timetabling 2/0, hamiltonian-cycle 2/0, or_randxor 2/0, clique-formulas 2/0, minimal-superpermutation 1/1, ensemble-computation 0/3, one loss each in summle, set-covering, unknown-cases and polynomial-multiplication.

Where the sign test loses the solved-count gain: 29 of the 37 losses are both-solved blocks where `--factor` is slower (median 1.45×), spread over 17 families, 19 SAT and 18 UNSAT; the 28 both-solved wins are as broad (median 0.60×). Factoring rewrote the formula on every decisive block (80 of 80 have `factor_variables > 0` at 20,000 conflicts), so these are not no-op perturbations: the rewrite changes the search everywhere it fires, helps a few families decisively, and is a coin flip elsewhere. A default candidate needs a reason to fire selectively (e.g. a minimum clause reduction, or kissat's scheduling inside elimination rounds) and a new pre-registration.
