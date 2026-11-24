# Supplement: keep the actual width of signed remainder

22:12 CET, after the separate memory decision. Do not change or reclassify its frozen transfer. Evidence for this supplemental experiment comes only from **discovery**: all three CBMC GCD siblings spend 96–99% of native time in SAT. Inspecting the original parsed `gcd_1` DAG finds 17 distinct `bvsrem(sext24 x8,sext24 y8)`; the printed native preprocessed result has 17 *32-bit* unsigned remainders over sign-dependent ITEs. No memory lemmas apply. This is a C signed-char integer-promotion pattern, not evidence of an SMT-wide bottleneck.

Test just the identity `srem_W(sext x, sext y) = sext(srem_n(x,y))` when both operands are directly sign-extended from the same nonzero width `n` to width `W`. No change for signed division, mixed extension, an unproved range, or a general wide operand. SMT-LIB defines signed remainder by truncation towards zero, with the sign of the dividend. On divisor zero both widths return the dividend; otherwise the magnitude of the remainder is strictly below the divisor magnitude and the result fits in `n` signed bits. The minimum signed dividend with divisor −1 has remainder zero. No original assertion or model variable is discarded. Proof/core/export modes stay on the original path. Check the `8→32` miter independently and adversarial signed/zero cases, not just the target statuses.

One-worker paired intervention, five-second launch-to-exit cap, models requested: all three frozen GCD discovery queries, same patched Bitwuzla binary with the switch off/on; compare unchanged native, and Z3/cvc5 as practical references. Record actual applications, AIG/CNF sizes, SAT work where available, status/verification and total wall. Repeat one primary query in five renamed orders, and keep any null or negative results. Seek both at least 3× fewer CNF clauses and at least 2× raw speedup versus off on all three before calling it a family prize. Reuse of an existing rule in another solver is a reason to reuse that solver, not novelty. This supplemental study is not another broad transfer test: exclude all the prior transfer rows from candidate selection. Look for independently generated examples with precisely this shape in already published benign bitvector development sources before spending more effort; do not count related CBMC variants, renamed copies or hand-built exercises as external replication. Keep inconclusive proofs separate and no default change. Budget at most 30 minutes of active investigation plus independent checks; stop sooner if the mechanism is already absent or the intervention fails.

Supplemental proof-consumer question (22:24, after the native prize, before running a generated Lean goal): does rewriting before `bv_decide` help with producing an actual proof, not just an SMT answer? Generate the same Lean `Bool`-DAG theorem statement for each of the three SMT discovery goals (all original assertions conjoined; universally quantify used constants; reject any unsupported operator). Abstract precisely the matched 8→32 operations into one `wideRem` definition. Compare its proof with the otherwise identical proof after rewriting `wideRem = narrowRem` using the general Lean theorem. One worker; 10 s SAT budget inside the tactic, 45 s hard wall per file, identical imports/configuration; save both failures and the axioms Lean reports. The translation from SMT-LIB into this Lean goal is trusted, not itself a certified frontend. This tests proofs of the generated Lean statements, not the semantics of CBMC or all theorem provers.

## Result: keep width at the caller

Single-worker locked runs, Ryzen 9 9950X, no GPU, fresh processes, warm files, five-second launch-to-exit budget, original SMT-LIB, model requested. The same native solver underlies both columns. No change to divider implementation, restart policy, or SAT heuristics. The signed rule ran on distinct parsed subexpressions before lowering; the GCD inputs differ slightly in their active assertions. Timings here exclude independent proof replay.

| Query | Applications | CNF clauses, off → on | Boolean propagations, off → on | Same-binary wall, off → on | Z3 wall |
|---|---:|---:|---:|---:|---:|
| `gcd_1` | 17 | 144,706 → 21,772 | 4,601,959 → 861,469 | 382 → 64 ms | 980 ms |
| `gcd_2` | 16 | 136,118 → 20,710 | 45,821,220 → 3,768,042 | 3,198 → 344 ms | 3,189 ms |
| `gcd_3` | 16 | 136,118 → 20,710 | 36,988,250 → 3,835,358 | 2,550 → 327 ms | 2,563 ms |

The unchanged native CLI and its twin also solved all three (379 / 382 ms, 3,184 / 3,172 ms, 2,532 / 2,623 ms). cvc5 timed out on all three. Each row passes the frozen **family-only** gate: 6.57–6.65× fewer clauses, 6.0–9.3× lower raw wall. All five declaration/variable/assertion permutations of `gcd_1` kept the 144,706 → 21,772 clause reduction; raw off/on ratios were 2.35–7.60×. These are siblings and copies, not eight independent wins. Separate passive [work counters](typed-width-counters.jsonl) show fewer propagations and decisions rather than a faster propagation loop.

**Correctness boundary.** The Lean theorem [`TypedStudy.signExtend_srem`](TypedRewrites.lean) proves the rule for *all* input widths `n ≤ w` in Lean bit-vector semantics. Proof: equality of signed integer interpretations, sign extension preserves that interpretation, and both remainders are `Int.tmod`. It does not assert the false corresponding rule for division. An audit-only printer serialized the *actual C++ replacement* without introducing let variables. Its disequality [miters](typed-width-miters.json) at 1→2, 3→8 and 8→32 bits all had canonical DRAT checks; they cover every pair of operands at those widths, including zero divisor and signed extrema. Negative fixtures kept signed division, unsigned remainder and mixed zero/sign extension off. The original three VCs and all five permutations have [separate clausal proof receipts](typed-width-evidence.jsonl.gz) for the original, not narrowed, input. Their independent translation and DRAT checks took 24.9–47.4 s per unique input on this diagnostic batch. Do **not** call the subsecond native timings certified end-to-end proofs of CBMC.

