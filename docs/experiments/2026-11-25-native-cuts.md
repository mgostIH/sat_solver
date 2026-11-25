# Native proof-producing AIG cuts

## Pre-registered screen

Hypothesis: a single narrow-support pass can recover the checked crafted-CEC wins from the [external prototype](2026-11-25-cut-transfer.md) without general wall-time tax. Reuse live two-input AND definitions from root congruence before substitution and BVE. No new gate extractor or local SAT calls. Limit to three cut leaves and a fixed per-node and total effort bound. Compare one frozen release binary with `--cut-sweep off`, `always`, and `auto`; auto requires at least 128 recognized binary AND definitions and a definition count at least 20% of the variable count. All policies otherwise use the default configuration; no dataset/family knowledge in dispatch.

- Mechanism/transfer panel: five existing renamings (6731–6735) of the three hard crafted-CEC parents (`23286d57`, `46241e4c`, `dd7ee2bf`) and cut-positive control miter `ddc0720f`; 60 s solve/proof-write cap. Verify every new UNSAT reaching the deadline against the original ordered CNF. Need a gain on at least three orders of a named hard parent or recovery of a consistent within-time win on the miter to justify widening the integration. Compare gate counts, cuts, conflicts, proof-only lines, and dispatch misses. Explicitly distinguish outcomes from the earlier external arm.
- Broad development screen: all 292 `dev-race` parents, two fresh polarity-preserving renamed copies, 5 s solve/proof-write cap, locked 13 workers on the Ryzen 9 9950X. Off twice (wall-time noise control), always, auto. Report paired gains/losses, SAT/UNSAT/combined PAR-2, cutoff/caps/no-hit costs, and selected proof replay. Every proof is written, but the broad timing screen labels UNSAT unchecked unless that exact stream is independently checked; do not treat unchecked speed differences as certified answers. Separately charge checker work where available. Broad automatic screening may progress to the full promotion gate only if it preserves the mechanism wins, has no net coverage losses relative to either off run, and shows no >5% combined/status PAR-2 regression over either twin. Report family flips; no performance or promotion claim from a single family or this short screen.
- Decision: keep `off` unless the normal full default-promotion gate in `AGENTS.md` passes. Correctness first: assert cuts fire in degenerate proof-lane examples, independently check DRAT on generated dev against Kissat, exercise additions/assumptions/models, and run workspace tests. Do not use held-out instances during implementation/routing.

## Frozen implementation and commands

- One definition per output, not per clause copy. Auto's numerator is the number of distinct eligible outputs; the denominator is the allocated variable count. Both active policies skip inputs above 500,000 variables. Width ≤3, at most eight retained nontrivial cuts per node, 8,000,000 local ticks including proof work, one pass. The pass can cross many gate levels. A cyclic dependency is opened at an actual feedback node. Existing substitution and reconstruction consume the proved binaries.
- Candidate binary SHA-256 `99f8f7977528bae8f783fe003d0935332899bacf4261137d447feab42aa83dd7`. Fresh broad seeds drawn after freezing: `3482994466` and `1745844818`. The SHA-256 of each compressed parent was verified against `dev-race.tsv`; each order used `sat-scramble <parent> seed=<seed>` with the default `flip=0`.
- A timed-out cell is never a solve. Some SIGTERM exits flush statistics; use recorded counters where present and leave unavailable counters missing. Run a separate one-conflict census on the first broad copy, proof disabled, to measure dispatch rates and rejected opportunities without repeating search. Its timings are not used in the broad score.
- Additional transfer control, registered before its timings: the pinned [linked benchmark panel](cnf-hour-panel.md), all 42 native DIMACS parents and three existing orders, same four arms writing proofs and using a 3 s cap. This is a cross-source diagnostic, not a census of the upstream corpus and not a default gate. Verify the panel's input digests and original models first; timeouts and unverified UNSAT claims do not certify new coverage.

## Checked circuit screen

Solver wall time includes proof generation and output; checker wall is separate. All available answers below are verified either by model checking or by `drat-trim` against the original CNF. Fifteen proofs passed (five per arm), with no incorrect results, proof failure or disagreement. Overall PAR-2 at 60 s was 80.60 s off, 78.57 s always and 78.55 s auto over the 20 case-orders; the SAT/UNSAT PAR-2 for off was 80.67/80.58 s and for auto was 74.15/80.01 s. This is a targeted concurrent screen, not a general speed measurement.

