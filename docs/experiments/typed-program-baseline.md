# Typed-program native census

This is the discovery-only descriptive census for the [frozen program panel](typed-program-prereg.md). Ryzen 9 9950X, Linux `7.3.4-300.fc45.x86_64`, one Bitwuzla process at a time. Native CLI checksum and flags are in the preregistration. The relevant defaults were the bit-blast BV engine, CaDiCaL as SAT backend, and selective BV abstraction enabled. The solve stopwatch excludes manifest validation and operator counting, but includes parsing, `check-sat` and native model/statistics output. The parsed statuses are telemetry, not checked answers. Transfer performance was not inspected.

## KLEE: array checks dominate, not multiplication

| Provenance block | Rows ≥100 ms | Native parse/check + model range | Native array check | Array checks | Array lemmas | Native SAT | AIG build | Native CNF encode |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `csplit` | 6 / 6 | 948–1,087 ms | 742–819 ms | 1,088 each | 2,053 each | 66–103 ms | 9–11 ms | 17–22 ms |
| `factor` | 6 / 6 | 102–313 ms | 55–175 ms | 136–258 | 458–1,446 | 22–73 ms | 3–10 ms | 6–18 ms |

The parser timer is inclusive of `check-sat` and automatic SAT model output; array checks are a nested timer, not an additive partition with parser time. They occupy 75–79% of that timer for `csplit` and 51–58% for `factor`. `csplit` produced 2,052 congruence lemmas and one access/store lemma per row, with 2,473,025 array propagation visits in each. `factor` had 206,516–572,853 visits and 447–1,396 congruence lemmas. Both blocks had zero BV abstraction lemmas. Native returned six `unsat_unchecked` and six `sat_unchecked`; every sampled KLEE row exceeded 100 ms even on the narrower native parser clock. The rows within each named utility are not independent.

The syntactic operation count alone is misleading: every `csplit` row has 194 `bvmul` occurrences, all with first operand 64-bit literal 8. Every `factor` row has one to three `bvmul` occurrences, all with first operand 64-bit literal 2. In `csplit`, a numbered `const_arr` has 2,048 pinned cells forming one constant run over indices 0..2047, and eight syntactically symbolic direct read sites (before DAG sharing). In `factor`, `const_arr2` has 768 pins over 0..767 with 14 distinct byte values, `const_arr1` has 256 pins over 0..255 with two byte values, and larger queries also pin 768 cells of `const_arr3`. These pins are original select-equality assertions over declared arrays, not semantics for unpinned indices. Bitwuzla's [array check](https://github.com/bitwuzla/bitwuzla/blob/381547632149ad52998f8ef202823d67fa694895/src/solver/array/array_solver.cpp) revisits registered selects per candidate model and checks agreement on equal evaluated indices before issuing congruence lemmas. **Decision:** investigate guarded specialization of reads from pinned tables, retaining original array behavior off the pinned domains. This is a discovery lead, not a demonstrated speedup or an argument about general assembly workloads.

KLEE raw stdout/stderr and full receipts: `/dev/shm/typed-study/program/baseline-klee/`. The original KLEE launcher used Python's timed subprocess wait with redirected file output, which overshoots exit by up to roughly 50 ms in its final polling interval; external time in that shard is therefore imprecise. Parser milliseconds provide a useful lower bound for the expensive-row classification. The checked-in launcher uses GNU `timeout` as a watchdog and blocks in the normal child wait; the KLEE baseline was not rerun after this measurement correction.

The preliminary KLEE receipts did not record `stdout_sha256` at capture. The current launcher hashes captured stdout freshly for every row; the later primary-run receipts bind their own stdout. No KLEE rows were rerun to backfill preliminary receipts.

Per-row timings in ms. `wall` is the coarse external timer; `parse` is the native inclusive parser timer.

| Query | Status | wall | parse | check-sat | array | SAT | AIG | encode | CNF clauses |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| csplit 000046 | unsat_unchecked | 1,015 | 983 | 978 | 760 | 77 | 10 | 20 | 113,377 |
| csplit 000062 | unsat_unchecked | 1,115 | 1,087 | 1,084 | 819 | 103 | 11 | 22 | 113,375 |
| csplit 000080 | unsat_unchecked | 1,015 | 969 | 966 | 757 | 74 | 10 | 18 | 113,381 |
| csplit 000098 | unsat_unchecked | 965 | 952 | 948 | 749 | 66 | 10 | 18 | 113,379 |
| csplit 000202 | unsat_unchecked | 965 | 948 | 945 | 749 | 66 | 10 | 17 | 113,379 |
| csplit 000252 | unsat_unchecked | 965 | 948 | 945 | 742 | 72 | 9 | 18 | 113,377 |
| factor 000331 | sat_unchecked | 314 | 265 | 263 | 154 | 62 | 6 | 13 | 82,976 |
| factor 000453 | sat_unchecked | 314 | 262 | 260 | 151 | 59 | 7 | 13 | 82,376 |
| factor 000711 | sat_unchecked | 214 | 201 | 198 | 116 | 38 | 6 | 12 | 78,684 |
| factor 004624 | sat_unchecked | 114 | 102 | 101 | 55 | 22 | 3 | 6 | 38,641 |
| factor 004940 | sat_unchecked | 164 | 145 | 143 | 74 | 38 | 4 | 9 | 52,726 |
| factor 004941 | sat_unchecked | 364 | 313 | 310 | 175 | 73 | 10 | 18 | 102,612 |

