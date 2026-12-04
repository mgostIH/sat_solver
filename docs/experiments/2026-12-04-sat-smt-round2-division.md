# sat-smt round 2: wide division on the custom_ir corpus (2026-12-04)

## Hypothesis

Round 1 ([`2026-12-04-sat-smt-custom-ir-corpus.md`](2026-12-04-sat-smt-custom-ir-corpus.md))
left a tail: on 40 of the 1,096 `custom_ir` queries `sat-smt` was slower than
Z3, up to 25×, all of them translation-validation miters with many 64- and
128-bit `bvurem`/`bvsdiv` terms. The hypothesis: the cost is encoding, not
search. Every division was bit-blasted as a full restoring divider, and the
same divisions appear on both sides of each miter. Generic division handling
should remove most of the tail without changing an answer or slowing the
rest. Nothing in it may be specific to one query family.

## What the tail was

A throwaway build logged every divider the bit-blaster emitted. On the 40 tail
queries, dividers were 67% of all gates. Nearly all had symbolic divisors, and
most divided operand pairs that also occur on the other side of the miter.
`sat-cdcl` needed few or no conflicts on them: encoding and propagating the
dividers was the time.

## Changes (`7bf602730f` … `073eb0f1e8`)

- **Lazy dividers.** In the incremental engine, a division or remainder of 32
  bits or more with a non-constant divisor starts as fresh bits
  (`Config::lazy_division_width`). After each SAT model, two terms of one kind
  with equal operand values but different results get a congruence lemma.
  Otherwise each term whose value contradicts SMT-LIB2 semantics gets its exact
  divider. Each pair gets one lemma at most, and a round with no new pair
  encodes dividers, so refinement ends. Lazy terms of earlier `check-sat` calls
  are checked too (their values key array and function model entries), but only
  rounds involving the current check's terms count against `max_refinements`.
  `certified_cnf` (DRAT mode) keeps dividers eager.
- **Cheaper dividers.** `(q, r)` is cached by operand bits. The division runs on
  the dividend's significant bits, with the restoring rows bounded by the
  divisor's significant width. The zero-divisor results stay exact: quotient all
  ones, remainder the dividend. `|v|` of a sign-extended word is computed on its
  narrow part. Constant divisors with two or more set bits are encoded
  relationally (`q·C + r = a`, `r < C`, exact widths).
- **Rewrites.** `x/x`, `x%x`, `0/y`, `0%y` (with the `y = 0` case kept);
  signed division and remainder by −1 or by a positive power of two, or with
  both sign bits known clear, become unsigned forms; `udiv` by a provably larger
  divisor is 0.
