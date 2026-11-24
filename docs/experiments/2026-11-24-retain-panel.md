# Rust satisfied-replacement retention panel — 2026-11-24

**Decision: retain the flag as an experiment only.** The 40-case broad panel met the performance gate against both controls: 36 vs 34 solves and 14.0–14.1% lower pooled PAR-2. The transfer panel did not pass on its own (15 solves in both arms, 30.2% higher PAR-2 with retention). The broad gain came from more searches finishing under the cap, not generally faster common solves. No default promotion.

The [transfer plan](2026-11-24-retain-watch.md) tests the default-off `--retain-satisfied-watch` option, motivated by the [CaDiCaL ablation](2026-11-24-blocker.md). On an eligible true replacement, Rust retains the falsified watch and caches the replacement as blocker, guarding retention by decision level so that backtracking does not unassign the blocker while leaving the watch false. This is not identical to the upstream CaDiCaL change. All inputs are frozen development cases; no held-out inputs, production changes, or extra solver configurations.

The preregistered retention rule requires at least one complete panel with no solve loss and at least 3% lower pooled PAR-2. Independently, the broad result may lose at most one solve and regress by at most 5% PAR-2 against the off controls. Passing is a gate for an experimental flag only, not default promotion.

## Frozen transfer results

The corrected switch-off build matched old plain non-time stdout on **all 15 copies**, with all retained-watch counts zero. At `--conflicts 10000`, FPGA routing had three early solves across the two distinct arms: off solved `s1000` at 7,491 and `s12` at 8,478; on solved `s11` at 5,195. All other arm/copy results stopped `UNKNOWN` at exactly 10,000. The two off SAT results also occurred with the old plain binary; all five SAT outputs (including plain) were checked independently.

Counters shown as paired geometric `on / off` ratios after normalizing by each run's actual conflict count:

| Family | Actual conflicts, on / off | Retained watches, on / off | Decisions/conflict | Propagations/conflict | Replacement probes/conflict | Whole-run wall |
|---|---:|---:|---:|---:|---:|---:|
| FPGA routing | 45,195 / 45,969 | 1,229,552 / 0 | 0.998 | 0.975 | 1.039 | 0.996 |
| Random-graph XORSAT | 50,000 / 50,000 | 5,943,224 / 0 | 0.963 | 0.992 | 0.901 | 1.025 |
| Ramsey cube | 50,000 / 50,000 | 11,664,265 / 0 | 0.992 | 1.016 | 0.986 | 1.328 |
| **Pooled** | **145,195 / 145,969** | **18,837,041 / 0** | **0.984** | **0.994** | **0.973** | **1.107** |

Wall is not conflict-normalized. The raw sum of measured subsumption time was 0.135 / 0.136 s at this horizon; sweep time was zero throughout. The measured retention count confirms that the flag is active, but aggregate counters and wall do not isolate branch or watch-list update cost.

| Family | 15 s solves, on / off | PAR-2 (s), on / off | PAR-2 ratio | Common wall ratio | On / off wins |
|---|---:|---:|---:|---:|---:|
| FPGA routing | 5 / 5 | 3.374 / 1.505 | 2.242 | 1.503 | 2 / 3 |
| Random-graph XORSAT | 5 / 5 | 2.727 / 3.947 | 0.691 | 0.605 | 3 / 2 |
| Ramsey cube | 5 / 5 | 9.398 / 6.454 | 1.456 | 1.454 | 0 / 5 |
| **Pooled** | **15 / 15** | **5.166 / 3.968** | **1.302** | **1.097** | **5 / 10** |

There were no timeouts; each arm had 10 independently verified SAT and 5 unchecked UNSAT. The early-stop condition requires **both** fewer solves and worse PAR-2. Only PAR-2 worsened, so the 40-input broad stage ran.

The search effects went in both directions on FPGA: `s11` fell from 63,573 to 5,195 conflicts and 2.709 to 0.596 s with retention, while `s12` rose from 8,478 to 272,714 conflicts and 0.471 to 10.348 s. In all ten FPGA/XORSAT pairs, the faster arm had fewer conflicts. Ramsey is different: retention was slower on all five copies despite comparable conflict counts (1.009 geometric ratio), 10.4% fewer replacement probes geometrically, zero sweep time, and only 0.015 s more total subsumption time. These measurements do not isolate a kernel, but in Ramsey the simple claim that scanning fewer replacements makes the policy faster does not hold.

At the equal-work horizon, corrected off was slower than old plain on 14/15 copies (5.239 vs 5.105 s summed wall; **1.037×** paired geometric off/plain). Family geometric ratios were 1.018× FPGA, 1.030× XORSAT, and 1.062× Ramsey; restricting to the 13 pairs that reached exactly 10,000 conflicts gives 1.038×. Thus matching deterministic output does not imply zero disabled-path cost. This is a binary-to-binary wall comparison, not an isolated estimate of the new branch or an off/plain full-solve comparison.

