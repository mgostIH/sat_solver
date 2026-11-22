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

## Second race: tick mode, new seeds, plus CoreEngine arms

`BUDGET=ticks scripts/race.sh --salt 1` (5.3 billion ticks, 32 jobs), incumbent `core-11273a0` (branch `core`, defaults equal to main), arms `--focused-vmtf`, `--bump-reasons`, both, `--probe --substitute`, `--eliminate`, and vivnoforce rebuilt on main. Raw records: `runs/race-20261122T184858Z.jsonl`.

The race reported positive mean log-ratios for every arm (+0.04 to +0.08), as did the first race (+0.04 to +0.10). That uniform shift is an artefact of capping. A capped challenger's runtime is unknown: scoring it at its cap (the rule then in force) understates its loss, scoring it as unsolved overstates it. With 7–13 capped blocks per arm, the two scorings differ by 0.04–0.07 in the mean, which is the whole shift.

| Arm | Capped blocks | Log-ratio, capped at cap | Log-ratio, capped as unsolved | Net wins/block [95% CI] | z |
|---|---:|---:|---:|---:|---:|
| both (`--focused-vmtf --bump-reasons`) | 10 | +0.083 | +0.027 | +0.007 [−0.062, +0.076] | 0.19 |
| bve | 13 | +0.037 | −0.036 | +0.014 [−0.049, +0.076] | 0.43 |
| probe-els | 7 | +0.070 | +0.033 | +0.010 [−0.037, +0.057] | 0.43 |
| reasons (`--bump-reasons`) | 11 | +0.078 | +0.019 | +0.017 [−0.047, +0.081] | 0.52 |
| vivnoforce | 8 | +0.067 | +0.026 | +0.041 [−0.015, +0.097] | 1.44 |
| vmtf (`--focused-vmtf`) | 11 | +0.068 | +0.011 | +0.000 [−0.077, +0.077] | 0.00 |

On the sign statistic, which capping preserves exactly, no arm is distinguishable from the default. The harness now decides on the sign and reports the log-ratio only as the bounds above. Ten incumbent runs hit the 120 s wall safety timeout under oversubscription (32 race jobs + 16 kissat jobs); the tick-mode safety timeout is now 400 s.

## Decision

None of these opt-in features shows an effect at a 20 s-equivalent budget on `dev-race`. Keep them opt-in, and race nothing further from this group without a mechanism-level reason to expect a change.

## Combined opt-ins (later the same day)

Mechanism reason: kissat's `--probe=false` ablation, which switches off a whole bundle (congruence, substitution, backbone, vivification, sweeping, factoring), timed out on 37 of our 81 lost instances, and `--factor --eliminate` was worse than either flag alone on 8 probe instances, so interactions mattered more than single features.

The first attempt (salt 9, `main-3f1a537`) aborted on a crash: `--sweep --factor` inserted sweep consequences through the external clause API, which remaps literals once factoring creates extension variables. Fixed in `5ddb443`, with differential configurations that combine all opt-in passes; the full combination then ran over all 292 `dev-race` instances with no crash or wrong answer.

Tick race, salt 10, `main-5ddb443`, 292 blocks, 69 families, against the default:

| Arm | Flags | W/L/T | Net wins/block (95% CI) | Log-ratio bounds | Solved (arm/default, capped) |
|---|---|---:|---:|---:|---:|
| bundle | `--eliminate --probe --substitute --sweep --factor --eager-subsume` | 50/31/211 | +0.065 [−0.010, 0.140] | [+0.053, +0.124] | 222/218 |
| noelim | same without `--eliminate` | 51/35/206 | +0.055 [−0.020, 0.130] | [+0.069, +0.132] | 225/218 |

Both undecided, both more positive than any single opt-in so far. Candidate for a pre-registered confirmation once the factoring/elimination integration (FactorElim) is settled.
