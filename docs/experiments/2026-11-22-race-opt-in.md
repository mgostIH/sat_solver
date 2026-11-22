# 2026-11-22: first race of the opt-in features on dev-race

## Question

Does any opt-in feature beat the default on the new `dev-race` set (292 instances, 69 families, kissat ≤ 20 s)?

## Method

`scripts/race.sh` (wall-time mode, 20 s, 16 jobs, salt 0), incumbent `main-abd5dc3` (default configuration). Arms run the same binary with one feature switched on, except `vivnoforce`, which is branch `vivnoforce` rebased onto `abd5dc3` (`0982db3`: due vivification waits for the next restart instead of forcing one). Raw records: `runs/race-20261122T181322Z.jsonl` (not in git). Machine shared with agent builds at nice 19. UNSAT answers are unchecked; SAT models are checked.

## Results

| Arm | Flags | W / L / T | Mean log-ratio [95% CI] | Solved (arm / incumbent) | Decision |
|---|---|---|---:|---:|---|
| probe-els | `--probe --substitute` | 32 / 22 / 238 | +0.096 [+0.025, +0.168] | 207 / 208 | undecided (z ≈ 2.6) |
| vivnoforce | branch `0982db3` | 33 / 20 / 239 | +0.074 [−0.001, +0.150] | 210 / 208 | undecided |
| savedpos | `--watch-saved-position` | 27 / 29 / 236 | +0.037 [−0.017, +0.091] | 204 / 208 | undecided |
| bve | `--eliminate` | 31 / 27 / 234 | +0.036 [−0.020, +0.092] | 205 / 208 | undecided |

All 292 blocks ran for every arm; no arm crossed z = 3 or the ±0.05 equivalence margin.

Where the information is: the incumbent solved 132 blocks in under 1 s and left 84 unsolved at 20 s. Per arm, 70–76 blocks were unsolved by both, and only 20–30 were solved by one side only. The informative middle (incumbent 1–20 s) is 76 blocks.

## Interpretation

- No decision. probe-els is the only arm whose 95% interval excludes zero, but z = 2.6 is below the sequential boundary, and the earlier fixed-seed A/B on `dev` also showed nothing (111 vs 116 of 240, within noise).
- savedpos and bve are not distinguishable from the default at this size; savedpos is a per-operation cost change and must stay in wall-time races (ticks over-credit it by about 15%).
- Next: a second pass with fresh seeds (salt 1) in tick mode at 32 jobs for probe-els, vivnoforce and bve; savedpos stays in wall-time mode. A promoted arm still needs wall-time confirmation on `dev-confirm` at 100 s.
