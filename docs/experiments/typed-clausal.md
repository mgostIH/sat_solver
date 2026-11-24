# KLEE clausal control (discovery only)

The director froze these three original KLEE rows before this lane ran: first `csplit` (`000046`), first `factor` (`000331`) and last `factor` (`004941`) in [typed-program-manifest.tsv](typed-program-manifest.tsv). They are diagnostic instances from two related coreutils programs, not independent corpus replications. No transfer rows are opened by the runner. Question: does complete eager array projection already leave cheap propositional search, and do the same guarded range consequences help a generic SAT backend once eager consistency is present? This is not a solver ranking.

## Encoding and checks

- Reuse the standalone parser and exact finite read projection in `scripts/typed-check.py`. Each distinct read has a BV value, each symbolic pair (and symbolic/concrete pair) of the same array receives an index-equality ⇒ value-equality clause, and reads of store/ITE are eliminated by the projection before collection. No array equality or residual non-BV/Boolean terms are accepted. Any fixed functional map of the projected reads extends to the original total arrays. All original asserts survive this projection logically.
- Pure eager CNF uses the same one-precise-goal `simplify; bit-blast; tseitin-cnf` pipeline and first-occurrence DIMACS numbering as the independent clausal checker; the fast emitter traverses native ASTs without allocating an expression wrapper per literal. It validates each newly numbered atom as a zero-arity Boolean uninterpreted application. This is not `Goal.dimacs` and it does not canonicalize away clause differences.
- Each extra range consequence comes from original top-level assertions pinning one array to the same value at every address of a nonwrapping unsigned interval. A read at an index in that interval must equal the value by standard array functionality. Widths, array identity, and all read values are preserved through the checker's original projection bindings. Same native criteria: minimum eight consecutive cells, at most eight retained spans per array and 4,096 implications. The clauses for pinning and complete read consistency remain active.
- Kissat status is checked against the exact emitted CNF: canonical `sat-bench check-proof`/drat-trim for UNSAT, and every emitted clause against the complete printed DIMACS assignment for SAT. A SAT assignment is then reconstructed to original scalar values and total arrays using the projection and tactic model converters, and every original assertion is evaluated without the selector or extras. Use one solver process at a time, 60 s diagnostic stage caps and a 128 MiB child-output cap; no core files. Sum source lowering, CNF writing, solve, and verification for the 5 s deployment comparison.
- First joint-bit-blast trial changed the pure ordered CNF, so was not used as a matched pair. For the actual pair, encode each bit of just the projected constants mentioned in range consequences as a fresh named Bool, packed bijectively back into the original bit-vector width. Apply the same substitutions to complete base and extras. These Bool names provide exact shared variable identity across separate precise lowering of base and guarded extras. `matched_pure` retains only the resulting complete base; `guard_off` and `guard_on` append identical extra clauses and differ only in their terminal selector unit. Variable IDs and base clause order are exactly shared across these three arms. The independently lowered, unanchored `pure` representation measures default eager encoding separately; do not claim that it is byte-identical to the anchored one.

## Reproduction

From study checkout, use the already fetched program root and the fresh scratch directory:

```sh
set -euo pipefail
ulimit -c 0
root=/dev/shm/typed-study/program
manifest=docs/experiments/typed-program-manifest.tsv
scratch=$(mktemp -d /dev/shm/typed-study/typed-clausal.XXXXXX)
run() { uv run --no-project --with z3-solver==4.16.0.0 python "$@"; }
for c in 000046 000331; do
  run scripts/typed-clausal.py "$c" "$manifest" "$root" "$scratch/$c" --pure-only > "$scratch/$c.jsonl"
  run scripts/typed-clausal.py "$c" "$manifest" "$root" "$scratch/$c-matched" --matched-only \
    > "$scratch/$c-matched.jsonl"
done
run scripts/typed-clausal.py 004941 "$manifest" "$root" "$scratch/004941-matched" > "$scratch/004941-matched.jsonl"
run scripts/typed-clausal-copies.py "$scratch/000046-matched" "$scratch/copies" > "$scratch/copies.jsonl"
```

## Observations

