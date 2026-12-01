# An hour of floating-point verification: HardFloat FMA, BF16 softmax, and rounding boundaries

**Result.** The previous all-finite FP32 FMA equivalence gap closed. The full finite, nearest-even, 32-bit result claim checks compositionally on the pinned HardFloat Release 1 RISC-V circuit, including both the ordinary Yosys fused `alumacc` gate topology and its `-noalumacc` counterpart. Four-logit BF16 softmax has a useful all-finite *error* guarantee in a specified model, but neither that guarantee nor FP32 intermediates imply correctly rounded BF16. The real RX 9070 XT reproduces that distinction. The hour also found exact safe-rewrite regions for BF16 widening and a verified error decomposition for one real library polynomial.

Window: 2026-11-26, 21:09:26–22:09:26 CET. Ryzen 9 9950X, one RX 9070 XT (`gfx1201`, PCI `0000:03:00.0`) for the hardware lane, workspace HEAD `205400c4299fc0a0f911118b409436d137731c33`. Research only: no Rust engine, defaults, drivers, or software installation changes. Planned and adaptive protocols were frozen before their measured cells. This is an arithmetic proof investigation, not a solver promotion benchmark.

## 1. FP32 FMA: finish the whole finite result-bit proof

### What was proved

For all finite binary32 `a,b,c`, including both encodings of zero and subnormal inputs, HardFloat returns the exact `a*b+c` rounded **once** to nearest-even FP32. The result may be a signed infinity from overflow. All 32 result bits are covered, not just numerical equality with signed zeros identified. This is a composed source/gate argument: canonical CNF+DRAT subproofs, a gate-bound integer carry certificate, and mathematical proof of the compact exact reference and its rounding. Lean 4.35 checks lattice rescaling and rounded-index invariance, not all Verilog semantics. Yosys, the AIG/CNF bindings, and the small arithmetic checkers remain part of the trust boundary. Mathematical NaN/infinity-input handling, full flag correctness, and other rounding modes are **not** claimed.

### What changed from the unsuccessful monolithic run

The [preceding run](2026-11-26-fma-exact.md) had 264,137 monolithic clauses and failed to close at 4 seconds in our solver and Kissat; sharing only the product reduced the clause count, but also timed out. This hour did **not** retry those cells.

1. **Separate and prove the actual integer product.** Expose the unsigned 24×24 → 48-bit product before Yosys can fuse it with the aligned C. Verify the source-to-gate cut and its zero 49th context bit. The existing carry miner could not peel the actual prefix adder. A canonical DRAT proves a local prefix-to-ripple substitution, and a separate weighted certificate checks all 576 partial products and every required carry row, proving the original product. The no-`alumacc` FMA reassembly bridge checks in 0.136 s including DRAT checking.
2. **Split by relative bit position, not by operand.** In each of the 74 overlapping LSB-exponent gaps `−24..49`, both terms fit into a 75-bit exact signed reference sum. Two far regimes and two zero regimes are separate. A checked complement proves the union covers every finite admissible product. The far and zero proofs cover 78.4893% of uniformly counted finite encodings; that is an exact combinatorial count, not a workload frequency.
3. **Prove and share the aligned-sum boundary.** One proof per gap establishes the actual alignment/adder output agrees with the mathematical boundary for every abstract legal product. A second proof rules out output differences with those established equalities. The second query already requires the same guard; neither proof alone establishes equivalence. For very small C, preserve its sign and nonzero status: `1.5 * nextUp(1) − minSubnormal` is just below a midpoint and rounds to `0x3fc00001`. Deleting C creates a tie and changes the result to `0x3fc00002`.
4. **Transfer back to the default fusion.** Byte-bound before/after AIGs were not structurally the same. A MAC-only downstream miter timed out. Cutting the **four actual neighboring pre-stage state words** as well (47 bits), checking their sources, and proving the 49-bit unsigned fused `A*B+C` by weighted conservation made the transfer check. The successful replay took 1.45 s wall after synthesizing both graphs. Relative equivalence covers all 37 public result/flag pins and all public input bit patterns; it transports only the mathematical claims we had on the original topology.

