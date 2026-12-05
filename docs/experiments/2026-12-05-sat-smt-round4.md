# sat-smt round 4: term limit, offset products, Euclidean uniqueness, a propagation probe (2026-12-05)

## Hypothesis

Round 3 ([`2026-12-05-sat-smt-round3.md`](2026-12-05-sat-smt-round3.md)) left
three gaps for `custom_ir`:

1. Nothing bounded term construction. A rewrite-heavy input could grow the term
   store until the process ran out of memory, instead of answering `unknown`.
2. Division-free loop invariants (`zext(q)·zext(d) + zext(r) = zext(n)`) relate a
   quotient and remainder to a division only through two wide multipliers.
3. Satisfiable queries always paid for bit-blasting and CDCL, even when a short
   local search on word values finds a model.

The hypotheses:

- a term limit can make every such input stop with `unknown` without changing any
  answer on the existing corpora;
- distributing products over carry-free constant offsets, plus a Euclidean
  uniqueness lemma, lets the multiplicative invariant prove the real helpers;
- a bounded word-level propagation probe answers many satisfiable queries before
  CDCL, costs little on unsatisfiable ones, and never answers `unsat`.

None of this may be specific to one query family.

## Changes (`b949940` … `67aed53`)

- **Term limit.** `Config::term_limit` (default 4,000,000 terms over the solver's
  lifetime) and `Reason::TermLimit`. Past the limit, rewrites that rebuild
  operands stop, and no answer stands: the limit is checked on entry, after
  preparation and theory work, and on every outcome. Certified CNFs fail with
  `TermLimit`. Eager saturation for a certified CNF stops as soon as the limit
  is crossed, inside every lemma loop (`67aed53`). The default `gate_limit` drops
  from 50 M to 5 M.
- **Offset products.** `(x + c)·d` becomes `x·d + c·d` when the offset cannot
  carry. The same holds for a disjoint `x | c` (known-zero bits), a constant low
  half `h ++ c`, and zero extensions that cannot carry.
- **Euclidean uniqueness.** In preparation, an identity
  `ext(q)·ext(d) + ext(r) = ext(n)`, with each `w`-bit operand extended by at
  least `w` bits, gets a lemma that ties `q` and `r` to the existing
  `udiv`/`urem` (zero extension, with `d ≠ 0`, `r <u d`) or `sdiv`/`srem` (sign
  extension, with `|r| <u |d|` and `r = 0` or `sign r = sign n`). The identity
  stays in the premise, so the lemma is valid in every model.
- **PropEngine.** A bounded, deterministic word-level propagation probe on the
  prepared DAG, run before CDCL (`Config::prop_steps`, default 64, 0 disables it;
  `sat-solver smt --prop-steps`). It never answers `unsat`. Its models go through
  the same validation against the original assertions as every other model.
- `sat-solver smt --stats` prints the term count. `finish_unknown` refreshes the
  CDCL counters on early exits (`67aed53`).

## Baseline and setup

- Z3 4.15.3, the binary from the `z3-solver==4.15.3.0` wheel that `custom_ir`'s
  `tools/verify_rules.py` pins.
- Round 3: `sat-solver smt` at `e93136e`. Round 4: `sat-solver smt` at
  `67aed53`, SHA-256 `f8c2a58759959f70cb396fe6bd6f526237da293210e865f7d8be2997db99f08d`.
  Both built with `cargo build --release -p sat-cli`.
- AMD Ryzen 9 9950X (16 cores, 32 threads), 91 GiB RAM, Linux 7.3 (Fedora).
- **Queries.** Round 3's 1,096-query corpus, 105 division/product queries and 30
  QF_FP queries (same files as in round 3). New: 32 planted-satisfiable `QF_BV`
  scripts (8 each of products, division/remainder, ROM-style lookups and mixed
  formulas), archived with their generator in
  [`2026-12-05-sat-smt-round4-queries.tar.gz`](2026-12-05-sat-smt-round4-queries.tar.gz).
