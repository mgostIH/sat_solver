# sat-smt round 3: division facts, lazy products, QF_FP (2026-12-05)

## Hypothesis

Round 2 ([`2026-12-04-sat-smt-round2-division.md`](2026-12-04-sat-smt-round2-division.md))
left two gaps on `custom_ir`'s queries. Four conflict-free refutations still
took 67–139 ms, against 12–17 ms for Z3. Division identities that a person
proves at a glance (`b ≠ 0 ⇒ a % b < b`, `(a / b)·b + a % b = a`) timed out
from 16 or 32 bits up, because the only way to reason about a division was
to bit-blast its divider. The hypotheses:

1. Valid division facts asserted before any divider, plus lazy wide products,
   decide those identities without dividers or multipliers.
2. The four slow queries spend their time in `sat-cdcl`'s one-time root
   preprocessing, which a cheap propagation check can skip.
3. A soft-float-referenced QF_FP layer can match Z3's answers on realistic
   `f32`/`f64` properties.

None of this may be specific to one query family.

## Changes (`f68b158d9f` … `e93136e`)

- **Division facts.** Lazy division and remainder terms, from 8 bits
  (`Config::lazy_division_width`), start as fresh bits. After each SAT model,
  congruence lemmas come first. Next come the valid facts that the candidate
  violates:
  - `d ≠ 0 ⇒ a % d < d` and `a % d ≤ a`;
  - the zero-, one- and minus-one-divisor results;
  - the signed remainder's and `smod`'s sign and magnitude;
  - the Euclidean identity.

  A divider is encoded only when a candidate satisfies all of these and still
  contradicts the term. Each fact is asserted once, so refinement still ends.
- **Lazy products.** Products of two non-constant operands, from 8 bits
  (`Config::lazy_mul_width`), start as fresh bits. They get congruence lemmas
  (in either operand order) before a multiplier is encoded. A product's bits
  above its operands' significant width are constant zero. `bvmul` has a
  canonical form: constants and negations are hoisted, and up to 8
  non-constant factors are flattened and sorted.
- **`sat-cdcl`.** A first solve whose assumptions are refuted by unit
  propagation returns before the one-time root preprocessing.
- **For `custom_ir`'s inductive loop proofs:**
  - divider rows on the dividend's significant bits, compared against the
    whole divisor, so the divider of `2a + b` reuses every row of `a`'s;
  - `ite(x <s 0, −x, x)` blasted as the signed divider's magnitude;
  - in preparation:
    - definitions `x = t` substituted into the other roots;
    - one-bit and/or equalities turned into Boolean ones;
    - bounded constants narrowed to their bounds' common prefix.
- **QF_FP.** Floating-point sorts and terms are supported, with SMT-LIB2
  parsing and printing. Answers rest on three layers: an exact soft-float
  reference evaluator, a special-value abstract domain, and unpacked
  bit-blasted circuits. Models are validated against the reference.
  `certified_cnf` covers FP.
- **Review fixes.** The rewrites (product, slice, nested flattening, mask
  splitting) are bounded. Shared memos replace per-root walks. The certified
  Ackermann encoding skips pairs with distinct constants at some argument, and
  its pair search is charged to a work allowance of `max(gate_limit, 2^24)`
  units; running out yields Unknown.
- **One change was reverted.** Encoding every word subtraction on the
  comparator's borrow chain had been done for the loop proofs. It made Emerald
  counterexample searches 5–46× slower in conflicts, and the loop proofs did
  not need it outside dividers. Word subtraction is back to round 2's
  `a + ~b + 1`.

## Baseline and setup

- Z3 4.15.3, the binary from the `z3-solver==4.15.3.0` wheel that `custom_ir`'s
  `tools/verify_rules.py` pins.
- Round 2: `sat-solver smt` at `f68b158d9f` (code `073eb0f1e8`). Round 3:
  `sat-solver smt` at `e93136e`. Both built with `cargo build --release -p sat-cli`.
- AMD Ryzen 9 9950X (16 cores, 32 threads), 91 GiB RAM, Linux 7.3 (Fedora).
- **Corpus.** The 1,096-query corpus was regenerated with round 1's dumpers
  at `custom_ir` `e8d49923ed`, the start of round 3. All columns describe the
  same files.
