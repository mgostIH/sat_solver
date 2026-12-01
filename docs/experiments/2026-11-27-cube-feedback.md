# When failed-cube feedback helps CDCL

**Decision:** keep failed-cube feedback opt-in. A small cap reversed the old `log2` result; a threefold larger cap brought the regression back. Replaying already known failed cubes at zero evaluator cost improved both studied families. Neither result validates a default on new applications. For raw binary modular CNF, quotient recovery now reconstructs some models, including the previously missed published mod-26 sample, but is still encoding-sensitive and not a speedup on that small sample.

Scratch `/tmp/cube-feedback.jQJsus`; base `205400c4299fc0a0f911118b409436d137731c33` plus the prior [proof-off prototype](2026-11-27-live-subcube-followup.md) and the archived scratch patch. One pinned logical worker (core 11) on 9950X, huge-page launch tunable `glibc.malloc.hugetlb=1`, no GPU or held-out inputs, concurrent machine load not excluded. [Raw JSONL, inputs for sample checks, patch, scripts and replay](2026-11-27-cube-feedback-data.tar.xz), SHA-256 `31bbf1f00ca1e13f441d3ed39dc0ed1ca983bee465b7583cfadde97d26c5c253` (556,152 bytes).

## Separating evaluation cost from search guidance

The frozen panel reused the same exact CNF/DAG pairings: 12 scoped EPFL `log2` cases (three targets, signed reorders are not independent) and six independently generated 40-bit factors. Width 12, 16,384 512-lane packets per solve, 1.5 s search deadline including parsing and exact graph rebinding, three randomized-order repeats. Every counted SAT witness was checked against its original DIMACS; the `log2` models also replayed on the original BLIF. Timed SAT includes the independent CNF check, not the additional source replay. No recovery charge (DAG supplied). Coverage below is per-case median result across the three repeats; mean PAR-2 takes the mean of per-case medians with a 3 s penalty for a miss. Evaluator time is a median over all repeats in the lane. All cases in this panel are known SAT; no UNSAT claim.

| Mode | `log2` checked / PAR-2 | `log2` evaluator median | Factors checked / PAR-2 |
|---|---:|---:|---:|
| Plain CDCL | 9/12 / 1,669 ms | 0 ms | 5/6 / 1,206 ms |
| Witness only, uncapped evaluator | 11/12 / 1,283 ms | 321 ms | 5/6 / 1,231 ms |
| Witness + clauses, uncapped evaluator | 4/12 / 2,259 ms | 1,123 ms | 5/6 / 742 ms |
| Witness only, 150 ms evaluator cap | 8/12 / 1,729 ms | 150 ms | 4/6 / 1,483 ms |
| Witness + clauses, 150 ms cap | 10/12 / 1,463 ms | 150 ms | 5/6 / 739 ms |
| Witness only, 350 ms cap | 10/12 / 1,427 ms | 322 ms | 5/6 / 1,232 ms |
| Witness + clauses, 350 ms cap | 5/12 / 2,175 ms | 350 ms | 5/6 / 740 ms |
| Replay, ignore matched guards | 9/12 / 1,673 ms | 0 ms | 5/6 / 1,201 ms |
| Replay, apply matched guards | 10/12 / 1,498 ms | 0 ms | 6/6 / 620 ms |

**Replay control:** separately captured misses from witness-only and combined runs, deduplicated, and audited every one of the 64,542 fixed/signed cubes by complete rescan after exact CNF/DAG binding. The audit rejected two positive controls from independently checked SAT assignments. Both timed replay modes perform lookup only on visited exact root cubes, with no evaluation or model supplied by the callback. Only the apply arm routes matches into the same immediate conflict importer as live feedback. Across the three repeats it applied 36,432 matches on `log2` and 35,355 on factoring; the ignore control saw 22,914 and 123,747 matches respectively. Lookup/parse and the clauses' actual solver effects are timed; generating/auditing the frozen table is not. This oracle is a diagnostic, not a deployable speed claim, and coverage changes when feedback steers search to different cubes.

**Clock-independent cap follow-up**, same 12 `log2` cases, same starting CNF/DAG and binary, three more repetitions, 1.5 s wall cutoff: at a cap of **1,024 packets**, witness-only **8/12 / 1,757 ms**, combined **12/12 / 1,129 ms**; median evaluator time **127.0/126.4 ms**. Combined checked all 36 runs. At **3,072 packets**, witness-only **10/12 / 1,424 ms**, combined **5/12 / 2,179 ms**; median evaluator time **320.0/387.3 ms**. The caps were set after the time-cap results and do not validate the selected value on new targets. The actual evaluation work remains trajectory-dependent even with the same ceiling. In particular, the worse larger-cap outcome is not a timer artifact; the experiment does not distinguish bad later guards from the work and search they displaced. Next gate: freeze the small cap before seeing new independent circuit families, then charge miss-path and proof costs. Don't deploy unbounded feedback or hard-code a winner from one family.

## Binary modular CNFs: recognize the quotient, not the benchmark

The original strict prototype found exact adder sums but demanded the same row-local quotient coefficient everywhere. It missed the published binary mod-26 sample on both orders and fresh mod 6/26. Diagnosis: after exact row normalization, the same source mod-26 system exposed quotient strides **13 and 26**, even though no quotient bit was directly fixed by a unit in the published sample. The v2 scratch path groups proportional positional coefficient columns, uses a single row-local word as the quotient, eliminates modulo the **common gcd** of the strides, and checks lifts against original one-word range clauses and each row's **full stride** before reconstructing and checking the CNF. Lift combinations capped at 4,096. No source modulus, port mapping or coefficients supplied to the recognizer. The generator map is used only in an independent source-product audit.

| Binary input | Blind result | Elimination modulus / possible lifts |
|---|---|---:|
| Published 3×3 mod 26, original + signed | 2/2 checked; 49.7–50.7 ms median recognizer wall | 13 / 8 |
| Fresh mod 6, original + signed | 2/2 checked | 3 / 64 |
| Fresh mod 26, original + signed | 1/2 checked | 13 / 8 on the hit |
| Fresh mod 31, original + signed | 1/2 checked | 31 / 1 on the hit |
| Fresh mod 49, original + signed | 2/2 checked | 49 / 1 |

Fresh dense invertible 3×3 matrices drawn at seed 52431129 with the [same pinned upstream encoder](https://github.com/vzhn/sat-inv-matrix-py/tree/6bfcdafea648913655d4d838d8a9adc847925c11). Both signed misses lost positional word structure, not ring solvability. Six control orders (integer encoding, noninvertible matrix, and wrong inverse bit, each in original/signed order) all declined. Each row was run in three fresh processes; 24 models checked against the exact CNF and source product. The published small case was previously solved by regular Rust/Kissat in 21/35 ms on the same machine in a different experiment. These timings establish recovery, not a speedup or coverage across encoders. Do not generalize prime-specific recognizers; only test this route next if harder independent binary encoders expose recoverable local quotients.

**Verification:** `cargo test --offline -p sat-cdcl --lib solver::root_cubes` passed 9/9; the scratch release binary built, the 486-run primary panel and 144-run packet check completed, and the modular panel passed its model/source audits. A fresh extraction checked all 74 manifest files, reproduced the primary scorecard byte-for-byte, and independently checked the bundled factor and eight modular witnesses. No production or default changes.