Ryzen 9 9950X/Linux x86-64; one solver at a time, descriptive, not paired idle end-to-end intervals. Z3 `4.16.0` via `z3-solver==4.16.0.0`. Pins from `typed-check.py`: Kissat `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c`, `sat-bench` `04c42e3fe7cf237b56d342881a03abe69f0a65b01421776418255ae73a46fefc`, drat-trim `b85e025e00784cce12619c02c003191ec0586c782fca9c302e2fe50fb9cd2ac4`. [Original receipts](typed-clausal-originals.jsonl) and [rename receipts](typed-clausal-copies.jsonl) bind emitted hashes and timings. Raw CNFs, proofs, stdout and stderr are under `/dev/shm/typed-study/typed-clausal.cRH0zj`.

### Unmodified eager CNF

Seconds; lowering is finite-read projection, safe goal isolation, bit-blast/Tseitin, and extracting validated propositional clauses, without the separately reported DIMACS write. Solve includes Kissat proof generation when UNSAT. All elapsed phases include their own setup, but the sums exclude common pins, Python import, and diagnostic-only paired setup.

| Case | CNF vars / clauses | SMT parse | Lowering | Write | Kissat | Verification | Checked total |
|---|---:|---:|---:|---:|---:|---:|---:|
| `000046` | 34,508 / 114,893 | .140 | 2.617 | .041 | .102 | 1.342 DRAT | 4.242 |
| `000331` | 33,565 / 108,327 | .092 | 1.176 | .032 | .062 | .091 CNF + .686 source | 2.140 |
| `004941` | 36,030 / 122,018 | .099 | 1.290 | .038 | .057 | .100 CNF + .719 source | 2.302 |

`000046` fast emitter and the revised collision-safe `typed-check.py emit_cnf` both produced raw SHA-256 `8adbd5587ff14bf465655ca12b1a5894a63e0cb475fbce07698e2608fea947e8`. Its canonical `sat-bench` CNF SHA-256 is `913267c96b6a65420bf0b38f06ee7af0a4469bf12f2023a48b8aea61b4310411` and the verified proof SHA-256 is `718dfae12d9b9f0365504230a0c75477f7782574f5890aa9775a99ea9b7a6c0d`. The emit-only byte check spent 9.145 s in the revised unoptimized emitter vs 2.658 s from read projection to final write in the fast path (parse excluded from both). The earlier Witness receipt's unisolated BV/fresh-symbol numbering produced raw SHA `58ffc63d6711a66276ebd1fb9a989c8e8009eadd288659cecbe6ecb6b5cb486d`, different canonical SHA, but the same variable/clause counts and proof SHA. Do not conflate representations merely because proof hashes match.

The shared final checker exposes `read_source(path)`, `parse_source(data)`, and `project_array_reads(formula, bindings=True)` → `(projected, consistency_count, [(normalized_select, projected_value), ...])`. Its standalone interface is `typed-check.py sat SOURCE SOLVER_STDOUT` or `typed-check.py unsat SOURCE [--artifacts NEW_DIR]` with the pinned Z3 dependency. It now chooses fresh integer-symbol Z3 read constants, disjoint from source SMT-LIB names, and alpha-renames every used tactic-input constant in a fresh context. Our fast path uses the same isolation and restores projected values through that mapping. For the present phase the owner reports that the regression `test_auxiliary_names_do_not_alias_source_symbols` passed (real SAT with distinct `|evidence_read!0|` and array values, plus `|k!0|`/`|k!1|`; false UNSAT rejected at fresh Kissat exit 10). Initial collision review findings were addressed; the second static review is separate. No potentially crashing fixtures were rerun here.

### Same-prefix selector controls

| Case | Range implications / extra clauses | Pure / off / on Kissat (ms) | Off / on checked total (s) |
|---|---:|---:|---:|
| `000046` | 8 / 66 | 96.9 / 94.7 / 15.7 | 4.457 / 3.436 |
| `000331` | 25 / 647 | 52.9 / 49.8 / 48.7 | 2.311 / 2.309 |
| `004941` | 28 / 733 | 54.8 / 54.1 / 51.6 | 2.575 / 2.573 |