No KLEE row reached either deadline. The built-in CLI's 5 s cap was enabled, but these rows do not exercise it.

## CBMC discovery: expensive GCD rows are dominated by SAT

These six rows are native QF_BV inputs with no arrays. All declarations have arity zero. `define-fun` and `let` expansions are not reflected in surface counts; the CBMC script may share a subexpression or print it repeatedly. Retain all six but interpret the rows as three code blocks.

| Query | Bytes | Selected original occurrences |
|---|---:|---|
| byte_add_1 | 898,713 | 25 `bvadd`, 52 `extract`, 3 shifts each direction, 234 `ite` |
| byte_add_2 | 899,761 | 25 `bvadd`, 53 `extract`, 3 shifts each direction, 234 `ite` |
| gcd_1 | 58,855 | 18 `bvsrem`, 17 `extract`, 56 `sign_extend`, 54 `ite` |
| gcd_2 | 51,075 | 17 `bvsrem`, 17 `extract`, 39 `sign_extend`, 54 `ite` |
| gcd_3 | 51,075 | 17 `bvsrem`, 17 `extract`, 39 `sign_extend`, 54 `ite` |
| sum02 | 33,411 | 1 `bvmul`, 1 `bvudiv`, 1 `bvadd`, 33 `ite` |

The two CBMC addition inputs came from near-identical C files (one initially sets `a`, the other `b`). The GCD rows share the signed-char remainder loop; width extensions in the generated query should not be confused with independent heavy 32-bit operands.

Native CBMC timings below are from the director's [primary runner](../../scripts/typed-race.py), not duplicate solves. Raw receipts including stdout hashes: `/dev/shm/typed-study/shared/primary-discovery/runs.jsonl` (`split=discovery`, `arm=native`, `source=cbmc-*`). Times in ms; all rows are `unsat_unchecked`, none hit a deadline.

| Query | Wall | Parse inclusive | Preprocess | AIG | Encode | SAT | CNF clauses |
|---|---:|---:|---:|---:|---:|---:|---:|
| byte_add_1 | 12.6 | 10 | 4 | 0 | 0 | 0 | 916 |
| byte_add_2 | 14.1 | 11 | 4 | 0 | 0 | 1 | 1,088 |
| gcd_1 | 709.4 | 705 | 1 | 5 | 17 | 680 | 144,706 |
| gcd_2 | 3,608.4 | 3,604 | 1 | 4 | 15 | 3,581 | 136,118 |
| gcd_3 | 3,338.5 | 3,334 | 1 | 5 | 18 | 3,308 | 136,118 |
| sum02 | 6.9 | 4 | 0 | 0 | 1 | 1 | 12,058 |

Three of six CBMC rows exceed 100 ms, all siblings in the GCD block. Native SAT time accounts for 96–99% of their total wall; all six CBMC rows reported zero BV abstraction lemmas. Thus the expensive CBMC rows do not corroborate a pinned-array bottleneck. Keep these as a separate correctness-model workload and zero-array control for the range pass, not evidence of cross-source applicability. The [non-KLEE source-syntax scan](typed-program-exposure.md) also found no matching in-scope QF_ABV row; it cannot rule out native opportunities missed by the proxy.

## Clock footprint

Cold archive download walls were 93.81 s for QF_ABV and 1,643.91 s for QF_BV, started together. The KLEE-only archive sample pass took 1.50 s with the archive local; the combined hash/extract/freeze pass took 11.98 s once both downloads were available (14.12 s including QF_BV release MD5 validation and path checks). The 12-query KLEE discovery census took 7.65 s launcher elapsed. The complete [32-row manifest](typed-program-manifest.tsv) SHA-256 is `33e1ebae29911816e596bed8c0a71440a3f079f46fc9a1bc769a2e922e8f12e6`.

The CBMC native cells sum to 7.690 s external wall (not the elapsed time of the director's multi-arm job). The supplemental static pass took 235.79 s. This census supports a KLEE-specific discovery mechanism, not a deployment or cross-source transfer decision.