Corrected horizon: 19:49:05.445–19:49:21.653 local, 16.208 s. Transfer timing: 19:49:21.653–19:51:38.749, 137.096 s. All 30 complete timing records retained all seven requested counters from that run.

## Broad SpeedCensus results

| Arm | 20 s solves | Verified SAT | Unchecked UNSAT | Timeouts | PAR-2 (s) | Solver wall sum (s) |
|---|---:|---:|---:|---:|---:|---:|
| On | **36 / 40** | 19 | 17 | 4 | **8.582** | 263.285 |
| Off | 34 / 40 | 16 | 18 | 6 | 9.980 | 279.251 |
| Off twin | 34 / 40 | 16 | 18 | 6 | 9.988 | 279.591 |

- On/off PAR-2 ratio **0.860**; on/off twin **0.859**. On was slower geometrically on the 32 common solves: 1.080× vs off, 1.095× vs off twin. By paired PAR-2, on won/lost/tied 16/22/2 against off and 14/24/2 against the twin. The control/control PAR-2 ratio was 1.001; their paired geometric wall ratio was 0.988 over all 34 control solves. The controls agreed on all verdicts and on conflicts, decisions, propagations, and replacement probes for every completed solve.
- Retention rescued four independently verified SAT cases both controls timed out on: scheduling `829d75d6` (4.576 s), sorting networks `000a41cd` (7.519 s), Hamiltonian `bbfed897` (15.264 s), and Brent equations `f0895a59` (16.233 s). Retention timed out on two both controls solved: `0be1e12a` (unchecked UNSAT near the cap in both controls) and `d4e5e0a5` (verified SAT in about 1.68 s in both controls). The bigger tail gains outweighed that substantial individual regression under PAR-2. Two copies timed out in all three arms.
- All 120 records have the seven requested counters, including those reported when the harness stopped timed-out solvers. On the 32 common solves, retention changed conflicts, propagations, and replacement probes on every input; the geometric on/off ratios were 1.015, 1.026, and 1.041. There were 691,148,031 retentions in those on runs and zero in either control; all 36 on solves had positive retention counts. Sweep time was zero in this panel. Partial counter dumps from timed-out solvers are not equal-work observations and were not used in these comparisons.
- Broad timing ran 19:51:47.156–20:05:30.257 local, 823.101 s. Sorted input order rotated `(off, on, off_twin)` 14 times and its other two rotations 13 times each. Both complete panels and the horizon used the corrected SHA only.

### Wins by expected status and family

Wins/losses/ties compare paired PAR-2, with joint timeouts tied. Expected status comes from the frozen manifests; it does not upgrade an unchecked UNSAT verdict to a verified one.

| Panel | Expected status | Inputs | On / off / twin solves | On vs off W/L/T | On vs twin W/L/T |
|---|---|---:|---:|---:|---:|
| Transfer | SAT | 10 | 10 / 10 / — | 5 / 5 / 0 | — |
| Transfer | UNSAT | 5 | 5 / 5 / — | 0 / 5 / 0 | — |
| Broad | SAT | 22 | 19 / 16 / 16 | 10 / 10 / 2 | 10 / 10 / 2 |
| Broad | UNSAT | 18 | 17 / 18 / 18 | 6 / 12 / 0 | 4 / 14 / 0 |

The broad manifest uses one input per family label, so these are individual-case results, not within-family replication:

- **Win against both (13):** bioinformatics, brent-equations, clustered-random, cryptography, fpga-routing, hamiltonian, minimal-superpermutation, mutilated-chessboard, ordering-principle, random-modularity, scheduling, sorting-networks, test-configuration.
- **Loss against both (21):** cover, diagnosis, dining-philosophers, edge-matching, hardware-model-checking, hgen, matrix-multiplication, miter, oddball-weighing, or_randxor, parity-games, phnf, planning, prime-testing, puzzle, ramseycube, random-graph-xorsat, register-allocation, relational-dependencies, unknown, xor-chain.
- **Split (4):** cryptography-cbmc, reg-n, and software-verification beat off but lost to the twin; termination-analysis lost to off but beat the twin.
- **Tie against both (2):** random and rbsat (joint timeouts).

### Machine load

CPU affinity and one-job scheduling held throughout, but host load was not stationary: the 13-worker G3 confirmation ended near 19:59 local (last row at 19:58:55), then allocator replication resumed (a resumed horizon ran approximately 20:00:11–20:00:31). Treat this as a timing caveat, not an intervention measured by the experiment. The three arms ran adjacently on every input and rotated position, and the two off arms gave identical verdicts despite the load change. As a descriptive check, splitting whole three-arm blocks into those ending before the G3 timestamp, those starting after the resumed-horizon end, and the intervening blocks yields:

