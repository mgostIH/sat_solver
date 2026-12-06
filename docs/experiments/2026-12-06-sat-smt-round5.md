# sat-smt round 5: a division bridge for the multiplicative invariant (2026-12-06)

## Hypothesis

Round 4 ([`2026-12-05-sat-smt-round4.md`](2026-12-05-sat-smt-round4.md)) left
`custom_ir`'s division-free invariant `zext(q)·zext(d) + zext(r) = zext(n)`
inconclusive on Pokémon Emerald's real `__udivsi3` and `__divsi3` (4 G and 20 G
ticks). The obligations there combine bounded loop variables whose low or high
bits are fixed, conditional bit updates (`ite` trees over `x | k` and `x + k`),
products of those trees, and continuation steps of a shift-subtract division
from a bounded residual.

The hypothesis: generic word-level rewrites that expose fixed bits, factor
common bases out of bounded `ite` trees, distribute products over disjoint or
carry-free offsets, and relate a division to its continuation from a residual
let the multiplicative invariant prove the real helpers, without changing any
answer on the existing query sets and without growing the term store without
bound.

## Changes (`4d80593`, review fix `ebdb93d`)

- **Fixed-bit exposure.** Preparation exposes the constant leading and trailing
  bits of bounded variables as `concat` pieces (the defining roots are kept for
  model recovery). A second domain pass picks up masks that split assumptions
  make constant.
- **`ite` base factoring.** A common base factors out of bounded `ite` trees
  whose arms are `x | k` or `x + k`.
- **Product distribution.** Products distribute through disjoint ORs and
  carry-free zero extensions; a product with a constant-leaf `ite` becomes
  branches or shifted partial rows. Unsigned borrows normalize, and guarded
  non-wrapping decrements cancel.
- **Division continuation.** Preprocessing cancels shared summands under
  asserted equalities (anchors stay opaque) and adds bounded signed and unsigned
  division continuation and residual-range lemmas. Candidates are looked up
  without interning terms, at most 64 probes per identity.
- **Term limit.** ROM and array extensionality index sets stop materializing
  past the term limit. A contradiction found by the first domain pass answers
  `unsat` before any singleton constant is interned (`ebdb93d`; before, a store
  at its limit turned it into `unknown`).

## Baseline and setup

- Z3 4.15.3, the binary from the `z3-solver==4.15.3.0` wheel that `custom_ir`'s
  `tools/verify_rules.py` pins.
- Round 4: `sat-solver smt` at `67aed53`. Round 5: `sat-solver smt` at
  `ebdb93d`, SHA-256 `28e7dcfcdab2b480633ed37744f2955de5435399f110667caa0fc110e1e7439e`.
  Both built with `cargo build --release -p sat-cli`.
- AMD Ryzen 9 9950X (16 cores, 32 threads), 91 GiB RAM, Linux 7.3 (Fedora).
- **Queries.** The same sets as round 4: the 1,096-query `custom_ir` corpus, 105
  division/product queries, 30 QF_FP queries and the 32 generated satisfiable
  queries ([archive](2026-12-05-sat-smt-round4-queries.tar.gz)).
- **Timing.** Each (query, solver) pair runs as a separate process; the minimum
  wall-clock time over repeats counts, start-up included, default limits. The
  corpus ran three times per pair, one process at a time and 12 at once; the
  division/product and FP sets once, 12 at once, with a 25 s timeout; the
  generated set three times, 12 at once. Nothing else ran during the timings.

## Results

### Corpus

Answers are identical across the three solvers on all 1,096 queries (1,060
`unsat`, 36 `sat`).

| | Round 4 | Round 5 | Z3 |
|---|---:|---:|---:|
| Sequential total | 1.23 s | 1.18 s | 10.76 s |
| Sequential p50 / p90 / p99 / max | 0.99 / 1.58 / 2.60 / 34.8 ms | 0.96 / 1.50 / 2.59 / 35.5 ms | 8.7 / 16.3 / 26.8 / 41.2 ms |
| Geometric mean of time / Z3 time | 0.114 | 0.110 | — |
| Queries slower than Z3 | 1 | 1 | — |
| 12 concurrent: total | 1.33 s | 1.32 s | 14.21 s |
| 12 concurrent: p99 / max | 3.1 / 35.5 ms | 3.0 / 36.3 ms | 35.9 / 52.2 ms |

The query slower than Z3 is still `fuzz_tv_s7_154` (35.5 ms; Z3 8.1 ms). The
largest change is `fuzz_tv_s4_156`: 14.9 ms → 1.4 ms. The largest slowdown is
`equiv_arm-diamond`: 5.4 ms → 6.8 ms.

### Division and product identities

105 queries, 12 concurrent, 25 s timeout. Both rounds solve all 105 (77 `unsat`,
28 `sat`); Z3 times out on 23. Where solvers answer, they agree. On the 82
queries all three decide, the totals are 0.107 s (round 4), 0.096 s (round 5)
and 84.3 s (Z3); the slowest round 5 query takes 4.1 ms.

