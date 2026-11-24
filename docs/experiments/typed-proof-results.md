# Native bit-vector proof workloads

The panel was selected by [source correspondence](typed-proof-prereg.md), not by solve results. It contains 13 discovery and 8 withheld transfer inputs drawn from five named project/generator blocks. Averroes’ six hardware queries and Brummayer–Biere’s six overflow queries are counted as different input rows but not independent projects within their blocks. No candidate comparison, speedup, or deployment claim follows from the census.

## Source syntax

Each of the 13 discovery inputs contains one standard `check-sat` under `QF_BV`. The top-level command envelope is `set-info`, `set-logic`, zero-arity `declare-fun`, `assert`, `check-sat`, `exit`. Syntactic operator counts include indexed heads (e.g. `((_ extract …) x)`) and exclude comments and strings. Counts reflect source occurrences, not distinct DAG terms after parsing/preprocessing: overloaded `ite` and equality are counted separately from named BV operators, and the lack of source `xor` does not exclude affine subterms or XOR gates from bit-blasting.

| Native source feature | Rows with feature | Occurrences |
|---|---:|---:|
| `bvand` | 6/13 | 617 |
| `bvnot` | 6/13 | 595 |
| `bvor` | 1/13 | 8 |
| Any explicit named BV bitwise op | 7/13 | 1,220 |
| `bvxor`, `bvxnor`, Bool `xor` | 0/13 | 0 |
| `bvmul` | 7/13 | 16 |
| `bvadd` | 4/13 | 78 |
| `extract` | 11/13 | 550 |
| `concat` | 11/13 | 103 |
| Indexed rotates | 1/13 | 20 |

The compiler case and overflow templates are natural words-plus-multiplication obligations; the Averroes rows use mostly ITE, equality, predicates and low-width wiring rather than explicit word-bitwise connectives. This panel cannot directly establish prevalence of named parity across all theorem-proving workloads or within a Lean goal corpus. The untouched split was not included in this census.

## Discovery baseline

Native Bitwuzla 0.11.0 (binary hash and commands in the preregistration), one process at a time on Ryzen 9 9950X/Linux x86-64, not an otherwise-idle timing comparison. Native per-file statistics and raw stream hashes are in [typed-proof-native.jsonl](typed-proof-native.jsonl); raw streams are in `/dev/shm/typed-study/proof/typed-proof-raw` under each manifest-relative path with `.stdout`/`.stderr` appended.

| Input (basename) | End-to-end ms | Native status |
|---|---:|---|
| `counterexample.dump.ia32_Mul_base_disp--Add32.load32.Mul32.Mulh_u32.0005.smt2` | 16.340 | `unsat_unchecked` |
| `smulov1bw32.smt2` | 5,001.945 | `timeout_native` |
| `smulov2bw032.smt2` | 12.673 | `unsat_unchecked` |
| `smulov3bw0032.smt2` | 5.441 | `unsat_unchecked` |
| `smulov4bw0032.smt2` | 3.955 | `sat_unchecked` |
| `umulov1bw032.smt2` | 40.356 | `unsat_unchecked` |
| `umulov2bw0032.smt2` | 6.273 | `unsat_unchecked` |
| `QF_BV_counter_v_cc_ref_max.smt2` | 2.565 | `sat_unchecked` |
| `QF_BV_bv8_bv_h_CRC_cc_ref_max.smt2` | 3.141 | `sat_unchecked` |
| `QF_BV_bv_bv_h_TicTacToe_cc_reg_max.smt2` | 8.868 | `unsat_unchecked` |
| `QF_BV_h_Rrobin_cc_reg_max.smt2` | 1.629 | `unsat_unchecked` |
| `QF_BV_usb_phy_cc_ref_max.smt2` | 10.804 | `sat_unchecked` |
| `QF_BV_v_Unidec_cc_ref_max.smt2` | 36.862 | `sat_unchecked` |

12/13 returned a solver answer (7 UNSAT, 5 SAT; none correctness-checked in the census). Exactly one crossed 100 ms, namely the `unknown` from the native watchdog; 0 external kills and 0 parse/process failures. Bitwuzla sets its CLI timer before parse/solve and resets it after parsing/executing the stream, before final statistics; the native timer is not an exact bound on whole-process wall. In this run it stopped the long row within 2 ms of 5 s and emitted stats. The decoded source is not itself verified against hardware RTL or compiler semantics; no unchecked answer is used as evidence of either correctness or solver capability beyond the observed behavior.

## Acquisition and cost

The [fetch list](typed-proof-fetch.tsv), [archive pin](typed-proof-archive.tsv) and [input manifest](typed-proof.tsv) suffice to recreate the files without any workloads in the repository. The shared archive download took approximately 28 min (21:20:51 to 21:48:30, CET); source discovery and protocol preparation overlapped it. Full archive SHA-256 and published MD5 agreed, and a full second extraction matched all 21 frozen member hashes. Final re-extraction/fetch manifest comparison took about 10 s and the native discovery batch about 5 s, including the one timeout. The eight transfer inputs were acquired and hashed, not inspected for operator counts or executed in this census.
