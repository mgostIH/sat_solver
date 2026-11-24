# Timing the G3 feature rather than inferring its cost from PAR-2

The short-stage flips identify three consistent cases: multiplier `ce4345ce697134021029c2686d5eb04c` gained by each candidate on all four copies; xor-chain `37382b66a104f6387b5750bf51942996` gained by both sweep arms on all four; equivalence-chain `9cd3acdb765c15163bc239ae3a57f880` lost on three of four by each candidate. Other examples and family counts are in the [G3 note](2026-11-24-G3-hour.md). The direction of a status change does not distinguish search efficiency from time spent in a pass.

Measurement plan: one single-process invocation of the new metric-capturing harness on CPU 15, old dev seeds 11/12/13/14/1000 of those named inputs only (not new held-out data). Four arms: frozen G3 base, `--focused-phase-cycle`, `--sweep --sweep-min-effort 100000`, combination. Same 10,000-conflict limit and 30 s wall safety cap. Retain actual conflicts/decisions/propagations, mode switches, sweep rounds, units/equivalences, `sweep_seconds`, `subsume_seconds` and `total_seconds` via `--stat`. Label early SAT separately, model check; UNSAT timing is unchecked without a proof. Sum reported *within-run* sweep seconds, divide by reported total seconds in the same arm and family, and report yield. Do not assign an arbitrary clock cost to a phase-choice heuristic that changes the search; do not compare work counters at unequal conflict horizons. One diagnostic run per cell, not a second race.

All 60 executions reached exactly 10,000 conflicts and returned UNKNOWN. The table sums the five copies; sweep share is the ratio of summed reported `sweep_seconds` to summed `total_seconds`, not a subtraction of end-to-end runtimes.

| Input | Arm | Total s | Subsumption s | Sweep s / % | Sweep rounds / units / equivalences | Propagations, M |
|---|---|---:|---:|---:|---:|---:|
| Multiplier `ce4345ce` | Base | 17.968 | 0.149 | 0 / 0 | 0 / 0 / 0 | 132.85 |
| | Focused | 16.638 | 0.141 | 0 / 0 | 0 / 0 / 0 | 119.22 |
| | Sweep | 15.877 | 0.144 | 0.306 / 1.92 | 12 / 1,070 / 811 | 104.69 |
| | Both | 15.843 | 0.135 | 0.280 / 1.77 | 12 / 1,034 / 783 | 109.13 |
| Xor-chain `37382b66` | Base | 3.816 | 0.117 | 0 / 0 | 0 / 0 / 0 | 24.87 |
| | Focused | 3.805 | 0.117 | 0 / 0 | 0 / 0 / 0 | 23.89 |
| | Sweep | 3.884 | 0.116 | 0.122 / 3.13 | 10 / 3 / 63 | 24.57 |
| | Both | 4.171 | 0.129 | 0.130 / 3.11 | 10 / 3 / 63 | 23.52 |
| Equivalence-chain `9cd3acdb` | Base | 20.623 | 1.734 | 0 / 0 | 0 / 0 / 0 | 87.06 |
| | Focused | 19.393 | 1.949 | 0 / 0 | 0 / 0 / 0 | 70.81 |
| | Sweep | 22.024 | 1.864 | 1.651 / 7.50 | 10 / 0 / 0 | 87.06 |
| | Both | 19.540 | 1.667 | 1.597 / 8.17 | 10 / 0 / 0 | 70.81 |

**Mechanism:** sweeping had substantial yield at low cost on the multiplier. On the equivalence-chain input it took 7.5–8.2% of elapsed time for no unit or equivalence; the aggregate decisions, propagations and switch counts for sweep-only equal the base, and for both equal focused-only. Focused-only also lost three short gate cells on this formula, so sweeping overhead alone cannot explain those losses. On xor-chain there were 63 equivalences even though the capped run was not faster; the 20 s gain is not a kernel speedup. Don't infer a broadly profitable “skip after no yield” policy from one case.

The whole measurement took 164.86 s wall / 163.87 s aggregate user+system CPU, 1 worker pinned to CPU 15 during 13-worker G3 confirmation. Input hashes and the four commands: [raw records](2026-11-24-G3-horizons.jsonl), also `runs/2026-11-24-G3-horizons.jsonl`. Harness `/tmp/sat-hour-c87b8cb/bench-stats` SHA `173d26ec946e927fa469b5ea394ad806f200d12b8d6542c858a58ca2beed37bc`, old solver SHA as in G3. All diagnostics were extracted from one pass; no re-run to collect counters.