### QF_FP

30 queries, 12 concurrent, 25 s timeout. All three decide the same 27 and time
out on the same three (`unsat_add_comm_f64`, `unsat_monotone_add` at both
widths). On the 27: 6.93 s (round 4), 7.01 s (round 5), 36.93 s (Z3). Z3 is
faster on the same two queries as in round 4, by at most 1.0 ms. No FP code
changed this round.

### Generated satisfiable queries

All 32 answer `sat` with every solver: 0.023 s (round 4), 0.021 s (round 5),
2.18 s (Z3).

### Z3 differentials

`SAT_SMT_Z3_CASES=3000 cargo test --release -p sat-smt --test differential -- --ignored --nocapture`
on `ebdb93d` (735 s), no disagreement anywhere:

| Generator | Agree / cases | Notes |
|---|---:|---|
| Random `QF_AUFBV` scripts | 3,000 / 3,000 | |
| Nested `ite` products (new) | 3,000 / 3,000 | 1,816 `sat`; no unknowns |
| Sum anchors with nested comparisons (new) | 3,000 / 3,000 | 1,541 `sat`; no unknowns |
| Offset products and Euclidean identities | 2,367 / 3,000 | 344 `sat`; 89 `sat-smt` and 556 Z3 unknowns (round 4: 2,371, 89 `sat-smt` unknowns) |
| Wide arithmetic with scopes | 10,668 / 12,000 | 40 `sat-smt` unknowns (round 4: 44); Z3 707.5 s, `sat-smt` 27.8 s |

`SAT_SMT_Z3_CASES=3000 cargo test --release -p sat-smt --test fp_z3 -- --ignored`:
folded FP values agree on 2,651/2,651 closed expressions; 2,994 of 3,000 random
`QF_FP` scripts are decided by both and agree, and Z3 accepts 1,410/1,410 of
`sat-smt`'s models.

### Emerald (through `custom_ir`)

Release `custom-ir` at `custom_ir` `d013fcd` against round 4's `eeed62f`,
serial, one run each, 4 G work ticks per query (see `custom_ir`'s REPORT):

| | Round 4 | Round 5 |
|---|---|---|
| `__udivsi3 --inductive --invariant multiplicative` | inconclusive, 13.5 s | **proved, 0.20 s** |
| `__divsi3 --inductive --invariant multiplicative` | inconclusive, 13.1 s | **proved, 0.41 s** |
| `__udivsi3 --inductive` (quotient invariant) | proved, 28.5 s | proved, 31.6 s |
| `__divsi3 --inductive` (quotient invariant) | proved, 39.8 s | proved, 49.7 s |
| `__modsi3 --inductive`, `r0 ≤ 0x1fffffff` / `r0 ≥ 0xe0000001` | proved, 32.8 / 34.0 s | proved, 32.9 / 28.4 s |
| `__udivsi3 --mutant`, 2 G ticks | counterexample, 5.9 s | inconclusive, 10.4 s |
| `__udivsi3 --mutant`, 4 G / 16 G ticks | — | inconclusive, 21.5 s / counterexample, 40.2 s |

The multiplicative invariant now proves both helpers in under half a second.
The quotient-invariant exports with a second result (`--extra-results`, the
quotient's magnitude in `r2`) take 36.4 s and 52.0 s at 40 G ticks. Two costs remain: the
mutant search (no loop annotations) needs 16 G ticks instead of 2 G, and the
quotient-invariant `__divsi3` proof is 25% slower. Neither was bisected;
`custom_ir`'s exact engine also changed this round.

### Term limit

The new lookups intern nothing until a candidate matches, and the review found
one path (singleton constants after a contradiction) that could still spend the
limit; `ebdb93d` fixes it with a failing-before test. No answer changed on the
1,263 timed queries.

## Conclusion

- **Division bridge:** supported. The multiplicative invariant proves the real
  `__udivsi3` and `__divsi3` (0.20 s and 0.41 s; round 4 inconclusive at 20 G
  ticks). The rewrites are generic: none names a helper or a query family.
- **Existing sets:** no answer changed; the corpus is 4% faster sequentially, the
  division/product set 10% faster, FP and the generated set unchanged.
- **Regressions:** the `__udivsi3` mutant counterexample needs eight times the
  tick budget, and one quotient-invariant proof is 25% slower.

Decision: keep the rewrites. Open: the mutant search, `fuzz_tv_s7_154` (still
4× slower than Z3), and the three FP properties neither solver proves in 25 s.

Raw rows: [`2026-12-06-sat-smt-round5.jsonl.gz`](2026-12-06-sat-smt-round5.jsonl.gz).
Fields: `set` (`corpus_1`, `corpus_12`, `divmul_12`, `fp_12`, `prop_12`), `file`,
`sha256`, `solver` (`r4`, `r5`, `z3`), `ms` (minimum over repeats) and `answer`.

This corpus is `custom_ir`'s own emitted queries and the other sets are
synthetic; none of this is a claim about SMT-COMP-style benchmarks.