| FMA evidence | Outcome |
|---|---|
| Overlap | All **74/74** gaps; **148** independently accepted DRAT receipts, 722,163,395 raw proof bytes |
| Far/zero + coverage | Four semantic regions, coverage and source/reassembly bridge checked |
| Physical reuse of proved boundaries | Tested on three already-known gaps: 35–44% fewer clauses; about 0.1–1.1 s less producer+checker wall with common interface unchanged |
| Fixed shift without shared sum | Align-only gap23 still unknown; align+normalize checks a narrower slice, not a useful full-domain route |
| Wide-vs-compact direct SAT | Three selected cases unknown at the original cap; rely explicitly on exact dyadic arguments and checked scale lemmas, not those results |
| Additional exception properties | For finite RNE: no invalid/divide-by-zero, OF/UF disjoint and imply NX, OF iff result is infinity; full gradual-underflow slice also verified |

A verified exception witness: `0x00800000 × 0xbf7fffff + 0x80000000` returns **`0x80800000`**, the smallest negative normal, yet signals **UF+NX**. With an unbounded exponent the exact midpoint still lies in the tiny range; final subnormal-grid rounding reaches normal. Conversely, `0x00800000 × 0x3f000000 + (−0)` is an exact subnormal with no flags. Checking only `isSubnormal(output)` gets both directions wrong.

