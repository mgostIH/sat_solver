# 2026-11-22: day-1 progress against kissat on dev-race

## Question

How far are the default configurations of the day's checkpoints from kissat 4.0.4, on one set, under one load?

## Method

One `sat-bench run` with kissat and six frozen binaries (default flags, seed 0) on `dev-race` (292 instances, 69 families, kissat ≤ 20 s at calibration), 20 s timeout, 16 jobs, so every solver saw the same load. Raw records: `runs/progress-dev-race.jsonl` (not in git). PAR-2 penalizes unsolved runs with 40 s. "≤ 2× kissat" counts instances we solve within twice kissat's time + 0.5 s. SAT models were checked; UNSAT answers are unchecked; no answer disagreed with kissat.

| Checkpoint | Commit | Default change |
|---|---|---|
| start | `4b1edea` | session start |
| c1 | `85431cb` | mode switching, target/best phases, rephasing, walk |
| inproc | `e214e1d` | subsumption + vivification |
| hotpath | `453804c` | watch cleanup proportional to deletions |
| shrink | `6dd238a` | block-UIP shrinking, tier2 = 6 |
| now | `abd5dc3` | bounds-check removal in propagate/analyze/heap |

## Results

| Solver | Solved /292 | SAT | UNSAT | PAR-2 (s) | ≤ 2× kissat |
|---|---:|---:|---:|---:|---:|
| kissat | 284 | 143 | 141 | 4.38 | — |
| start | 184 | 85 | 99 | 16.24 | 154 |
| c1 | 206 | 108 | 98 | 13.58 | 170 |
| inproc | 205 | 107 | 98 | 13.46 | 171 |
| hotpath | 204 | 107 | 97 | 13.48 | 174 |
| shrink | 205 | 107 | 98 | 13.58 | 178 |
| now | 204 | 107 | 97 | 13.60 | 180 |

- start → now: 30 instances gained, 10 lost (single seed; SAT outcomes are chaotic).
- Of the 81 instances kissat solves and `now` does not, 44 are UNSAT and 37 SAT, from 36 families. Families lost entirely or nearly: puzzle 8/8, or_randxor 6/6, multiplier-circuits 6/7, hamiltonian 5/5, reg-n 4/4, hardware-model-checking 4/4, random-circuits 4/5, register-allocation 3/3, plus xor-chain 3/5 and random-graph-xorsat 2/5.

## Interpretation

- C1 is the only checkpoint with a clear solved-count effect here: +22, all on SAT (85 → 108).
- Later checkpoints are flat in solved count (±2, single-seed noise) but steadily raise the number of instances within 2× of kissat (170 → 180). Their gains are speed on instances already solved, not new solves at 20 s. The earlier shrink gain (110 → 119 of 240 on `dev`) was measured at 100 s on another set.
- UNSAT has not moved all day (99 → 97), and it is now the larger half of the gap (44 of 81). Several of the lost families are XOR- or circuit-structured, which points to gate extraction (XOR/AND/ITE), congruence closure and gate-aware elimination: kissat features we do not have.
- None of today's opt-in features are in these defaults; sweeping v2 (branch `sweep2`) is not measured here.

## Second measurement (after reason bumping and native factoring)

Same invocation (20 s, 16 jobs, default seed) in one later `sat-bench run` (`runs/progress-dev-race-2.jsonl`): `prev` reruns `abd5dc3` to measure drift between sessions, `reasons` is `ec51f51` (reason-side bumping on by default since `f64b6b2`), `factor` is `ec51f51 --factor` (opt-in; failed its confirmation, see [factor confirmation](2026-11-22-factor-confirmation.md)). Kissat is not rerun: its row is from the first run.

| Solver | Solved /292 | SAT | UNSAT | PAR-2 (s) | Lost vs kissat |
|---|---:|---:|---:|---:|---:|
| prev (`abd5dc3` rerun) | 210 | 109 | 101 | 12.80 | — |
| reasons (default) | 219 | 117 | 102 | 11.65 | 67 |
| factor (opt-in) | 232 | 118 | 114 | 10.16 | 53 |

- Drift: the same `abd5dc3` binary solved 204 in the first run and 210 here (6 status flips), and its geometric-mean time ratio against kissat moved from 1.19 to 0.96. Cross-run time ratios are therefore not comparable and are not reported; solved counts within one run are.
- Within this run, the default gained 9 over `prev`, and `--factor` 13 more, nearly all UNSAT (102 → 114). Instances kissat solves and we do not: 81 for `now` in the first run, 67 for the default and 53 with `--factor` here.