| Parent | Off checked | Always checked | Auto checked | Auto implications (eq / unit) | Observation |
|---|---:|---:|---:|---:|---|
| `23286d57` (UNSAT) | 0/5 | 0/5 | 0/5 | 731–736 / 0 | Fails to reproduce the external width-6 win. |
| `46241e4c` (UNSAT) | 0/5 | 0/5 | 0/5 | 732–738 / 0 | Fails to reproduce the external width-6 win. |
| `dd7ee2bf` (SAT) | 2/5 | 3/5 | 3/5 | 2,476–2,517 / 0 | Two gains and one loss, plus a slowdown on the common solved order. |
| `ddc0720f` (UNSAT) | 5/5 | 5/5 | 5/5 | 686–687 / 96 | Solver stage 1.59–1.93 s off versus 0.034–0.044 s auto; checker 0.40–1.06 s off versus 0.057–0.066 s auto. |

Automatic and always ran on all 20 orders, with identical yield and answer status in every case. Auto's median cut stage, including RUP witness writing, was 5.0 ms (max 21.2 ms); it emitted 18,212–127,346 proof additions per order. The miter meets the registered consistent-within-time criterion. On the two hard UNSAT parents, the pass was not starved by the tick cap or filtered out by dispatch; hundreds of equivalences were simply not enough.

Correctness: `cargo fmt --all -- --check` and all 217 workspace tests passed. Forward DRAT on five hand-built signed/absorbed/alias/constant/feedback fixtures passed with nonzero cut proof counters. Generated dev: 28/29 verified by both Kissat and Rust `always` (16 SAT and 12 checked UNSAT each), the remaining one timed out on both; zero wrong results and no disagreements. Generated dev did not dispatch the cut pass, so the crafted proof cases and the real control miter supply the positive proof lanes.

## Broad development screen (five seconds)

292 GBD `dev-race` parents, 69 labels (including the unlabelled bucket), two new orders, four arms. Proof writing and recognition are in solver time, but this timing lane does not check the proofs. The table separates verified SAT models from **`unsat_unchecked`** claims. PAR-2 below uses manifest status and keeps all timeouts, including those no arm solves.

| Policy | SAT (of 298) | UNSAT unchecked (of 286) | Total raw (of 584) | SAT PAR-2 | UNSAT PAR-2 | Combined PAR-2 |
|---|---:|---:|---:|---:|---:|---:|
| Off | 182 | 227 | 409 | 4.629 s | 2.683 s | 3.676 s |
| Off twin | 181 | 229 | 410 | 4.646 s | 2.645 s | 3.666 s |
| Always | 184 | 228 | 412 | 4.589 s | 2.646 s | 3.638 s |
| Auto | 184 | 227 | 411 | 4.592 s | 2.666 s | 3.648 s |

Auto vs off was +3/−1, versus twin +4/−3, versus identical twin noise +2/−1 (twin vs off). Two-sided paired sign-test p=0.625 vs off. No family moved by three, no wrong or crashed result, no disagreement. On common answers, auto/off geometric wall ratios were 1.011 SAT and 0.971 UNSAT; the twin/off ratios were 1.011 and 1.006. The screen meets the registered non-loss and 5% PAR-2 allowances, not evidence of a general speedup. Most coverage flips occurred close to cutoff, including cases with no cut dispatch.

The automatic mask rejected 105 of the 245 passes `always` entered; only two of those rejected passes produced anything (three equivalences, no units). The rejected passes cost 52 ms total in `always`, so the density filter removes 43% of invocations but little measured work: costly misses are dense circuits. Auto entered on 140/584 case-orders and saw no yield on 98 of those. It spent 1.62 s summed in the cut stage versus 1,267.26 s summed solver wall (0.13%); the cut timer includes proof writing, but not the added distinct-output counting in congruence. The observed no-yield auto passes had median 1.22 ms, p95 61.2 ms, max 67.6 ms. Six reached the 8M-tick cap; all six had no cut consequences. This is a smaller effect than reshaping the search by admitting different equalities.

All five most expensive no-yield parents are prime-testing circuits. Across their ten broad order-cells, both policies found verified SAT answers at exactly the same conflict counts; there is no search effect here. The three largest consumed the cut cap on both orders despite 100k+ gate definitions. Density is useful for a nearly free dispatch check, not as a predictor of worthwhile wider cuts.

The proof-free one-conflict census on the first copy agreed: auto ran 70 times, always 122. Two of the 52 rejections had a consequence. In a separate replay, all 42 auto proof obligations passed (41 dispatched UNSAT claims originally under 3 s plus the unique auto raw UNSAT gain `8fa68e4a`); that gain replayed in 2.81 s solver stage and 0.68 s external check. This certifies the replay and the answer, not the discarded timed proof files.