### Actual proof production with the same theorem statement

Lean 4.35.0 (`eb6cafb7290e8bd5f2937522d8d804f58f02bafc`), one worker, stock `bv_decide`, 10 s internal SAT limit and 45 s process cap. Each original source DAG was rendered as a Lean `Bool` expression with all used variables universally quantified and all original assertions conjoined. A local operator parameter stands for exactly the matched `8→32` remainders. Both files for a query have **byte-identical theorem statements** asserting that the conjunction is false. The wide proof unfolds the original operator. The narrow proof first uses the general theorem to rewrite that operator, then unfolds and invokes the same tactic. Parsing/export took 4–10 ms per original; full Lean process durations below include imports, elaboration, tactic setup, solving and native LRAT checking. These are actual file results, not projections from SMT counters.

| Generated theorem | Wide `bv_decide` | Rewrite, then `bv_decide` |
|---|---|---:|
| `gcd_1`, 23 assertions | SAT subsolver timed out; **no proof** | proof accepted in 1.30 s |
| `gcd_2`, 22 assertions | SAT subsolver timed out; **no proof** | proof accepted in 5.26 s |
| `gcd_3`, 22 assertions | SAT subsolver timed out; **no proof** | proof accepted in 2.32 s |

The timed-out files exited 1; their diagnostic `sorryAx` is **not** accepted. All three narrowed files exited 0; `#print axioms` lists `propext`, `Classical.choice`, `Quot.sound`, and the generated `_native.bv_decide` axiom. This is Lean proof production with native certificate checking, not a claim of kernel-only execution of LRAT checking. The small SMT-to-Lean emitter and the original C-to-SMT frontend are not formally verified. The takeaway for an agent-driven prover is concrete: rewrite with a proved identity before invoking the bit-blasting tactic. No need to weaken the theorem or change its SAT budget.

**Decision.** Positive local prize, including a real proof-time benefit. In a lifter/prover already holding typed `srem` and sign-extension nodes, apply the proved width identity before lowering if the shape occurs. Do not add a guessed-width transformation to the generic DIMACS engine. The [independent search for the exact syntax](typed-width-exposure.md) screened 1,203 admitted files from 24 families outside the primary panel; none contained both `bvsrem` and `sign_extend`. This is not evidence of zero modular arithmetic elsewhere; it is a reason not to invest further in this single matcher without real target traces. No native rewrite on assumptions, proof requests or arbitrary-width operations is promoted.

### Reproduction and timing

From the [main study setup](2026-11-24-typed-decision.md), with `BUILD`, `R`, `P`, `S`, `Z3`, `CVC5` as there, a working pinned checker bundle, and `LEAN` pointing to the installed Lean 4.35.0 binary, not an updating toolchain alias:

```sh
set -euo pipefail
X=$S/rebuilt-width
scripts/build-typed-bitwuzla.sh width "$BUILD" "$R/prefix" "$X"
awk -F '\t' 'NR==1 || ($1=="discovery" && $2=="cbmc-svcomp14-gcd")' \
  docs/experiments/typed-program-manifest.tsv > "$X/gcd.tsv"
uv run --no-project scripts/typed-width-inputs.py "$X/bitwuzla-width" "$X/gcd.tsv" "$P" "$X/inputs"
scripts/queue.sh add 3 typed-width-replay uv run --no-project scripts/typed-race.py \
  --panel "$X/gcd.tsv" "$P" --split discovery --solver "$BUILD/src/main/bitwuzla" --candidate "$X/bitwuzla-width" \
  --feature width --z3 "$Z3" --cvc5 "$CVC5" --jobs 1 --out "$X/originals"
scripts/queue.sh add 3 typed-width-orders uv run --no-project scripts/typed-race.py \
  --panel "$X/inputs/copies.tsv" "$X/inputs" --split copies --solver "$BUILD/src/main/bitwuzla" \
  --feature width --candidate "$X/bitwuzla-width" --arms width off --jobs 1 --out "$X/orders"
scripts/queue.sh add 3 typed-width-lean uv run --no-project scripts/typed-width-lean.py \
  "$LEAN" "$X/gcd.tsv" "$P" "$X/lean-goals"
scripts/queue.sh run
"$LEAN" docs/experiments/TypedRewrites.lean
```

The first timing binary SHA is `2f263a3d958f6452b14bd1a8a1fae25efc968fac26d3f3b0570afe49f7fe0a5f`; the audit printer fix produced `63e63052e640d994ad3350537690727025b17391006afa9df756c0cf488c118d` for the miters and copies, with no inference change. Fresh 18-cell original race 40.95 s lock wall (includes three 5 s reference timeouts); five paired copy checks 1.98 s launcher elapsed; eight original/renamed clausal proof jobs 47.63 s elapsed at eight workers. Running the six actual Lean files took 42.64 s, with 30 s of solver timeout budget spent on the wide controls. Additional source census 12.16 s on the cached archive. [Original timings](typed-width-originals.jsonl.gz) · [copies](typed-width-copies.jsonl.gz) · [Lean statements, outcomes, axioms and timings](typed-width-lean.jsonl.gz) · [script to regenerate the Lean sources](../../scripts/typed-width-lean.py).