- **Timing.** Each (query, solver) pair runs as a separate process and the
  minimum wall-clock time counts. Start-up is included and default limits apply.
  The corpus ran three times per pair, one process at a time and 12 at once. The
  division/product and FP sets ran once, 12 at once, with a 25 s timeout; the
  generated SAT set three times, 12 at once.

```sh
sat-solver smt FILE                  # round 3 and round 4 binaries
sat-solver smt --prop-steps 0 FILE   # round 4 without the probe
z3 FILE
```

## Results

### Corpus

Answers are identical across all three solvers on all 1,096 queries (1,060
`unsat`, 36 `sat`).

| | Round 3 | Round 4 | Z3 |
|---|---:|---:|---:|
| Sequential total | 1.25 s | 1.19 s | 11.17 s |
| Sequential p50 / p90 / p99 / max | 1.0 / 1.6 / 2.7 / 24.2 ms | 1.0 / 1.5 / 2.6 / 34.1 ms | 9.1 / 17.0 / 28.4 / 43.6 ms |
| Geometric mean of time / Z3 time | 0.113 | 0.106 | — |
| Queries slower than Z3 | 1 | 1 | — |
| 12 concurrent: total | 1.37 s | 1.37 s | 14.35 s |
| 12 concurrent: p99 / max | 3.4 / 25.2 ms | 3.3 / 36.1 ms | 36.7 / 54.6 ms |

The query slower than Z3 is still `fuzz_tv_s7_154`: 34.1 ms in round 4, 24.2 ms
in round 3, 7.9 ms for Z3. It is the largest round 4 slowdown; no other query is
more than 0.6 ms slower than in round 3. The probe answers 5 of the 36
satisfiable corpus queries.

### Division and product identities

105 queries, 12 concurrent, 25 s timeout. Both rounds solve all 105 (77 `unsat`,
28 `sat`); Z3 times out on 23. Where solvers answer, they agree. The slowest
query takes 4.0 ms in round 4 and 5.5 ms in round 3. On the 82 queries all three
decide, the totals are 0.128 s (round 3), 0.098 s (round 4) and 81.47 s (Z3).
The satisfiable controls gain most from the probe: `mul_sat`, `srem_abs_sat`
and `urem_lt_sat` now take at most 1.2 ms (round 3: up to 5.5 ms).

### QF_FP

30 queries, 12 concurrent, 25 s timeout. All three solvers decide the same 27
and time out on the same three valid properties (`unsat_add_comm_f64`, and
`unsat_monotone_add` at both widths). No disagreement.

| | Round 3 | Round 4 | Z3 |
|---|---:|---:|---:|
| Total on the 27 | 7.81 s | 7.04 s | 39.19 s |
| Round 4 faster than Z3 on | — | 25 of 27 | — |

The probe answers 7 of the 13 counterexample searches:

| Query | Round 3 | Round 4 | Z3 |
|---|---:|---:|---:|
| `sat_div_mul_f64` | 455 ms | 0.8 ms | 4.51 s |
| `sat_sqrt_square_f64` | 156 ms | 0.8 ms | 855 ms |
| `sat_div_mul_f32` | 67 ms | 0.8 ms | 14.95 s |
| `sat_sqrt_square_f32` | 46 ms | 1.0 ms | 143 ms |

Z3 is faster on two queries, by at most 1.2 ms: `sat_to_ubv_range_f64` and
`unsat_rtz_le_rne_f64`.

### Generated satisfiable queries

32 queries, all satisfiable; every solver answers `sat` on every one.

| | Round 3 | Round 4 | Round 4, probe off | Z3 |
|---|---:|---:|---:|---:|
| Total | 0.23 s | 0.02 s | 0.23 s | 2.14 s |
| p50 / p90 / max | 5.0 / 17.6 / 20.3 ms | 0.6 / 0.8 / 1.0 ms | 4.7 / 18.1 / 20.6 ms | 12.7 / 378.7 / 432.6 ms |