### Linked SAT-benchmarks control (three seconds)

All four arms decided the same 98 of 126 case-orders (71 verified SAT, 27 `unsat_unchecked`); 28 timeouts each. Combined PAR-2 was 1.484 s off, 1.484 s off-twin, 1.484 s always and 1.485 s auto. Auto ran on 8/126 case-orders and found 9 equivalences across two; always ran on 67 and found 66 equivalences across eight. No coverage delta and no original-input disagreement. The fetcher bound all 504 records to the 126 pinned CNF digests. This is the 42-parent sample, not all 1,040 upstream instances.

## Why the native pass misses the two hard UNSAT parents

Hold the host, exact inputs and wall cap fixed. Proof writing disabled across this diagnostic only, to separate discovery, staging, and proof I/O. `native early` injects the exact signed unit/binary clauses from the root pass into the original DIMACS (cuts disabled at solve time); `external k3/k6` injects the external pass's clauses. Preparation is excluded deliberately. The harness retains the original input for model verification. The diagnostic's raw UNSAT statuses are **`unsat_unchecked`**; independent wider-cut evidence for these parents exists in the [previous transfer experiment](2026-11-25-cut-transfer.md).

| Parent | Off | Native k3 late | Native k3 early | External k3 early | External k6 early |
|---|---:|---:|---:|---:|---:|
| `23286d57` | 0/5 | 0/5 | 1/5 (58.0 s) | 0/5 | 5/5 (16.3–27.5 s) |
| `46241e4c` | 0/5 | 0/5 | 0/5 | 0/5 | 3/5 (37.7–43.7 s) |

The native equivalence closure implied 99.2–99.9% of the external width-3 binary pairs across these orders. The external width-6 sets contained 218–323 pairs not implied by the native closure per order. The gap remains when moving native deductions earlier or turning proof writing off. Separately, the one native-early gain was reproduced in 59.59 s with proof production and independently certified against the original formula with a composed 458 MB text DRAT (58.23 s checker wall). Early insertion did affect this order, but is not a repeatable substitute for wider support. The width ablation changes available witnesses and which cuts survive bounded selection; it does not identify any single necessary pair.

### Wider native cuts recover the missing solves

Scratch-only width 5, with the same in-solver staging, gate extractor, eight retained cuts and 8M local effort cap. The larger proof batches are charged more work. No external preprocessor; solve and produce DRAT against the original CNF. All **10/10** answers passed independent checking, versus **0/10** on both native width-3 arms. There were no cutoff-induced proof failures.

| Parent | Width-5 verified (of 5) | Equivalences | Cut phase incl. proof | Entire solver/proof output | Independent checker |
|---|---:|---:|---:|---:|---:|
| `23286d57` | 5 | 845–893 | 14.4–15.3 ms | 21.6–48.4 s | 3.6–41.4 s |
| `46241e4c` | 5 | 1,054–1,088 | 19.4–20.9 ms | 28.4–36.5 s | 4.8–55.7 s |

The route's own computation and proof emission do not account for the tens of seconds of difference: changing which equivalences the search can use does. Total producer CPU 314.6 s plus 296.2 s aggregate checker wall; 87 s batch elapsed with 13 workers. Five of the ten also completed solver plus checker within 60 s. This is direct evidence for wider support on these two parents, not for raising width universally.

A preservation run on the other ten hard-panel cells also passed: `ddc0720f` stayed 5/5 DRAT-verified at 46–58 ms solver stage (90–103 ms checker); `dd7ee2bf` went from 2/5 off and 3/5 narrow to 5/5 checked SAT at 10.7–27.6 s. Thus the width-five scratch build decided all 20 named circuit case-orders, versus 8/20 at width three and 7/20 off. This targeted 20/20 is not five extra independent parents: the panel contains four circuits.

### Wider cuts do not improve the broad score

Independent fresh orders `1792592518` and `1135106758`, same 292 parents, five-second proof-writing cap, fresh off twins. Width-5 SHA-256 `f6cc2bcd89625cdcdbb57e837312b0f3a848dff9eb01253dc76b91a1d4f93f42`. All timed UNSAT answers below are **`unsat_unchecked`**, as in the first broad lane.

| Policy | Verified SAT | UNSAT unchecked | Total raw / 584 | SAT PAR-2 | UNSAT PAR-2 | Combined PAR-2 |
|---|---:|---:|---:|---:|---:|---:|
| Off | 190 | 219 | 409 | 4.408 s | 2.845 s | 3.643 s |
| Off twin | 191 | 218 | 409 | 4.391 s | 2.865 s | 3.643 s |
| Auto, width 3 | 191 | 220 | 411 | 4.391 s | 2.816 s | 3.620 s |
| Auto, width 5 | 191 | 217 | 408 | 4.404 s | 2.886 s | 3.661 s |