| Blocks | Inputs | Solves on / off / twin | PAR-2 (s) on / off / twin |
|---|---:|---:|---:|
| Before G3 end | 19 | 17 / 17 / 17 | 8.674 / 9.651 / 9.706 |
| Transition or crossing | 4 | 3 / 2 / 2 | 12.367 / 21.157 / 21.161 |
| After resumed horizon | 17 | 16 / 15 / 15 | 7.588 / 7.717 / 7.675 |

These time slices cover different inputs, so neither their difference nor the pooled timing estimates the effect of background load. The preregistered gate uses the whole panel, with both controls.


## Protocol and provenance

- CPU 14, one solver at a time. Plain binary `/tmp/sat-hour-c87b8cb/retain/plain`, SHA-256 `6e3ff52922ee4f59b34279a5702534f40dffb6250edb62577dfefeabc7d6f986`; corrected frozen new binary `/tmp/sat-hour-c87b8cb/retain/solver-final`, SHA-256 `899fa3d7c7af3ae5f1cb6dea5b06651a53c108ee531941821f5beb75e33b5aa7`; timing and model-validation harness `/tmp/sat-hour-c87b8cb/bench-stats`, SHA-256 `173d26ec946e927fa469b5ea394ad806f200d12b8d6542c858a58ca2beed37bc`.
- Start from the main repository root with `taskset -c 14 uv run --no-project python3 ../sat_solver-hour-blocker/docs/experiments/2026-11-24-retain-panel-run.py transfer`. The [driver](2026-11-24-retain-panel-run.py) checks frozen binaries and the same 15 input hashes as the CaDiCaL ablation, then runs plain/off/on at `--conflicts 10000` in rotating three-arm order. Compare plain and fresh off by digest of all stdout lines after removing only duration comments (`*_seconds`) and `retained_satisfied_watches`. Direct capture is used for this comparison because sat-bench does not retain whole stdout.
- The same driver runs all 15 inputs under one sat-bench invocation at 15 s, two arms in rotating order by sorted input path. If eligible, invoke the driver with `broad` instead of `transfer` for one sat-bench command at 20 s over 40 verified `/tmp/SpeedCensus/copy1` inputs with `off`, `on`, and command-identical `off_twin`, rotating the three arms. Both timing stages use sat-bench independent model verification without proof checking: label UNSAT `unsat_unchecked`. Score PAR-2 as measured wall for completed solves (verified SAT or unchecked UNSAT) and twice the cap for timeout.
- The [raw JSONL](2026-11-24-retain-panel.jsonl) logs exact commands, timestamps, binary/input identities, statuses, and raw counters. Counters in a timing record are from that execution, not replayed. A timeout may have no final counter dump. The timings include ordinary process startup and input parsing; counter differences are not a kernel performance measurement.
- The original `eb18b55…` candidate was cancelled on discovering that it did not preserve the pre-visit watched pair's order. That launch completed 45 horizon rows in 14.469 s and 11/30 timing rows before cancellation by 19:45:58 local (about 57 s into the timing panel). Files `/tmp/sat-hour-c87b8cb/retain/eb18b55-{horizon,transfer}-discarded.jsonl` are separate; none of their records enters the corrected panel or its scores.

## Late guard-build equivalence spot check

On CPU 14, the guard binary `/tmp/sat-hour-c87b8cb/guard/guard` (SHA-256 `d20ec2ceef4641119a00fc4dc0dfc23d18777fb81f6b4536745913d68fae3431`) reproduced the archived `solver-final` retention-on horizon on **all 15 inputs**: exact normalized stdout digests, identical non-time counters including the retention count, and positive retentions in every row (18,837,041 total). The one SAT model was independently checked; the other 14 runs reported `UNKNOWN`. New horizon runs took 3.590 s summed wall, versus 5.518 s in the earlier archive; those observations were not interleaved and do not establish the guard's performance.

Both binaries exited 20 and emitted byte-identical binary DRAT plus identical non-time stdout on both proof fixtures. Main-tree `sat-bench check-proof` independently verified both new streams against canonicalized inputs; solver and proof-check wall times are separate:

| Development fixture and flags | Bytes per stream | Retentions per run | Old / guard solver (ms) | Canonical check (ms) |
|---|---:|---:|---:|---:|
| `php-h7`, retention | 12,760 | 5,113 | 3.977 / 3.865 | 28.857 |
| `php-h8`, retention + saved-position cursor | 31,604 | 16,816 | 6.111 / 6.091 | 31.087 |

The spot check ran 20:10:33.705–20:10:37.429 local (3.723 s); [raw rows](2026-11-24-retain-guard.jsonl) include command vectors, hashes, and checker verdicts. No new full-solve timing panel was run on this build. The results above are still attributed to the original measured binary.