The probe finds 24 of the 32 models. The remaining eight go to CDCL as before.

### Z3 differentials

`SAT_SMT_Z3_CASES=3000 cargo test --release -p sat-smt --test differential -- --ignored`
on `67aed53`: 3,000/3,000 random `QF_AUFBV` scripts agree; 2,371 of 3,000
random offset-product and Euclidean-identity checks are decided by both and agree
(347 `sat`; 89 `sat-smt` unknowns); 10,667 of 12,000 scoped wide-arithmetic checks
agree (44 `sat-smt` unknowns; Z3 702.6 s, `sat-smt` 30.5 s). `cargo test --release -p
sat-smt --test fp_z3 -- --ignored`: folded FP values agree on 2,651/2,651 closed
expressions and answers on 600/600 random `QF_FP` scripts, and Z3 accepts 279/279
of `sat-smt`'s models. No disagreement anywhere.

### Term limit

- The largest term store on the four query sets is 5,325 terms, far under the
  default limit; no answer changed.
- Rewrite cascades over a 200-level product chain stop at the limit and the check
  answers `unknown` (`rewrite_cascades_stop_at_the_term_limit_and_checks_return_unknown`).
- Eager saturation for a certified CNF over 300 symbolic reads of one array, at a
  limit of 5,000 terms, built 180,302 terms before `67aed53` and stops at the limit
  now (`certified_saturation_stops_at_the_term_limit`).

### Emerald (through `custom_ir`)

Release `custom-ir` at `custom_ir` `eeed62f`, serial, 4 G work ticks per query
(see `custom_ir`'s REPORT):

- `__udivsi3`, `__divsi3` and guarded `__modsi3` still prove inductively with
  round 3's quotient invariant: 28.8 s, 40.7 s, 33.4 s and 34.7 s (round 3:
  28.3, 39.9, 32.6 and 33.8 s).
- The division-free multiplicative invariant does not prove `__udivsi3` or
  `__divsi3`: inconclusive at 4 G ticks (13.8 s and 13.3 s), as at 20 G ticks
  during the milestone (61.1 s and 59.5 s).
- `__udivsi3 --mutant` (no loop annotations) is inconclusive at the default tick
  limit in both rounds (5.3 s and 6.9 s). With 2 G ticks both find the
  counterexample (6.2 s and 5.9 s). The probe does not find this model.

## Conclusion

- **Term limit:** supported. Every path that builds terms stops at the limit and
  answers `unknown`; no answer changed on 1,263 queries.
- **Offset products and Euclidean uniqueness:** not supported for the target. The
  rewrites and lemmas are valid and decide new identities, but the real helpers'
  multiplicative invariant still runs out of ticks. Round 3's quotient invariant
  remains the one that proves them.
- **PropEngine:** supported. It finds 24 of 32 generated models, 7 of 13 FP
  counterexamples and 5 corpus models, cutting the generated set from 0.23 s to
  0.02 s, with no measurable cost on the unsatisfiable corpus (1.25 s → 1.19 s
  sequential). It does not help Emerald's `__udivsi3 --mutant`.

Decision: keep all four. Limits left: the multiplicative invariant, the mutant
search, `fuzz_tv_s7_154` (10 ms slower than round 3), and the three FP properties
neither solver proves in 25 s.

Raw rows: [`2026-12-05-sat-smt-round4.jsonl.gz`](2026-12-05-sat-smt-round4.jsonl.gz).
Fields: `set` (`corpus_1`, `corpus_12`, `divmul_12`, `fp_12`, `prop_12`), `file`,
`sha256`, `solver` (`r3`, `r4`, `r4off`, `z3`), `ms` (minimum over repeats) and
`answer`.

This corpus is `custom_ir`'s own emitted queries and the other sets are
synthetic; none of this is a claim about SMT-COMP-style benchmarks.
