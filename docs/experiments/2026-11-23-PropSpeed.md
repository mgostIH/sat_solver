# Propagation data layout and blocker reuse

Baseline `ea9cbca9171d9494f856192c9ebd4f77c2d2ee2d`, Ryzen 9 9950X. Hypothesis: co-locating decision level and reason (with a trail position for chronological backtracking) improves assignment locality, at the cost of sparser level-only accesses. A second, independent candidate caches the first watched literal's value across the replacement scan, rather than loading it again on the conflict path. Neither candidate is allowed to change the search or proof. Retention requires identical decisions, propagations, conflicts, restarts, ticks and proof bytes on all eight, and at least 2% geometric-mean cycle improvement with cycles lower on at least six instances. These are development instances; this is not a promotion gate.

Correction by the director, 2026-11-23: the row labelled `546f8e06` (hardware-model-checking) was measured on a different file. The scripts paired that ID with the file `c4f70c…`, which is `e8f7859e` (family fdmus, UNSAT, 4,626 variables); the real `546f8e06` is satisfiable with 147,004 variables. The numbers in that row are valid for `e8f7859e`; the label and family are not. The other seven pairings were checked against the manifest. The conclusion does not depend on this row.

## Baseline profile

The eight inputs are selected by the first-column ID in `benchmarks/sets/dev-race.tsv`; the second-column SHA-256 names the file in `/tmp/sat-bench-cache`. Commands, for each input, were `perf stat -x, -e instructions:u,cycles:u,cache-misses:u,L1-dcache-load-misses:u -- target/release/sat-solver --conflicts 20000 --seed 13 INPUT` three times, and `perf record -o /tmp/PropSpeed/ID.perf.data --max-size 512M -- target/release/sat-solver --conflicts 20000 --seed 13 INPUT`. `perf report --stdio --no-children` reports self cycles. The Kissat orientation command was `perf stat -x, -e cycles:u -- tools/bin/kissat --conflicts=20000 -n --no-binary INPUT`. These measurements were sequential but **under shared load**. Kissat does different work, including preprocessing; its whole-process cycles divided by reported propagations are orientation only, not a matched-work comparison. `-n` omits models, so Kissat SAT results are not used as evidence; its UNSAT results are unchecked.

| Instance | Family | Propagation self samples | Kissat whole-process cycles / propagation |
|---|---|---:|---:|
| 8fa68e4a | miter | 50.24% | 285.5 |
| 2dcc525c | cryptography | 49.29% | 1365.7 |
| 22df1827 | hamiltonian | 68.64% | 859.9 |
| d429ab8e | random-csp | 38.80% | 425.1 |
| dd5a1f73 | edge-matching | 23.70% | 369.9 |
| ab2a24f0 | diagnosis | 17.37% | 386.2 |
| 546f8e06 (actually fdmus `e8f7859e`, see correction) | fdmus | 34.73% | 1179.3 |
| 8a244542 | termination-analysis | 37.16% | 340.7 |

The edge-matching propagation annotation has 596 samples: the hot watch scan includes the watch head and blocker-value loads, blocker test, and copying retained watch words (notably 3.27% at the second retained-watch store and 2.33% at the first; percentages are within this function, with sampling skid). Long-clause loads, scans and assignment stores are also inside the same function; the available instruction-level samples do not support defensible separate aggregate shares for those categories. The watch-list loop reloads the values base around stores. Kissat's `tools/src/kissat/src/proplit.h` caches `values`, `assigned`, `arena` and watches pointers locally, copies watch heads immediately, uses an XOR to identify the other watched literal without first swapping it, and delays new long watches; it also scans from its saved position with a wrap. We tested only the local other-literal value reuse described above; these other differences were not separately tested.

## Identity

For both candidate binaries, running `--conflicts 20000 --seed 13 INPUT PROOF` gave byte-identical proofs to baseline for every row and identical counters below. `sat-solver` independently checks SAT models. Both UNSAT baseline proofs were verified with `target/release/sat-bench check-proof --timeout 180 --drat-trim /home/dennis/Desktop/Coding/sat_solver/tools/bin/drat-trim INPUT PROOF`; candidate proofs are byte-identical. UNKNOWN proofs are partial streams, not evidence of UNSAT. IDs refer to original manifest IDs, not the cache filenames.

| Instance | Decisions | Propagations | Conflicts | Restarts | Ticks | Result |
|---|---:|---:|---:|---:|---:|---|
| 8fa68e4a | 1167949 | 52891808 | 8477 | 843 | 80772550 | UNSAT, verified |
| 2dcc525c | 400094 | 29954345 | 20000 | 1498 | 154140274 | UNKNOWN |
| 22df1827 | 41870 | 2825151 | 20000 | 809 | 19518350 | UNKNOWN |
| d429ab8e | 40677 | 3913620 | 20000 | 216 | 10828912 | UNKNOWN |
| dd5a1f73 | 368264 | 6507176 | 20000 | 675 | 13688237 | UNKNOWN |
| ab2a24f0 | 29161 | 10608120 | 2246 | 148 | 26026097 | SAT, model checked |
| 546f8e06 | 53265 | 1004201 | 11728 | 757 | 3280809 | UNSAT, verified |
| 8a244542 | 49317 | 17828231 | 11439 | 560 | 40782422 | SAT, model checked |