- **New queries,** archived in
  [`2026-12-05-sat-smt-round3-queries.tar.gz`](2026-12-05-sat-smt-round3-queries.tar.gz):
  - 105 division and product queries: 15 families at widths 8, 12, 16, 20, 24,
    32 and 64. Eleven families are valid identities (unsat) and four are
    satisfiable controls.
  - 30 QF_FP queries: 15 properties at `f32` and `f64`. 17 files are valid
    properties (unsat) and 13 have counterexamples (sat). Widening then
    narrowing is valid at `f32`; its `f64` variant (narrowing then widening) has
    a counterexample. The expected answer is in each file name.
- **Timing.** Each (query, solver) pair runs as a separate process, three
  times, and the minimum wall-clock time counts. Start-up is included and
  default limits apply. Corpus runs used two schedules: one process at a time,
  and 12 at once. The new queries ran 12 at once with a 25 s timeout.

```sh
sat-solver smt FILE      # round 2 and round 3 binaries
z3 FILE
```

## Results

### Corpus

Answers are identical across all three solvers on all 1,096 queries (1,060
`unsat`, 36 `sat`).

Sequential:

| Family | n | Round 2 total, s | Round 3 total, s | Z3 total, s | Round 2 p50 / p90 / p99 / max, ms | Round 3 p50 / p90 / p99 / max, ms | Z3 p50 / p90 / p99 / max, ms |
|---|---:|---:|---:|---:|---|---|---|
| `fuzz` | 1,041 | 2.30 | 1.13 | 10.74 | 1.0 / 3.3 / 16.1 / 138.7 | 0.9 / 1.5 / 2.8 / 24.7 | 9.2 / 17.0 / 27.0 / 42.8 |
| `equiv` | 17 | 0.02 | 0.02 | 0.10 | 0.6 / 4.9 / 6.0 / 6.0 | 0.6 / 4.8 / 5.6 / 5.6 | 4.7 / 7.8 / 12.4 / 12.4 |
| `irsmt` | 38 | 0.02 | 0.02 | 0.19 | 0.5 / 1.0 / 1.4 / 1.4 | 0.5 / 1.0 / 1.3 / 1.3 | 4.7 / 6.9 / 7.3 / 7.3 |
| all | 1,096 | 2.34 | 1.18 | 11.02 | 1.0 / 3.3 / 16.1 / 138.7 | 0.9 / 1.5 / 2.9 / 24.7 | 8.9 / 16.9 / 27.0 / 42.8 |

| Sequential | Round 2 | Round 3 |
|---|---:|---:|
| Queries slower than Z3 | 14 (4 above 50 ms) | 1 (none above 50 ms) |
| Geometric mean of time / Z3 time | 0.134 | 0.107 |
| `fuzz_tv_s2_010` | 138.7 ms | 2.8 ms (Z3: 13.0 ms) |
| `fuzz_tv_s2_139` | 120.4 ms | 2.3 ms (Z3: 16.7 ms) |
| `fuzz_tv_s3_162` | 116.3 ms | 2.7 ms (Z3: 15.0 ms) |
| `fuzz_tv_s2_025` | 65.6 ms | 1.5 ms (Z3: 15.0 ms) |

**The four round 2 tail queries.** Their dividers fold away, and their
assumptions are refuted by unit propagation alone. Round 2 spent 29–56 M
work ticks there because root preprocessing ran first. The propagation check
returns before preprocessing. When it landed (`bbc2389`), these queries went
from 75–185 ms to 2–3 ms.

**The query still slower than Z3** is `fuzz_tv_s7_154`: 24.7 ms against
9.0 ms, and 22.6 ms in round 2. Only one query is more than 2 ms slower than
in round 2.

Twelve processes at once:

| 12 concurrent | Round 2 | Round 3 | Z3 |
|---|---:|---:|---:|
| Total | 2.74 s | 1.38 s | 14.49 s |
| p99 / max | 19.1 / 193.3 ms | 3.1 / 25.1 ms | 36.8 / 53.6 ms |
| Queries slower than Z3 | 11 (4 above 50 ms) | 1 (none above 50 ms) | — |

### Division and product identities

105 queries, 12 concurrent, 25 s timeout. Round 3 solves every query, and the
slowest takes 3.9 ms. Where solvers give definite answers, they agree.