Width five was +3/−4 versus off and +1/−4 versus width three, failing the registered pooled-coverage criterion. All four width-five losses against width three had **no cut dispatch** and were close to the timeout. That is not evidence of an algorithmic regression. On the other side, `8a244542` (termination analysis) gained two verified models over off and one over width three; both active arms gained the same miter order (`8fa68e4a`, unchecked in this lane). No new width-five UNSAT claim was unique relative to all three controls. No wrong result, crash or family swing of three or more.

Both widths dispatched on the same 140 case-orders; width five raised equivalences from 21,121 to 34,322 and reduced the zero-yield count from 97 to 78. Cut stage total rose from 1.61 to 4.22 s summed across workers; median 1.73 → 10.32 ms, p95 60.7 → 127.7 ms. Proof additions rose from 0.98M to 3.10M. More deductions cost real work and did not earn broad coverage here.

**Decision:** Keep the production pass at width three and leave the default `off`. The narrow auto rule is cheap and retained the targeted miter win, but it misses two stronger CEC wins; unconditional widening recovers those but does not earn a broad win. The full 20 s/100 s default-promotion gate was not run. The next candidate should select **which cones to widen**, not ask users to choose a width: use small bounded circuit simulation to propose unresolved equal outputs, try width five for their relevant cones, and retain DRAT validation for every emitted implication. Simulation is a routing hint, not a proof. Freeze the policy before fresh general and circuit cohorts, and only then run the normal default gate.

## Work ledger and reproduction

Ryzen 9 9950X, Fedora x86-64, `rustc 1.100.0`; builds and proofs on tmpfs. The release and reviewed production code were frozen at `5797a994d869a55c6432fd9bfb6e267c92f2159c`. The two additional width builds were scratch only (diagnostic capture and fixed width five). Implementation, reviews, and the final workspace/build verification reached binary freeze in about 13 minutes of elapsed work. Decompression and original digest verification took 3.5 s; both renaming pairs took 18 s and 17 s respectively.

| Phase | Runs | Batch wall | Summed solver CPU | Summed checker wall |
|---|---:|---:|---:|---:|
| Workspace-generated correctness sweep | 58 | 30 s | 82 s | 27 s |
| Checked circuit screen | 60 | 237 s | 2,524 s | 3.8 s |
| Initial broad policy screen | 2,336 | 400 s | 5,010 s | — |
| Placement / width isolation | 50 | 240 s | 2,733 s | — |
| Width-five targeted and preservation checks | 20 | 114 s | 423 s | 297 s |
| Wider broad comparison | 2,336 | 395 s | 4,963 s | — |
| Root census, linked panel, and broad proof replay | 1,130 | 72 s | 734 s | 27 s |

The separate composed proof cost 118 s elapsed on one process at a time (production then verification). The cut stage itself was under 0.34% of summed solver wall even with width five on the broad workload. Waiting on hard negative search controls, not computing cut truth tables, dominated the experiment. The two active policies cost nearly 848 CPU s each on the circuit screen, with identical yields and answer statuses; a next targeted screen should confirm which inputs dispatch at the root and run just one active policy on those, reusing the same verified result. Retain off twins for actual wall-time comparisons, not for deterministic consequence/counter probes. The width-five follow-up reused the previously checked width-three negative controls rather than burning another ten 60 s timeouts. No held-out inputs.

All scripts, commands via run records, solver and input digests, proof checker receipts, and phase logs are in the data archive linked below. From the study checkout, materialize inputs with `prepare.sh /tmp/sat-cut-transfer.k323E5` from the archive (or regenerate the previous experiment's seed files with its scripts), and invoke `run.sh` via `scripts/queue.sh` as recorded. Scratch `capture.patch` and `wide5.patch` are each applied separately to `5797a994d8`. Use `placement.py PREVIOUS_SCRATCH prepare` for the injection test, and `wide5.sh` for the matched hard width trial. `uv run --no-project python .../diagnose.py broad|width-broad|hard|linked|census` reproduces the reported aggregates from archived receipts; no solver rerun required. Original DIMACS and giant proof streams are not archived.

[Raw records, scripts, and proof receipts](2026-11-25-native-cuts-data.tar.xz), SHA-256 `7e4a280962d78547783440bdf9c4ec338e1ce3e71de12e84b1e9de79f27dea7d`. All five aggregate modes ran successfully against the extracted archive.