- **Merged-state support** (for `custom_ir`'s new path merging): a read of an
  `ite` array is the `ite` of the branch reads, memoized; operations over `ite`
  trees of constants fold branch by branch (at most 16 leaves); `(x + c1) −
  (x + c2)` folds to `c1 − c2`, also branch by branch through `ite` operands.

### Constant-divisor encodings

On 60 synthetic queries (64- and 128-bit `udiv`/`sdiv` identities, quotients
pinned by constraints, remainder bounds, `smod` ranges; 10 s timeout), the
restoring rows solved 45, the relational encoding 48, and Granlund–Montgomery
multiplication by the inverse 40. On `udiv` identities: rows 7/10, relational
10/10 in 0.09 s in total, multiplication 10/10 in 3.85 s. The relational
encoding was more than 30% faster than both others on 14 queries and slower on
one (`sdiv_identity_64_p3`: 145 ms against 100 ms), so it replaced the rows for
constant divisors.

## Baseline and setup

- Z3 4.15.3, the binary from the `z3-solver==4.15.3.0` wheel that `custom_ir`'s
  `tools/verify_rules.py` pins.
- Round 1: `sat-solver smt` at `ba91b50090` (the end of round 1). Round 2:
  `sat-solver smt` at `073eb0f1e8`. Both built with `cargo build --release -p sat-cli`.
- AMD Ryzen 9 9950X (16 cores, 32 threads), 91 GiB RAM, Linux 7.3 (Fedora).
- The corpus was regenerated with the round 1 dumpers at `custom_ir`
  `d243300589`: the same 1,041 `fuzz` and 17 `equiv` file names, 38 `irsmt`
  queries under new names. Round 1's binary was re-measured on it, so all three
  columns describe the same files.
- Each (query, solver) pair is a separate process, best of three wall-clock
  runs, start-up included, default limits, no timeouts hit. Two schedules:
  sequential (one process at a time, as in round 1), and 12 processes at once.

```sh
# for each FILE: three runs per solver, minimum wall time
sat-solver smt FILE      # round 1 and round 2 binaries
z3 FILE
```

## Results

Answers: 1,096 / 1,096 identical across all three (1,060 `unsat`, 36 `sat`).
`sat-smt` validates each model before printing `sat`. Its UNSAT answers are
not certified here.

Sequential:

| Family | n | Round 1 total, s | Round 2 total, s | Z3 total, s | Round 1 p50 / p90 / p99 / max, ms | Round 2 p50 / p90 / p99 / max, ms | Z3 p50 / p90 / p99 / max, ms |
|---|---:|---:|---:|---:|---|---|---|
| `fuzz` | 1,041 | 4.70 | 2.26 | 11.03 | 1.0 / 4.3 / 116.2 / 303.0 | 1.0 / 3.3 / 16.6 / 133.8 | 9.4 / 17.7 / 28.5 / 49.2 |
| `equiv` | 17 | 0.02 | 0.02 | 0.10 | 0.7 / 3.1 / 5.7 / 5.9 | 0.6 / 3.2 / 5.4 / 5.5 | 4.9 / 7.9 / 11.5 / 12.1 |
| `irsmt` | 38 | 0.03 | 0.02 | 0.19 | 0.5 / 1.1 / 1.4 / 1.4 | 0.5 / 1.0 / 1.4 / 1.4 | 4.7 / 7.3 / 7.6 / 7.7 |
| all | 1,096 | 4.74 | 2.30 | 11.32 | 1.0 / 3.8 / 116.1 / 303.0 | 1.0 / 3.2 / 16.5 / 133.8 | 9.2 / 17.4 / 28.3 / 49.2 |

| Sequential | Round 1 | Round 2 |
|---|---:|---:|
| Queries slower than Z3 | 40 (20 above 50 ms) | 14 (4 above 50 ms) |
| Geometric mean of time / Z3 time | 0.138 | 0.123 |
| Round 1's 40 tail queries, total | 3.15 s | 0.82 s (Z3: 0.56 s) |
| `fuzz_tv_s3_073` (119 `bvurem`) | 303.0 ms | 16.5 ms (Z3: 24.3 ms) |
| `fuzz_tv_s4_198` (worst round 1 ratio) | 175.1 ms | 1.5 ms (Z3: 6.7 ms) |

Twelve processes at once (Z3's start-up dominates more under load):

| 12 concurrent | Round 1 | Round 2 | Z3 |
|---|---:|---:|---:|
| Total | 6.32 s | 2.88 s | 15.50 s |
| p99 / max | 180.7 / 473.9 ms | 19.7 / 216.3 ms | 41.9 / 63.3 ms |
| Queries slower than Z3 | 36 (27 above 50 ms) | 10 (4 above 50 ms) | — |

The four remaining queries above 50 ms (`fuzz_tv_s2_010`, `s2_139`, `s3_162`,
`s2_025`: 134, 119, 116 and 67 ms against Z3's 12–16 ms) are not division
work. Their 49–93 `bvurem` terms take constant operands (two are `x % x`) and
fold away. They blast to 14,188–29,554 gates and are refuted with 0 conflicts,
yet spend 29–56 M `sat-cdcl` work ticks: the time goes to `sat-cdcl`'s
propagation and preprocessing on those formulas.

Raw rows: [`2026-12-04-sat-smt-round2-division.jsonl.gz`](2026-12-04-sat-smt-round2-division.jsonl.gz)
(`mode` sequential or concurrent12, `file`, `family`, `round1_ms`, `round2_ms`,
`z3_ms`, and the three answers).

## Conclusion

Supported. Division work no longer forms a tail: total time halves (4.74 s →
2.30 s, against Z3's 11.32 s), p99 falls from 116 ms to 16.5 ms, and queries
slower than Z3 drop from 40 to 14 with identical answers. The remaining slow
queries are a `sat-cdcl` cost on formulas without conflicts, not encoding.

Decision: keep. Next levers, none tried here: `sat-cdcl` preprocessing limits
for small conflict-free formulas (the four queries above), and lazy wide
multiplication on the same model as lazy division. This corpus is
`custom_ir`'s own emitted queries and is not a claim about SMT-COMP-style
benchmarks.
