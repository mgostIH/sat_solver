# 2026-11-22: first industrial baseline (GBD `dev`, 80 instances)

## Question

Where does the solver stand on SAT Competition instances, before and after C1 (modes, target phases, rephasing, walk)? How far is it from kissat, and how is the time distributed? The answer sets the A/B timeout and the next priorities.

## Setup

- `benchmarks/gbd/dev` has 80 instances from 47 families, 49 SAT and 31 UNSAT. kissat solved all of them in 0.5–60 s during calibration ([`benchmarks/README.md`](../../benchmarks/README.md)).
- Arms:
  - `ours`: main at `c100f1e` (C1 merged);
  - `ours-preC1`: `4b1edea`;
  - kissat 4.0.4;
  - cadical 3.1.0.
- `sat-bench run --timeout 200 --jobs 16`, no proofs: UNSAT answers are unchecked, SAT models are verified. Timings are exploratory: 16 concurrent jobs and a single run per instance.
- **Cadical fix:** by default cadical 3.1.0 prints only some literals of its model (`--modelalllits=false`). 17 of its SAT answers failed our model check because the printed literals did not satisfy every clause. Cadical was re-recorded with `--modelalllits=true` at 100 s, together with kissat, as the reference for `scripts/ab.sh` ([`reference-dev.jsonl`](reference-dev.jsonl)).

Raw records: [`2026-11-22-gbd-dev-baseline.jsonl`](2026-11-22-gbd-dev-baseline.jsonl). Its cadical rows are the invalid partial-model run; use the reference file instead.

## Results

Number of instances solved within each time:

| Solver | ≤1 s | ≤10 s | ≤30 s | ≤60 s | ≤100 s | ≤200 s | Unsolved | Median solve time |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| kissat | 4 | 34 | 60 | 75 | 80 | 80 | 0 | 14.8 s |
| ours (C1) | 5 | 12 | 19 | 29 | 39 | 50 | 30 | 52 s |
| ours before C1 | 2 | 5 | 8 | 18 | 24 | 30 | 50 | 53 s |
| cadical (100 s, full models) | | | | | 55 | | 25 | |

- On the 50 instances both solve, our median time is **2.2×** kissat's, and the worst is **56×**.
- Our 30 timeouts span 20 families:
  - register-allocation and reg-n: 6, all UNSAT;
  - random-circuits: 3;
  - or_randxor: 3, UNSAT, XOR-heavy;
  - multiplier-circuits and summle: 2 each;
  - one each in 14 others.

## Interpretation

- **C1 is a large gain on industrial inputs:** 30 → 50 solved at 200 s.
- **The gap to kissat is large and broad**, not concentrated in one family. The worst ratios occur on small formulas (hundreds to a few thousand variables), where memory locality cannot explain them. The search itself, or missing reasoning, must differ (see the follow-up diagnosis).
- **Timeout for A/B runs: 100 s.** kissat's slowest dev instance took 77 s. At 100 s we lose 11 of our 50 solves, but each A/B arm costs about 5,500 s of solver time instead of 9,000 s (about 6 instead of 9.5 minutes at 16 jobs). Instances we solve in 100–200 s are far from kissat speed anyway.

## Decision

- `scripts/ab.sh` runs only our variants, against stored references:
  - `dev-quick`: 35 instances, 60 s timeout, for every change;
  - `dev` at 100 s, for changes that pass the quick check.
- Next: diagnose the worst ratios (conflict counts vs time per conflict), then the subsumption + vivification A/B.
- Correction (same day): the 35-instance `dev-quick` above kept instances this build solved, which biased later A/B runs toward it. It was rebuilt from kissat timings only (36 instances, one per family); see `benchmarks/README.md`. Merge decisions now use `dev` with three seeds.