**Solver lesson.** The large gain was not a stronger Boolean search rule: it was a proved relationship between *named arithmetic signals* before a variable shift. Published [industrial FMA verification](https://past.date-conference.com/proceedings-archive/2005/DATE05/PDFFILES/10E_1.PDF) already uses exponent cases and multiplier isolation. The hypothesis worth transferring is whether source-provided, checked interfaces give a similar checked benefit for another independently implemented circuit or another caller, not whether this one proof tunes CDCL.

## 2. Four-logit BF16 softmax: one bound, two different rounding misses

**Model.** Inputs are already finite BF16, exactly widened; subtract max, correctly round FP32 `exp`, sum and divide in FP32, then round to BF16 once. All [prior grid](2026-11-26-bf16-softmax.md) inputs were not rerun. I tested the two named misses and a new 192-row panel chosen with each target within 0.449 local FP32 ULP of a BF16 midpoint. The new oracle uses exact rational interval evaluation (scaled alternating series and outward squaring), not the original Decimal oracle. Mismatch frequencies are not representative of real tensors.

| Statement for the specified arithmetic model | Result |
|---|---:|
| All-finite max component absolute error, FP32 left sum/divide, before output cast | `< 3.651e-7` |
| Same, pairwise sum/divide | `< 3.055e-7` |
| Final BF16 conversion, all probabilities in `[0,1]` | adds at most `2^-9 = 0.001953125` absolute |
| Left-sum/divide relative error for true probabilities `≥1e-6` | `< 1.2890e-6` before BF16; `< 0.3907545%` after |

The bound uses `Σexp≥1`, exact maximum weight `1`, and `t exp(−t)` to bound how FP32 error in the shifted exponent argument affects probability even at huge logit gaps; subnormal and subtract-overflow cases are included separately. The stated post-round FTZ arithmetic *absolute* bound also holds, but the adaptive interval shortcut cannot treat flushed values as ordinary FP32 rounding cells, and neither claim is a theorem about HIP `expf`.

- `x=(0,−37/1024,−37/1024,−37/1024)`: the exact quotient with the computed FP32 denominator is still **below** the BF16 midpoint. FP32 division lands **on** it, then the final ties-even BF16 cast picks the wrong neighbor (`3e84` instead of `3e83`).
- `x=(0,−49/16,−49/16,−49/16)`: sequential summation has already moved even the **exact** quotient above the midpoint. Returning the exact quotient rounded directly to BF16 with that FP32 denominator still gives the wrong `3f61` rather than `3f60`.
- Across all 15 addition trees, the target word changes on **77/192** rows with direct division. Pairwise corrects more rows than it breaks on this panel, but some trees fix errors introduced by an earlier stage and others add them. Rounding the denominator only once is not a correctness guarantee for the complete probability.

### What ran on the actual GPU

Two built HIP kernels on the same RX 9070 XT exposed strict `expf` versus faster `__expf`, direct division versus reciprocal multiplication, pair vs left sum, and optional FTZ. **13,760 traced output words** all agreed with the correct BF16 rounding of the observed FP32 input to the cast. In strict mode the old two misses reproduced *bit for bit* and pairwise fixed both; on the other deliberately difficult rows it sometimes hurt. Changing only `expf` to `__expf` on the same left/division path introduced 21 misses and repaired six. This is a result-bit comparison, not a timing comparison.

| Designated midpoint targets (192 each) | Left/divide misses | Pair/divide misses |
|---|---:|---:|
| HIP `expf` | 88 | 83 |
| HIP `__expf` | 103 | 92 |

Ordinary `expf` itself was not always correctly rounded in FP32 even where final BF16 matched the model. FTZ can erase a **normal BF16** answer: an FP32 subnormal quotient `007fc8de` would round up to BF16 `0080`, but the flagged arithmetic flushes it to zero *before* the correct cast. This is not the same as flushing only BF16 subnormals.

### What to do about rare failures

- For the fixed computed FP32 numerator `q` and denominator `D`, exact BF16 rounding can be recovered conditionally. Check if the FP32 quotient is exactly a BF16 midpoint (low word `0x8000`); only then compare `q` with `D·midpoint` using an exact 33-significand-bit product. The checker matched exact rational division on 12,288 targeted schedule/lane cells and removed all 618 errors **of that quotient**. Relative to real softmax, it repaired 400 and broke 218 because some wrong intermediate roundings had canceled. This requires gradual, correctly rounded FP32 division; it is not an FTZ or native reciprocal fix.
- Correct rounding of *mathematical* softmax needs a bound/filter over the whole chain. Compute conservatively in FP32, return when both bounds round to the same BF16 word, otherwise use local `exp` cells or refine exact rational intervals. On the 192 designated hard components, the local cells resolved 96, 32-bit intervals 38, and 64-bit intervals 58. This is not a worst-case precision or speed claim. Termination for finite BF16 logits follows from transcendence: a nontrivial rational softmax probability would make `exp(2^-133)` a root of a nonzero rational polynomial. Equal logits instead give `1/4`, not a rounding midpoint.
- **Input precision can dominate everything.** Exact FP32 logits `(1024,1025,1026,1027)` store as four `1024`s in BF16, yielding quarters instead of top probability `.64391426`. Centering *before* BF16 storage preserves the gaps here and yields the correct BF16 top `.64453125`. Conversely a unique top logit can disappear into a tie solely at output rounding; the model guarantees a unique BF16 argmax when its stored logit gap is at least `1/128`, and a checked witness with gap `0.00775146484375` ties even with ideal BF16 output. Keep logits if strict ranks matter.

## 3. BF16 widening FMA: when it is safe to unfuse

The [RISC-V widening contract](https://docs.riscv.org/reference/isa/v20260120/unpriv/bfloat16.html) uses a BF16×BF16 **unrounded** product plus an FP32 accumulator, then one FP32 rounding. The fact that BF16 has only eight precision bits does not guarantee its product fits FP32: the exponent range is the same.

Write the nonzero product as `M·2^S`. It fits **exactly** iff the highest set bit is at exponent `≤127` and the lowest is at exponent `≥−149`. `M` has at most 16 bits, so no extra FP32 normal-significand limit is needed. This provides a cheap guard: for two normal BF16 operands with unbiased exponents `e_a,e_b`, any exponent sum `−135..126` is safe for all significands. For arbitrary finite BF16 inputs the exact-product guard preserves result bits **and exception flags** in all five rounding modes when the accumulator is finite.

Reduced exhaustive counting, with independent two-method agreement, found exact product for **3,271,328,768 / 4,261,478,400** ordered signed finite encoding pairs (76.7651%). Under nearest-even the maximal all-finite-accumulator condition is broader: **93.3381%** preserve bits, **89.1878%** bits and flags; these are analytical encoding-domain percentages, not ML statistics. 23,197 native/oracle records agreed; this is x86 `fmaf` versus separately rounded FP32 operations, **not RISC-V silicon validation**. RMM claims come from analysis, not native samples.

Two exact counterexamples:

- `2^-75 × 2^-75 + 2^-149`: split multiplication rounds the product to zero and returns one FP32 subnormal quantum; fused returns **two**. Both BF16 operands are normal.
- `2^127 × 2 − maxFiniteFP32`: split multiplication overflows and remains infinite; fused returns **`2^104` exactly**. Outward rounding happens after cancellation only in the fused operation.

## 4. A real reduced `exp2` polynomial: coefficients, schedule, and output are separate errors

Pinned [LLVM libc float-evaluation `exp2f` kernel](https://github.com/llvm/llvm-project/blob/85a71a8179b2cfe537f44e3757aa052fb3f7b076/libc/src/__support/math/exp2f_float_eval.h), degree six on `[-1/2,1/2]`, Apache-2.0 with LLVM exception. This is the reduced polynomial path before rescaling, **not** verification of the full function or its usual dispatch. Exact rational Bernstein subdivision bounds the approximation from the actual FP32 coefficient bits; separate interval propagation accounts for FP32 evaluation rounding.

| Reduced-kernel result | Evidence |
|---|---|
| Exact FP32-coefficient polynomial vs real `2^u` | Certified max absolute error `≤5.251e-9` |
| Fused / split FP32 source schedule vs `2^u` | Certified total `≤9.10e-8` / `≤1.10e-7` |
| All 32,257 distinct BF16 reduced inputs | Fused/split FP32 get 39/64 FP32 rounding misses; both have zero misses after BF16 cast |
| First quantize only coefficients to BF16 | 68 BF16 misses; all-BF16 split Horner has 90 and an adjacent-input reversal |
| 768 FP32 inputs chosen near BF16 midpoints | Even **exactly rounded FP32 `2^u`** followed by BF16 cast misses 324; pinned fused schedule misses 318 and shows a checked adjacent-FP32 reversal |

The last result is not a typical error rate. It distinguishes a small, proven continuous approximation error from rounding-cell mistakes and monotonicity. The exact polynomial is strictly increasing on the whole reduced interval, but its operation-by-operation rounded evaluation need not be. Independent native extracted-graph checks and directed MPFR controls accompany the rational certificate.

## 5. How the hour was spent, and decisions

Started with targeted probes; scaled only after all three FMA branches checked. The main FMA proof/test invocations totaled **631.67 s measured wall** and **658.71 user+system core-seconds** (~0.183 core-hours), excluding analysis, setup failures and the independent transfer/numerical lanes. The 60 remaining gap packets took **395.99 s** of that, including synthesis, active-guard replay, solving and checking; every one returned checked evidence. About **33 s** of explicitly accounted producer/checker wall hit caps across the changed FMA routes (not a total CPU meter for the hour). Results came from changing the proof obligations, not increasing the old timeouts. Numerical and transfer timings are itemized in their reports. Iteration failures, one checker-inconclusive proof, and unavailable wide closure are kept as evidence, not discarded. No repeat of the old monolithic case, old softmax grid, or a whole solver suite.

Late proof-cost audit: of the 291.492 s spent producing and checking the 148 accepted overlap refutations (excluding synthesis and controls), 102.475 s was in the solver and 189.017 s in canonical checking (**64.84%**). Median complete two-proof case was 2.777 s; max 9.637 s. Switching only to forward DRAT checking on three accepted proofs made two slower and left one inconclusive; it also failed to recover the earlier checker-inconclusive close case. This separate diagnostic cost 27.62 s wall, of which about 18 s hit checker caps. For scaling the method, smaller independently checkable certificates are a better next hypothesis than faster raw search or a global checker-mode switch.

- **Carry forward:** proof-carrying exact arithmetic/state boundaries, with all pieces bound to the actual netlist, and independent forward-error/rounding checking for numeric kernels. A second independent FMA/FPU design with matched full checked charge is the best test of transfer.
- **Practical BF16:** max shift and FP32 intermediates for ordinary softmax; avoid late casting logits with large common offsets when earlier centering is possible. Use an explicit correct-rounding fallback only where the contract requires it. Preserve logits for exact argmax. Do not treat `__expf`/FTZ as identical to the strict path.
- **Do not promote:** no SAT engine default or backend optimization follows from this study. Case closure is a positive arithmetic-verification result, not a claim about general SAT speed or mixed-precision device throughput.

## Reproducibility

Companion reports: `fma/result.md`, `product/result.md`, `fused/result.md`, `softmax/result.md`, `hip/result.md`, `widening/result.md`, `polynomial/result.md`, and `invariants/{result,finish,storage}.md` in the replay attachment. The frozen protocol, exact tool/source digests, aggregate raw logs and `fma/gap-proof-index.tsv` identify the 148 paired CNFs and proofs. `fma/audit.py` audited their original/canonical receipts and live raw hashes. Full raw evidence is kept off the SSD in `/tmp/sat-float-hour.FWxK96` for this workstation session; the compact attachment contains sources, summaries, receipt hashes, and representative exact certificates, with commands to regenerate the bulk proofs. Reported properties are limited to the named artifacts, arithmetic models, and proof scopes.

The independent composition audit (`fma/composition_audit.py`) reconstructed all 148 CNFs from their declared AIG gates and proof obligations, checked that each miter's bad-output literal structurally entails precisely its interface guard, and matched all 10,096 alias clauses. An independent review found a missing same-internal-graph link on the separated side of the fused transfer. The final replay uses the protected marked graph for pre-, post-, and adder proofs; all four regenerated CNFs are byte-identical to the previously checked CNFs, and their proof digests were revalidated. The source-binding recheck and arithmetic-control replay took 1.03 s.
Verified scientific replay: `uv run --no-project --offline audit.py` and `composition_audit.py` from `fma/`; all 74 case packets accepted in the hash/syntax audit, all conditional proof joins checked; `ScaleRounding.lean` passed Lean 4.35 without admitted lemmas. Additional numeric, native and HIP checks are documented per lane (none is a general target-throughput benchmark).

One final source-binding check used the actual marked protected graph and an independently elaborated exact decoder: both 24-bit multiplier operands match the reference for all finite `a,b`, with `c` and rounding-mode bits unrestricted. The strict original CNF refutation checked (`0.026 + 0.058 s`); source synthesis, binding and proof together were 0.46 s. This supplies a directly gate-bound operand certificate in place of relying on the earlier separate decoder check.

Archive receipts (the archived copy of this report precedes this self-hash section):

- Compact replay attachment `floating-point-hour-replay.tar.zst` (16 MiB), SHA-256 `74e3625458294e0ff17df38dcd3a435fb879780e5bd044a5662898682289da50`. Extracted into a fresh directory and independently rechecked nine included DRAT proofs: bridge, coverage, a two-piece overlap example, product prefix and all four default-topology certificates. All nine verified.
- Full raw bundle in tmpfs, `/tmp/sat-float-hour-full-2026-11-26.tar.zst` (389 MiB), SHA-256 `ff070cd640a0440374139de703886ae656684c35ab9881295d016d9a558a14b6`. The compressed stream passed `zstd -t`; it includes all 148 raw overlap DRAT/CNF packets and actual hardware traces. No bulk proof archive was written to the repository.
- Late audit supplement `floating-point-hour-final-audit.tar.gz`, SHA-256 `434e3b99f5a759bf721b48004a5d3a85e28ccf3fe42b0aa88e228efa07f9b587`, contains the cost aggregation, unchanged raw receipt summaries, forward-check logs and directly gate-bound operand source/CNF/DRAT. It pairs with the unchanged earlier archive digests.

## Further questions with a clear decision gate

- **Is this a useful SAT integration mechanism?** Independent candidate: [CVFPU/FPnew `fpnew_fma.sv`](https://github.com/openhwfoundation/cvfpu/blob/52e70f789b92430ffe1da62c8f529f964297bf77/src/fpnew_fma.sv), `NumPipeRegs=0`, FP32 `FMADD`, operands valid/boxed. It has explicit `product`, `sum_pos`/`sum_neg`, `sticky_before_add`, `sum_q`, and `normalized_exponent` cuts but uses an unnormalized fraction for subnormals. Start with normal inputs and derive the widened abstract contract before claiming subnormal coverage; do not reuse HardFloat's normalized-significand range on raw CVFPU subnormals. Try one close and one far guard with and without independently checked cut clauses against the unchanged solver plus a specialized arithmetic verifier. Count fully checked wall, including certificate bytes and source binding; stop if they do not beat the unannotated/reference route or close additional cases. Source inspection only this hour, no CVFPU experiment claimed.
- **Do the rounding issues matter on actual workloads?** Freeze a representative logit trace *before* comparing `expf`, `__expf`, FTZ, and input centering; report near-midpoint panels separately. If strict correct rounding matters, tune a certified filter against an independent oracle rather than select an addition order using known answers.
- **Can a compiler justify unfusing BF16 safely?** A normalized exponent-range proof may establish the exact-product guard cheaply in many kernels. If not, preserve the fused operation. Do not use uniform encoding percentages as an ML prior.