Checked totals charge parsing, projection, alpha isolation, range discovery, shared BVs, both compilations, extraction, file write, solve and verification. The three original `csplit` selector/control proofs passed canonical DRAT; the six factor selector/control models passed both clause checking and reconstruction against the original SMT assertions. Binary comparison confirmed the same anchored pure clause prefix and exactly one unit difference in each guarded pair. The failed preliminary joined route for `000046` changed 114,893 clauses to 113,349; for `000331` it also encountered a read unmatched after separate simplification. No pair was claimed from those trials. Actual range facts use the projection's own normalized read bindings, avoiding a second read rewriter and the unmatched-read issue.

`000046`: proof size fell from 3,332,788 to 435,951 bytes and checking from 1.347 s to .404 s. On the five same-seed DIMACS variable permutations (no clause or literal-sign reorder, no independent source replication), all 15 proofs verified. Off/on Kissat was 92.9–96.4 / 13.3–14.9 ms and DRAT 1.476–1.520 / .403–.413 s; the no-extra baseline was 92.0–93.8 ms and 1.469–1.495 s. Thus the benefit survives these ID changes and is not just the presence of guard clauses. `factor` is effectively flat; no factor copy follow-up. The three matched originals took 16.9 s launcher wall and the fifteen checked replays 19.2 s.

### Deployment interpretation

Generic propositional search is already cheap on these complete eager encodings. The csplit fact still affects its search and, more importantly, certificate cost, even without Bitwuzla's pointwise array solver; that is a diagnostic mechanism result, not a proof of a general win.

For SAT, compare with the primary native stdout-hash-matched model-check receipts, including a full checker invocation even when cache reuse occurred in the research driver. `000331`: native .400 + .287 = .687 s; range .124 + .283 = .407 s. `004941`: native .406 + .295 = .701 s; range .110 + .298 = .407 s. The matching unmodified clausal totals were 2.140 and 2.302 s respectively. See `/dev/shm/typed-study/shared/primary-discovery/runs.jsonl` and `/dev/shm/typed-study/checker/primary-discovery-evidence.jsonl` (source, arm, and stdout SHA join). Thus neither factor clausal path beats the native path with its actual model checker charged.

For `000046`, the primary native/range times of 1.355/.023 s are **raw, unchecked solving**, not comparable checked deployment totals. The 4.242 s pure and 3.436 s guarded clausal totals satisfy the measured 5 s budget **conditional on trusting the source-to-CNF reduction**; DRAT alone certifies the exact emitted clauses, not that translation. If a raw native result is followed by a separate rerun through the original 4.242 s clausal route, the observed arithmetic totals would be 5.597 s (native) and 4.265 s (range); no integrated proof-production path was measured. Direct source CPC+Ethos is a different trust boundary; the separate `klee-csplit-eager-cpc.jsonl` measurements for five csplit siblings were 14.091–15.307 s and neither those siblings nor checker agreement certify this raw run. Keep the source-level range direction; do not replace native with this clausal route based on the diagnostic.

## Pinned Rust host replay

Reused the exact ordered CNFs; every newly emitted input had to match its frozen per-arm Kissat artifact before the Rust process started. Default proof-producing `/tmp/algebra-prize/sat-solver` SHA-256 `b0ddf49250e990e00882bd1b1cf1e08924a92e9e4b3cf01b4c568f8c35d459fa`, copied into the private bin directory alongside the fixed proof tools. The director verified this binary matched `target/release` and the `crates/` tree was unchanged between `68f767f` and `09a9d51`. One solver at a time; 5 s per external/check phase. Raw output at `/dev/shm/typed-study/typed-clausal-final.F2ErmM` and [original](typed-clausal-host-originals.jsonl), [rename](typed-clausal-host-copies.jsonl) receipts. 27/27 completed: 19 independently canonical DRAT-checked CNFs, 8 original-source-checked SAT models, zero timeouts. The final replay exercised the hardened evidence path with unchanged work counts; launcher elapsed wall 44.01 s.