## Initial instruction screen

Median whole-process user instructions from three runs, baseline / packed assignments / blocker-value reuse. These were under shared load; cycle and wall-clock conclusions require the separately locked paired experiment. The 12-byte packed record makes assignment metadata adjacent but triples the stride of the previous four-byte level-only vector. Lucky's fixed budget remained based on the original two words per variable to preserve trajectory.

| Instance | Baseline | Packed | Reuse |
|---|---:|---:|---:|
| 8fa68e4a | 23126744651 | 23133334509 | 23343221984 |
| 2dcc525c | 39198958453 | 39330882043 | 40224148450 |
| 22df1827 | 3583476611 | 3601090462 | 3730503724 |
| d429ab8e | 3604312329 | 3624412938 | 3667361255 |
| dd5a1f73 | 7916239872 | 7932328807 | 7968963116 |
| ab2a24f0 | 14578439151 | 14582136814 | 14638708102 |
| 546f8e06 | 917383670 | 921162960 | 937123533 |
| 8a244542 | 14278110100 | 14280939514 | 14434153432 |

Additional shared-load `perf record` runs of the packed binary give baseline → packed self-sample shares for `propagate` of 68.64% → 71.02% on hamiltonian and 49.29% → 48.42% on cryptography. The `search` symbol, which contains inlined level-only analysis and LBD work, is 14.63% → 13.39% and 13.47% → 14.58%, respectively. These are relative shares of total samples, not absolute costs of the readers or assignment stores; the profile does not isolate the two effects. Median whole-process L1 data-load misses baseline → packed were 92,413,382 → 89,536,715 and 625,512,528 → 650,005,112 respectively, also under load. This provides no clean evidence that packing improves either side.

Compact raw counters and proof hashes: [data](2026-11-23-PropSpeed-data.jsonl).

## Locked paired measurements and decision

Three sequential repetitions per arm, in the fixed order baseline, packed, reuse for each repetition; one solver at a time. The actual command was `/usr/bin/flock /tmp/sat-machine.lock timeout 550 /tmp/PropSpeed/paired.sh`, whose inner command for every arm and instance was `/usr/bin/time -f '%e' -o TIME perf stat -x, -o STAT -e instructions:u,cycles:u -- BINARY --conflicts 20000 --seed 13 INPUT`. Binaries were separately built from the baseline and the two independent candidate source versions. Table cells are median user instructions / user cycles / elapsed seconds. `/usr/bin/time` rounds wall time to 0.01 s. Raw per-repetition measurements are in [quiet data](2026-11-23-PropSpeed-quiet.jsonl). The cooperative machine lock excludes other benchmark jobs honoring it, not unrelated system activity.

| Instance | Baseline: instructions / cycles / seconds | Packed: instructions / cycles / seconds | Reuse: instructions / cycles / seconds |
|---|---:|---:|---:|
| 8fa68e4a | 23128391558 / 13835149254 / 2.56 | 23133330323 / 14288241482 / 2.64 | 23343216146 / 13844295879 / 2.57 |
| 2dcc525c | 39209613625 / 28450375028 / 5.25 | 39330884103 / 30765074022 / 5.68 | 40224141285 / 29165100484 / 5.37 |
| 22df1827 | 3583577090 / 2221243297 / 0.41 | 3601091028 / 2243053945 / 0.42 | 3730503805 / 2203518317 / 0.41 |
| d429ab8e | 3604586939 / 1704650233 / 0.32 | 3624413494 / 1725204297 / 0.33 | 3667362338 / 1698180767 / 0.32 |
| dd5a1f73 | 7918410985 / 3106212936 / 0.58 | 7932331529 / 3082692776 / 0.58 | 7968962193 / 3023891158 / 0.57 |
| ab2a24f0 | 14578131683 / 8597196447 / 1.61 | 14582129087 / 8526994627 / 1.60 | 14638708907 / 8608786758 / 1.61 |
| 546f8e06 | 917496132 / 449173943 / 0.09 | 921164175 / 457232511 / 0.09 | 937124286 / 449514009 / 0.09 |
| 8a244542 | 14272361202 / 7240604910 / 1.35 | 14280937776 / 7295115141 / 1.36 | 14434152569 / 7333805109 / 1.36 |

Packed assignments lowered cycles on only 2/8 and had a geometric-mean candidate/baseline ratio of 1.0179 (1.79% more cycles). Reuse lowered cycles on 3/8 and had a ratio of 1.0002 (0.02% more). Both fail the predeclared retention criterion and are discarded. Neither mechanism is ruled out for other layouts or workloads; there is no independent measurement here of assignment-only cost or of level-only reader cost. The final branch retains baseline solver code.

After discarding the candidates, `cargo test --workspace`, `cargo clippy --workspace --all-targets`, and `cargo fmt --all --check` were run on the final branch.
