# sat-smt on the custom_ir SMT-LIB2 corpus (2026-12-04)

## Hypothesis

`sat-smt` (word-level rewriting, bit-blasting into `sat-cdcl`, lazy arrays and
uninterpreted functions, the exhaustive CPU word evaluator) decides every
SMT-LIB2 query the sibling `custom_ir` workspace emits with the same answer as
Z3, at no worse end-to-end latency, so `custom_ir` can run those suites offline
without Z3.

## Baseline and setup

- Z3 4.15.3, the binary of the `z3-solver==4.15.3.0` wheel that `custom_ir`'s
  `tools/verify_rules.py` pins.
- `sat-solver smt` from `69a4c980e4` (clean tree), `cargo build --release -p sat-cli`.
  The `smt` subcommand does not restart itself with the huge-page tunable.
- `custom_ir` at `9e3e5eb734`.
- AMD Ryzen 9 9950X (16 cores, 32 threads), 91 GiB RAM, Linux 7.3 (Fedora).
- Sequential, one process per query, best of three wall-clock runs per solver,
  process start-up included (minimum over the corpus: Z3 3.95 ms, `sat-solver`
  0.38 ms). Default limits on both sides; no timeouts were hit.

## Corpus (1,096 queries)

Dumped by throwaway tests (not committed) that call the `custom_ir` emitters:

| Family | Queries | Source |
|---|---:|---|
| `fuzz` | 1,041 | `ir_core::smt::equivalence(f, canonicalize(f))` for every acyclic, FP-free `ir_fuzz::generate(seed, i)`, seeds 1–8, i < 200 (translation validation, widths up to 128 bits, `bvurem`/`bvsdiv`/`bvmul` on 64- and 128-bit words) |
| `equiv` | 17 | `ir-passes/examples/equiv_suite` cases (`tools/verify_equiv.py`'s queries; 8 `sat` controls) |
| `irsmt` | 38 | `ir-core/tests/common/smt_cases.rs`: boundary, dynamic-branch and input-event cases under both memory contracts (`QF_BV`, `QF_UFBV`) |

## Commands

```sh
# for each FILE in the corpus, three times each, keep the minimum wall time
target/release/sat-solver smt FILE
z3 FILE
```

## Results

Answers: 1,096 / 1,096 identical (1,060 `unsat`, 36 `sat`: every `fuzz` query is
`unsat`; 8 `equiv` and 28 `irsmt` queries are `sat` controls). The `sat-smt`
answers are not certified here: UNSAT comes from `sat-cdcl` without a checked
DRAT proof (`unsat_unchecked` in this repository's terms), and agreement with Z3
is the evidence. Models are validated against the asserted terms by `sat-smt`
itself before `sat` is printed.

| Family | n | sat-smt total, s | Z3 total, s | sat-smt p50 / p90 / p99 / max, ms | Z3 p50 / p90 / p99 / max, ms | Geomean sat-smt / Z3 |
|---|---:|---:|---:|---|---|---:|
| `fuzz` | 1,041 | 4.62 | 10.92 | 1.0 / 4.3 / 116.4 / 297.7 | 9.3 / 17.6 / 27.8 / 45.9 | 0.139 |
| `equiv` | 17 | 0.02 | 0.09 | 0.7 / 3.1 / 5.4 / 5.5 | 4.6 / 8.0 / 11.4 / 11.9 | 0.169 |
| `irsmt` | 38 | 0.03 | 0.18 | 0.5 / 1.1 / 1.4 / 1.4 | 4.6 / 6.4 / 7.3 / 7.4 | 0.131 |

`sat-smt` was slower on 40 queries, 21 of them above 50 ms. All 40 are `fuzz`
translation-validation queries dominated by many 64- and 128-bit `bvurem`/`bvsdiv`
terms (the slowest, `fuzz_tv_s3_073`: 119 `bvurem`, 297.7 ms against Z3's 23.7 ms),
which `sat-smt` bit-blasts as full dividers.

Raw rows: [`2026-12-04-sat-smt-custom-ir-corpus.jsonl.gz`](2026-12-04-sat-smt-custom-ir-corpus.jsonl.gz)
(`file`, `family`, `sat_smt_ms`, `z3_ms`, and both answers).

## Conclusion

Supported for this corpus: identical answers, and lower latency on 1,056 of
1,096 queries, mostly because these queries are small and Z3's start-up alone
is about 4 ms. Total wall time is 4.7 s against 11.2 s. The tail is worse:
wide division and remainder cost up to 25× Z3's time (`fuzz_tv_s4_198`: 148 ms
against 6 ms).

Decision: continue. `custom_ir` runs these suites offline on `sat-smt` and keeps
Z3 as an ignored cross-check. A word-level treatment of wide `bvurem`/`bvudiv`
(by-constant rewriting, shared dividers for equal operands) is the next lever
for the tail; it is not a claim about SMT-COMP-style benchmarks, which were not
run.