| Family | Expected | Round 2 solved, max | Round 3 solved, max | Z3 solved, max |
|---|---|---|---|---|
| `urem_lt` (`b ≠ 0 ⇒ a % b < b`) | unsat | 5/7, 3.71 s | 7/7, 1.6 ms | 5/7, 6.54 s |
| `urem_le` (`a % b ≤ a`) | unsat | 7/7, 5.53 s | 7/7, 1.3 ms | 7/7, 14.06 s |
| `udiv_le` (`b ≠ 0 ⇒ a / b ≤ a`) | unsat | 7/7, 0.14 s | 7/7, 1.6 ms | 7/7, 0.38 s |
| `euclid_u` (`(a / b)·b + a % b = a`) | unsat | 2/7, 1.73 s | 7/7, 1.9 ms | 2/7, 2.91 s |
| `euclid_s` (signed) | unsat | 2/7, 11.31 s | 7/7, 1.8 ms | 2/7, 10.49 s |
| `srem_abs` (`\|a srem b\| < \|b\|`) | unsat | 5/7, 4.29 s | 7/7, 3.8 ms | 5/7, 4.55 s |
| `smod_range` (magnitude and sign) | unsat | 5/7, 5.86 s | 7/7, 3.4 ms | 5/7, 20.31 s |
| `srem_sign` | unsat | 7/7, 0.01 s | 7/7, 2.5 ms | 7/7, 0.46 s |
| `div_zero` (SMT-LIB2 zero divisor) | unsat | 7/7, < 0.01 s | 7/7, 2.0 ms | 7/7, 0.01 s |
| `mul_comm_assoc` | unsat | 0/7 | 7/7, 0.9 ms | 7/7, 0.01 s |
| `mul_shift` (`(a << 3)·b = (a·b) << 3`) | unsat | 2/7, 1.65 s | 7/7, 0.8 ms | 2/7, 2.49 s |
| `urem_lt_sat`, `euclid_sat`, `srem_abs_sat`, `mul_sat` | sat | 28/28, ≤ 0.07 s | 28/28, ≤ 3.9 ms | 26/28, ≤ 5.22 s |

On the 75 queries all three solvers decide, the totals are 39.67 s for round 2,
0.09 s for round 3 and 79.89 s for Z3.

### QF_FP

30 queries, 12 concurrent, 25 s timeout. The round 2 binary has no
floating-point support.

| | Round 3 | Z3 4.15.3 |
|---|---:|---:|
| Decided | 27 / 30 | 27 / 30 |
| Disagreements | 0 | — |
| Total on the 27, s | 7.68 | 38.27 |
| Faster on | 22 of 27 | 5 of 27 |

Both solvers time out on the same three valid properties at 25 s:
`unsat_add_comm_f64`, and `unsat_monotone_add` at both widths. `unsat_add_comm_f32`
takes 5.8 s for round 3 and 11.4 s for Z3. The largest gains are counterexample
searches through division and addition:

| Query | Round 3 | Z3 |
|---|---:|---:|
| `sat_div_mul_f32` | 68 ms | 14.7 s |
| `sat_add_assoc_f64` | 208 ms | 5.1 s |
| `sat_div_mul_f64` | 456 ms | 4.2 s |

Z3 is faster on five queries, by at most 16 ms: `add_zero_sign` at both
widths, `narrow_widen_f64`, `rtz_le_rne_f64` and `to_ubv_range_f64`.

Raw rows: [`2026-12-05-sat-smt-round3.jsonl.gz`](2026-12-05-sat-smt-round3.jsonl.gz).
Fields:
- `mode`: `sequential` or `concurrent12`;
- `set`: `corpus`, `division` or `fp`;
- `file`, `family` and `sha256`;
- `round2_ms`, `round3_ms` and `z3_ms`;
- the three answers. `round2` is null for FP.

## Conclusion

All three hypotheses are supported.
- **Division facts:** with them and lazy products, every division identity in
  the set is decided in under 4 ms, from 8 to 64 bits. Round 2 and Z3 time out
  on 28 and 23 of the 105.
- **Preprocessing:** skipping it for propagation-refuted assumptions removes
  the corpus tail. Total corpus time halves again (2.34 s → 1.18 s, against
  Z3's 11.02 s), and p99 falls from 16.1 ms to 2.9 ms, with identical answers.
- **QF_FP:** answers match Z3's on every decided query, and are faster on most.

Decision: keep. Two limits are left.
- One counterexample search outside this corpus got slower. Emerald's
  `__udivsi3 --mutant` needs 1.12 G work ticks, where round 2 needed 0.51 G (see
  `custom_ir`'s REPORT).
- Both solvers still miss the three FP properties above.

This corpus is `custom_ir`'s own emitted queries and the new sets are
synthetic; neither is a claim about SMT-COMP-style benchmarks.
