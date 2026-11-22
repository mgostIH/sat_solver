# 2026-11-22: how much information our A/B runs buy, and how to buy more

## Question

Our merge decisions used `REPEAT=3 scripts/ab.sh --full`: 80 `dev` instances × 3 seeds, a 100 s timeout and 16 jobs, about 17 minutes per arm. Is that an efficient use of the machine? Are the decisions statistically supported?

## Method

Offline analysis of the three completed seeded A/Bs; no new runs.

| Run | Comparison |
|---|---|
| `runs/ab-dev-20261122T143008Z.jsonl` | main vs inproc |
| `runs/ab-dev-20261122T151431Z.jsonl` | base vs shrink / tiers / both |
| `runs/ab-dev-20261122T162529Z.jsonl` (213 of 240 blocks complete at analysis time) | base vs vivnoforce / savedpos / probe-els |

In total: 2,231 runs.

- A **block** is one (instance, seed) pair; every arm runs every block, so blocks are paired.
- **Per-block scores**, positive meaning the arm beats the baseline:
  - *sign*: win/loss/tie, with a tie when both time out or when times are within 10% or 1 s;
  - *log-ratio*: log((t_base + 1) / (t_arm + 1)), with timeouts counted as 2T;
  - *PAR-2 difference*.
- **Confidence intervals** use a bootstrap over instances (clustered), because the seeds of one instance are correlated.

## Results

**Where the compute went:**
- 52% of runs timed out, and those timeouts used 78% of the core-seconds.
- 21 of the 80 instances were never solved by any arm with any seed, i.e. 0 of 30 runs each. Kissat solves them in 0.6–50 s. They took 38% of all compute.
- These instances add the same timeout penalty to every arm, so they cannot change a comparison.

**None of the decisions so far is significant at 95%:**

| Comparison | Net wins per block (95% CI) | ΔPAR-2 s (95% CI) |
|---|---|---|
| inproc vs main | +0.004 (−0.104, +0.117) | −1.1 (−10.6, +8.2) |
| shrink vs base | +0.067 (−0.042, +0.175) | −7.4 (−16.9, +2.4) |
| shrink + tiers vs base | +0.067 (−0.046, +0.183) | −8.2 (−19.5, +2.3) |
| tiers vs base | +0.033 (−0.054, +0.117) | −2.6 (−8.7, +2.4) |

The point estimates agree with the decisions taken. The design simply has too little power to confirm them.

**Seeds are the wrong replication unit.**
- The share of variance due to the instance (ICC) of the sign score is 0.27–0.60, so a 3-seed run of 80 instances is worth about 110–140 independent observations, not 240.
- For the same 240 runs, 240 distinct instances with 1 seed give a 95% half-width of ±0.077 net wins per block, against ±0.104 for 80 × 3.
- Real effects so far have standardized size 0.1–0.2 (mean/sd of instance-level log-ratio). Detecting them with 80% power takes about 200–350 independent instances, and we have 59 informative ones.

**Short timeouts carry nearly all of the signal.** This was simulated by truncating the recorded runs; the arms were shrink, both, tiers and probe-els.

| Timeout | Core-s per paired instance | Standardized effect | Information per core-hour |
|---:|---:|---:|---:|
| 10 s | 17.8 | 0.085 | 1.44 |
| 20 s | 34.0 | 0.125 | 1.65 |
| 30 s | 49.1 | 0.130 | 1.23 |
| 50 s | 76.8 | 0.137 | 0.88 |
| 100 s | 135.8 | 0.136 | 0.49 |

The metrics' sensitivities (instance-level mean/sd) are similar. The log-ratio is slightly better on the real improvements: 0.19 against 0.13 (sign) and 0.17 (PAR-2) for shrink.

## Interpretation

The machine was busy, but mostly on runs that cannot change a decision: timeouts on hopeless instances, and extra seeds of instances we already had. The noise is inherent (SAT instances are seed lotteries); the inefficiency is not. Power comes from the number of distinct instances and families, not from seeds or long timeouts.

## Decision

Replace fixed 3-seed A/Bs with sequential, multi-fidelity racing over a much larger instance pool:

1. **Pool.** `benchmarks/sets/candidates-v2.tsv` uses GBD main 2017–2025 plus anni_2022, at most 1M clauses, up to 8 instances per family, and the same hash-based family split: 658 `dev` candidates from 96 families, against 80 from 47. Calibrate them with kissat. Select by kissat time only (solver-independent), keeping instances kissat decides within 20 s.
2. **Screening race.**
   - 20 s timeout, one seed per instance derived from the instance hash, all arms paired on it.
   - Instances in a family-stratified random order, so each wave spans many families.
   - After every wave, a family-clustered statistic on the mean log-ratio, with a sequential boundary that allows repeated looks.
   - Each arm stops when it is clearly better, clearly worse, or equivalent within a practical margin.
3. **Adaptive capping.** When the incumbent solved a block in t, the arm is stopped at max(2t, 5 s). It has lost the block on the sign score either way.
4. **Incumbent cache.** Incumbent results are reused across races until the incumbent changes.
5. **Confirmation.** A promoted arm runs at 100 s on the instances the incumbent leaves unsolved at 20 s (the frontier), because improvements on hard instances are invisible at 20 s.
6. **Later: deterministic tick budgets** instead of wall-clock timeouts for changes to search behaviour. Outcomes then stop depending on machine load, so races can use all 32 threads and run alongside other work. Pure speed changes stay measured separately with perf at an identical search path.

Expected effect [INFERENCE]: twice the resolution (±0.06 instead of ±0.10 net wins per block) for similar or lower cost per arm, and early stops on clear results.