| Case | Arm | Solve (ms) | Conflicts | Decisions | Propagations | Checked total (s) |
|---|---|---:|---:|---:|---:|---:|
| `000046` | pure | 85.5 | 1,388 | 3,842 | 24,067 | 4.250 |
| `000046` | matched pure | 83.4 | 1,391 | 2,327 | 22,729 | 4.377 |
| `000046` | guard off | 79.6 | 1,391 | 2,344 | 22,471 | 4.405 |
| `000046` | guard on | 40.8 | 0 | 0 | 17,901 | 3.589 |
| `000331` | pure | 76.5 | 806 | 1,152 | 23,062 | 2.237 |
| `000331` | matched pure | 75.7 | 229 | 919 | 125,631 | 2.429 |
| `000331` | guard off | 79.2 | 81 | 272 | 121,178 | 2.443 |
| `000331` | guard on | 75.9 | 26 | 500 | 126,574 | 2.435 |
| `004941` | pure | 81.2 | 504 | 972 | 43,690 | 2.481 |
| `004941` | matched pure | 91.2 | 172 | 453 | 36,450 | 2.769 |
| `004941` | guard off | 91.4 | 372 | 562 | 38,129 | 2.767 |
| `004941` | guard on | 95.8 | 14 | 342 | 153,569 | 2.782 |

Supervisor time is included in Rust solve and DRAT stages (unlike the earlier direct-launch Kissat timing); these are not timing-gate comparisons between the binaries. `end_to_end_s` in each original arm adds precisely its source snapshot read/hash/parse, projection, renaming, lowering, write, CNF digest/pin, solve, verdict/log decode, and full model or proof checks including required digest verification. The synthetic copies begin at CNF emission and do not charge source lowering or synthetic permutation creation. Private tool pinning and import are one-time preparation, not charged; no cached proof or model check was treated as free.

`000046` guard enable reduced binary DRAT from 2,938,512 to 56,088 bytes; DRAT replay 1.223 → .446 s. Across the five same-prefix renames, off/on solve 84.7–95.0 / 39.0–45.7 ms and proof replay 1.467–1.501 / .447–.458 s; off proof size 3,091,359–3,342,107 vs on 68,184–70,818 bytes. All five on copies had **0 conflicts and 0 decisions**, versus 255–384 conflicts and 351–2,352 decisions off. This removes generic CDCL search work on the sampled csplit orderings, not just a particular solver's array-loop implementation. The factor rows trade off counters with no credible checked-wall gain. They remain slower than native with the same class of source model verification charged (.687–.701 s native; ~.407 s native range).

The clausal review found gaps in process-tree supervision, proof digest binding, SAT-lift incompleteness, arm timing, and optimized-Python provenance checks. The final replay used the corrected path: the subreaper kills escaped descendants, check reports must match the observed raw/proof hashes before and after, failed source lifts retain only CNF evidence and fail the driver, and frozen/selector checks use `require` rather than `assert`. Hashes are computed from the same source or copy bytes later parsed. The proof writer is under a 128 MiB file cap with `SIGXFSZ` ignored in its exec chain (EFBIG instead of a generated core signal); caps and timeouts have distinct non-evidence outcomes. New Rust receipts exercise the corrected positive proof and SAT paths; no intentional crash or new negative checker fixture was run by this lane.

After creating the frozen Kissat corpus above, reproduce the Rust arm on those exact bytes (not a second Kissat experiment):

```sh
host=$(mktemp -d /dev/shm/typed-study/typed-clausal-host.XXXXXX)
host_case() {
  case_id=$1 slug=$2; shift 2
  run scripts/typed-clausal.py "$case_id" "$manifest" "$root" "$host/$slug" "$@" \
    --backend sat-solver --timeout 5 --exact "$scratch/$slug" > "$host/$slug.jsonl"
}
for c in 000046 000331; do
  host_case "$c" "$c" --pure-only
  host_case "$c" "$c-matched" --matched-only
done
host_case 004941 004941-matched
run scripts/typed-clausal-copies.py "$scratch/000046-matched" "$host/copies" \
  --backend sat-solver --timeout 5 --exact "$scratch/copies" > "$host/copies.jsonl"
```
