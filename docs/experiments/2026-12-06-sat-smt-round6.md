# sat-smt round 6: a shared borrow for paired comparisons (2026-12-06)

## Hypothesis

Round 5 ([`2026-12-06-sat-smt-round5.md`](2026-12-06-sat-smt-round5.md)) left
two regressions on Pokémon Emerald's real division helpers, measured through
`custom_ir`: the `__udivsi3 --mutant` counterexample needed 16 G ticks (40.2 s)
instead of round 4's 2 G (5.9 s), and the quotient-invariant `__divsi3
--inductive` proof took 49.7 s instead of 39.8 s.

The hypothesis: one generic encoding cause explains both, and fixing it restores
both numbers without losing round 5's multiplicative proofs (0.20 s / 0.41 s),
corpus time or Z3 agreement.

## Bisection

- **Solver or engine.** Round 5 `custom_ir` linked against round 4 `sat-smt`
  found the mutant counterexample at 2 G ticks (6.25 s) and proved `__divsi3` in
  38.7 s, so both regressions were in `sat-smt`, not in `custom_ir`'s exact engine.
- **Rewrite toggles.** Each round 5 rewrite was disabled in turn. The mutant
  search slowed with either `factor_ite` or `wide_borrow` enabled (both off:
  6.09 s); `__divsi3` slowed with `wide_borrow` alone (off: 39.3 s). The
  multiplicative proofs need both rewrites, so neither could simply be removed.
- **Cause.** `wide_borrow` turns the top bit of `zext(x) - zext(y)` into `bvult(x,
  y)`. The blaster encoded that comparison with its own `less` chain, which shares
  no gates with `x - y`. CDCL lost the link between a guard and the difference it
  guards: the mutant query took 449,018 conflicts (7.7 G CDCL ticks) against
  29,603 (1.1 G) before the rewrite.

## Changes (`38ba370`, review fix `5905a17`)

- **Shared borrow.** When `bvsub(a, b)` exists in the term store, `bvult(a, b)` is
  blasted as the complemented carry out of `a + ~b + 1`, the chain the subtraction
  already built. Other comparisons keep the `less` chain. Tried and rejected:
  using the borrow for every `bvult` (`__divsi3` 44.6 s) and tagging only
  rewrite-produced comparisons (no gain).
- **Bounded DRAT checking** (`sat-testkit`, for `custom_ir`'s certified
  compositions). `check_drat_bounded` gives up with an error once a work bound
  is spent. The bound charges each input clause before it is indexed, each proof
  literal before it is parsed, and every scanned clause slot, deleted ones
  included.

## Baseline and setup

- Z3 4.15.3, the binary from the `z3-solver==4.15.3.0` wheel that `custom_ir`'s
  `tools/verify_rules.py` pins.
- Round 5: `sat-solver smt` at `ebdb93d`. Round 6: `sat-solver smt` at
  `5905a17`, SHA-256 `4719b9a631596c28bb960e3b98a6f9d2353a3ca3b4462893c938ce055d1c9e3f`.
  Both built with `cargo build --release -p sat-cli`.
- AMD Ryzen 9 9950X (16 cores, 32 threads), 91 GiB RAM, Linux 7.3 (Fedora).
- **Queries.** The 1,096-query corpus was regenerated from `custom_ir` at its
  round 5 freeze (`d013fcd`), with the same 105 division/product queries, 30 QF_FP
  queries and 32 generated satisfiable queries as in round 5.
- **Timing.** The method is round 5's. Each (query, solver) pair runs as its own
  process, and the minimum wall-clock time over repeats counts, start-up included,
  with default limits. The corpus ran three times per pair, one process at a time
  and 12 at once. The division/product and FP sets ran once, 12 at once, with a
  25 s timeout. The generated set ran three times, 12 at once. Nothing else ran
  during the timings.

## Results

### Corpus

Answers are identical across the three solvers on all 1,096 queries (1,060
`unsat`, 36 `sat`).

| | Round 5 | Round 6 | Z3 |
|---|---:|---:|---:|
| Sequential total | 1.24 s | 1.18 s | 11.33 s |
| Sequential p50 / p90 / p99 / max | 1.00 / 1.59 / 2.66 / 35.5 ms | 0.96 / 1.52 / 2.57 / 37.8 ms | 9.3 / 17.4 / 26.8 / 43.4 ms |
| Geometric mean of time / Z3 time | 0.111 | 0.104 | — |
| Queries slower than Z3 | 1 | 1 | — |
| 12 concurrent: total | 1.38 s | 1.39 s | 14.84 s |
| 12 concurrent: p99 / max | 3.1 / 37.7 ms | 3.0 / 39.5 ms | 36.9 / 57.3 ms |

The query slower than Z3 is still `fuzz_tv_s7_154` (37.8 ms; Z3 8.2 ms). Its
time goes to the exhaustive evaluator: 65,536 points × 264 instructions take
about 37 ms, while blasting the same query takes 132 gates and 1.5 ms. Bounding
the exhaustive search by points × instructions (64 per point) fixed it, but it
pushed `deep_offset_chains_multiply_in_bounded_stack` (65,536 points × 131 k
instructions) from a 16 s exhaustive decision into a CDCL search that does not
finish, so that change was reverted. Exhaustive work is also not charged to
`sat-smt`'s tick limit; `custom_ir` meters it as one tick per point. No other
query moved by more than 0.6 ms.

### Division and product identities

105 queries, 12 concurrent, 25 s timeout. Both rounds solve all 105 (77 `unsat`,
28 `sat`); Z3 times out on 23. Where solvers answer, they agree. On the 82
queries all three decide: 0.116 s (round 5), 0.103 s (round 6), 82.8 s (Z3).

### QF_FP

30 queries, 12 concurrent, 25 s timeout. All three decide the same 27 and time
out on the same three (`unsat_add_comm_f64`, `unsat_monotone_add` at both
widths). On the 27: 7.06 s (round 5), 7.04 s (round 6), 38.92 s (Z3). No FP
code changed this round.

### Generated satisfiable queries

All 32 answer `sat` with every solver: 0.024 s (round 5), 0.023 s (round 6),
2.34 s (Z3).

### Z3 differentials

`sat-smt` has not changed since `38ba370` (the later commits touch only
`sat-testkit`). On the frozen `5905a17`, `SAT_SMT_Z3_CASES=3000 cargo test
--release -p sat-smt --test differential -- --ignored` passed all 5 generators
(794 s) and `--test fp_z3` both FP tests (107 s), with no disagreement. The
per-generator counts come from the `--nocapture` run on `38ba370`:

| Generator | Agree / cases | Notes |
|---|---:|---|
| Random `QF_AUFBV` scripts | 3,000 / 3,000 | |
| Nested `ite` products | 3,000 / 3,000 | |
| Sum anchors with nested comparisons | 3,000 / 3,000 | |
| Offset products and Euclidean identities | 2,360 / 3,000 | 89 `sat-smt` and 563 Z3 unknowns (round 5: 2,367; 89 / 556) |
| Wide arithmetic with scopes | 10,661 / 12,000 | 40 `sat-smt` unknowns (round 5: 10,668; 40) |

FP: folded values agree on 2,651/2,651 closed expressions, 2,994 of 3,000 random
`QF_FP` scripts are decided by both and agree, and Z3 accepts 1,410/1,410 of
`sat-smt`'s models. The agreement counts move by a few cases between runs,
because Z3's unknowns depend on its timeouts; `sat-smt`'s unknown counts are
unchanged.

### Emerald (through `custom_ir`)

Release `custom-ir` at `custom_ir` `adc7855` against round 5's `d013fcd`, serial,
one run each, under an 8 GiB cap. The inductive runs use `--max-ticks 4000000000`
(see `custom_ir`'s REPORT).

| | Round 5 | Round 6 |
|---|---|---|
| `__udivsi3 --mutant` (1 G ticks, the default) | inconclusive, 6.48 s | **counterexample, 5.62 s** |
| `__udivsi3 --mutant`, 2 G ticks | inconclusive, 11.24 s | **counterexample, 5.64 s** |
| `__udivsi3 --inductive` (quotient invariant) | proved, 32.33 s | proved, 27.09 s |
| `__divsi3 --inductive` (quotient invariant) | proved, 51.33 s | **proved, 41.29 s** |
| `__modsi3 --inductive`, `r0 ≤ 0x1fffffff` / `r0 ≥ 0xe0000001` | proved, 33.99 / 29.24 s | proved, 30.47 / 27.13 s |
| `__udivsi3` / `__divsi3 --inductive --invariant multiplicative` | proved, 0.20 / 0.41 s | proved, 0.20 / 0.50 s |
| `--extra-results` exports (40 G ticks), `__udivsi3` / `__divsi3` | 36.72 / 53.08 s | 34.79 / 41.00 s |

Round 4 found the mutant counterexample at 2 G ticks (5.9 s), not at 1 G. Round
6 finds it at 955 M ticks. The quotient-invariant `__divsi3` proof is within 4%
of round 4's 39.8 s. On this machine the remaining 1.5–2 s gap varied with CDCL
conflict counts: 1.90 M against 1.83 M conflicts with `wide_borrow` off.

## Conclusion

- **Both regressions closed** by one generic change: a comparison of subtracted
  operands reuses the subtraction's carry chain. The mutant counterexample is back
  at 2 G ticks, and the quotient-invariant `__divsi3` proof is back near round 4.
- **Kept:** the multiplicative proofs, every answer on the 1,263 timed queries,
  and the corpus time (sequential 1.24 s → 1.18 s).
- **Open:** `fuzz_tv_s7_154` (exhaustive evaluation, 4.6× slower than Z3), and
  the three FP properties neither solver proves in 25 s.

Raw rows: [`2026-12-06-sat-smt-round6.jsonl.gz`](2026-12-06-sat-smt-round6.jsonl.gz).
Fields: `set` (`corpus_1`, `corpus_12`, `divmul_12`, `fp_12`, `prop_12`), `file`,
`solver` (`r5`, `r6`, `z3`), `answer`, `wall_s` (minimum over repeats) and
`times` (every repeat).

This corpus is `custom_ir`'s own emitted queries and the other sets are
synthetic; none of this is a claim about SMT-COMP-style benchmarks.
