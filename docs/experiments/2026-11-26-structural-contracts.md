# Structural follow-up: carry contracts, live boundary clauses, and charged preloads

**Decisions.** Keep the carry certificate as evidence for an annotated-design verifier, not a new general arithmetic route: it closed a 128-bit miter that all Boolean hosts missed, but AMulet closed the same task faster and covered more architectures. Do not port the tested live clause policy: it avoided 87% of local queries without delivering a checked solve sooner. The previous experiment's known CEC win **does survive** charging the older dependency-aware miner and independent DRAT on two fresh orders in Rust. That is a real one-parent result, not evidence for turning the miner on globally.

Ran starting 18:35 CET on `205400c`, Ryzen 9 9950X, CPU only. Solver actors single-threaded; up to 13 under the machine queue, with the source timing repeats one process at a time. No held-out data, engine patch or default change. [Frozen protocol, exact manifests, source, raw receipts and scorecard](2026-11-26-structural-contracts-data.tar.xz), SHA-256 `0e1297678dce618c1a85813793c22ca4c42a1a198dcee5ec72c87d41dbef9163`.

## 1. Does the original design's arithmetic contract remove search?

Yes on matched scope. Use unchanged original AIGs from the [AMulet2 TACAS artifact](https://fmv.jku.at/amulet2_artifact/). The AOKI unsigned cases are Homma, Watanabe, Aoki and Higuchi (IEICE Trans. 2006) generated multiplier designs synthesized to AIG by the artifact authors using Yosys and ABC; the original Verilog authors make no warranty about those derived AIGs. Treat the five AOKI circuits as one lineage. Kojevnikov's 128-bit design is from an independent multiplier generator via ISCAS/AIG. Both layouts are declared LSB-first and operand-grouped in the frozen manifest. Source I/O observations on 256 test vectors preflight the mapping but do not prove a result.

The prototype gives a name and weight to each locally checked half/full-adder equation. Its checker exhausts the original cone on the given two or three free cut inputs and checks `a+b+c = sum+2·carry`. The signed weighted sum must cancel all intermediate wires and leave the exact mathematical product on the declared primary bits. Producer candidates and simulated behavior are not trusted. Verified source arithmetic certificates are not labelled DRAT UNSAT. AMulet 2.2 `-certify -p2` was independently checked by Pacheck2 against the target, and its starting polynomials and product specification independently re-derived from the original declared AIG. Full-width unsigned output equality modulo 2^width implies integer equality.

| Original source | Shape | Carry certificate | AMulet checked source route |
|---|---|---|---|
| `sp-ar-rc` | 64-bit array, ripple | Verified | Direct |
| `sp-wt-rc` | 64-bit Wallace, ripple | Abstained | Direct |
| `sp-dt-rc` | 64-bit Dadda, ripple | Verified | Direct |
| `sp-wt-ks` | 64-bit Wallace, Kogge–Stone | Abstained | Adder substitution + equivalence + LPAC; direct timed out |
| `bp-wt-rc` | 64-bit Booth, Wallace, ripple | Abstained | Direct |
| `kojevnikov-128` | 128-bit, independent lineage | Verified | Direct |
| `bad-array` | Array, bit 9 inverted | Abstained | Timed out; independent SAT witnesses refuted equivalence |

The carry proofs checked 3,968 full adder rows, 64 half adder rows and 4,096 terminal products on each of array and Dadda. On Kojevnikov they checked 16,128, 128 and 16,384 respectively. The checker rejected wrong input layout, shifted weight, missing row, wrong phase, and a mutated AIG even with its SHA-256 rebound. A separate four-bit exhaustive control checked the source reader/miter emitter, original-CNF DRAT, original-CNF and source-level SAT counterexample, and rejected an LPAC certificate under the wrong layout.

Kissat 4.0.4, CaDiCaL 3.1.0 and the pinned Rust default got shared-input, structurally hashed AIG miters with no arithmetic hints, two new DIMACS orders (`35831`, `36013`), 12 s producer allowance, 18 s checker allowance and proof writing. All 24 runs on the four equivalence pairs timed out. All six mutant runs returned models checked both against the miter and by source AIG evaluation. The prototype checked **both** Kojevnikov and the independently built column reference against the same product in **7.39 s** summed producer+checker time, deciding that exact source equivalence. AMulet also checked both, in **6.01 s** from separately measured source runs. The prototype did not certify both sides of any of the other three registered positive pairs. These are representative examples of lost structure, not a 12 s lower bound for every Boolean formulation or another solver on them.

### Does it beat the specialized verifier?

**No end-to-end win.** The three certified originals were each repeated three times, same original bytes, alternating producer order, one process at a time under lock. Seconds, medians. Verification for AMulet includes independent input/target binding; LPAC bytes exclude starting axioms and target files, which would increase reference artifact size.

| Source | Carry production + checking stages | AMulet production + binding/checking stages | Carry / LPAC proof bytes |
|---|---:|---:|---:|
| Array | 0.795 + 0.146 | 0.138 + 0.487 | 223,812 / 7,394,573 |
| Dadda | 0.802 + 0.145 | 0.245 + 0.649 | 223,800 / 13,067,318 |
| Kojevnikov | 3.288 + 0.533 | 0.734 + 2.065 | 1,009,755 / 30,398,603 |

Medians of complete measured runs: Carry / AMulet = 0.945/0.627, 0.948/0.900 and 3.821/2.821 s. The **30–58× smaller proofs and 3.3–4.5× faster validation stage** are real on these three inputs; none of that makes nomination/production faster. Nomination (~0.74 s on the two 64-bit successes, ~2.93 s on Kojevnikov in the primary receipt) dominates our implementation. A generator already naming those rows could avoid rediscovery; that is a useful candidate interface, not a measured end-to-end producer speedup.

Two mechanism diagnoses kept the negative evidence:

- **Wallace ripple is not merely a bigger cut problem.** Zero cut-limit drops; the initial high output `98881` is XOR of carry `98875` and signal `98865`, not that carry. Checked the exact top-bit parity rule on a manufactured fixture and rejected wrong phases, layout and a rebound mutant. Supplying that actual top contract on Wallace exposed 3,949 full-adder and 383 half-adder rewrites instead of zero, but left 12 unexplained frontier occurrences and matched 4,066/4,096 expected coefficients. The producer still abstained. “Recovered nearly all terms” is not a verified multiplier. Booth and prefix cases remain unsupported by this proof search.
- **A real module boundary changes the problem.** On `sp-wt-ks`, the independently lowered original-vs-rewritten miter took 11.962 s to produce and 1.690 s to check. AMulet's own isolated final-adder miter (4,244 variables, 11,346 clauses) took **0.469 + 0.225 s** with the same reference solver and canonical checker. The latter verifies the *emitted module CNF* and trusts the upstream binding of that module to the design, whereas the former binds the exact full source pair. With measured substitution and rewritten-product certificate, the conventional specialized stages sum to about 1.52 s on this case; the more independently bound route took 14.74 s. Exploring the failed direct 20 s path before choosing normalization would exceed the 30 s source allowance. Do not claim a win against a full-miter substitute for the actual specialized route.

## 2. Should local boundary clauses be mined on demand during CDCL?

Not with this policy. The CaDiCaL 3.1.0 IPASIR-UP prototype truly invokes a bounded local SAT proof **after both literals of a nominated clause are false** in live search. It refuses unknown and unproved proposals. Plain, observed-only, eager local proof and live local proof share the library, limits and text proof settings; the last three share the exact observed-variable set per input. Before the benchmark, two smoke cases exercised all four modes: four original checked refutations and four original checked models, with the valid candidate published in the live mode and a deliberately false candidate queried but not published. The scratch tracer initially crashed on destructor ownership (connected CaDiCaL proof tracers are deleted by the solver); scoped disconnect fixed it before collecting any benchmark cells. No solver library modification.

Two fresh order-copies each of the known `46241e4c`, large miter `8fa68e4a`, and SAT CEC `54b342b7`; 12 s producer budget including input reread/candidate generation for the non-plain arms, independent proof/witness checks charged separately. Plain ignores the candidate file. Each accepted timed UNSAT proof checked against the exact original CNF; no replay was needed. These known potentially useful regions were fixed before any run, and lacked the archived miner's dependencies on earlier learned equalities.

| Mode / 6 cells | Checked SAT | Checked UNSAT | Timeouts | Local queries | Published binaries | Local CPU (s) |
|---|---:|---:|---:|---:|---:|---:|
| Plain | 0 | 2 | 4 | 0 | 0 | 0 |
| Observe only | 1 | 2 | 3 | 0 | 0 | 0 |
| Upfront | 0 | 2 | 4 | 19,207 | 13,733 | 1.213 |
| Demand | 0 | 2 | 4 | 2,500 | 909 | 0.381 |

Producer PAR-2, SAT / UNSAT / combined (seconds, 24 s timeout penalty): plain `24.00/13.31/16.87`, observed-only `17.84/14.12/15.36`, upfront `24.00/14.15/17.43`, demand `24.00/14.10/17.40`. The observed-only SAT gain is one order, not a mechanism or new configuration. The only UNSAT parent checked in this lane was `8fa68e4a`: plain **4.11–4.46 s verified total** versus demand **5.59–6.16 s**, including prepass and final checker. Even ignoring nomination time, observed-only producer was 3.03–3.32 s vs plain 2.45–2.77 s. Observability both adds notification work and changes which variables can be eliminated; this does not prove all native lazy policies are worse. It does show that saving 0.83 core-seconds in local checks did not change the deployment decision.

## 3. Does the earlier CEC win survive charging the actual miner?

Yes on the **known** `46241e4c`, no on the large negative control. This closes the prior [conditional charged question](2026-11-26-local-cone-boundaries.md) without claiming transfer. On the two fresh live orders, rerun the archived miner with proved alias dependencies enabled. Budget inputs, local discovery, per-order independent RUP challenge, staging, host proof, composition and independent original-CNF DRAT. Subtract prepass from the host allowance; a 12 s *checked* envelope is the decision limit and late certified proofs are explicitly separate. Timings sum the observed non-overlapping stages; no estimate substituted for mining/checking. CaDiCaL library plain receipts from the live panel reused, not rerun.

| Parent / host | Base, checked ≤12 s | Charged, checked ≤12 s | Charged total checked (s) |
|---|---:|---:|---|
| Known CEC, Rust | 0/2 | **2/2** | **9.84, 11.90** |
| Known CEC, CaDiCaL | 0/2 | **1/2** | timeout, **9.37** |
| Known CEC, Kissat | 0/2 | 0/2 | 14.97, 14.98; both late and verified |
| Large miter, Rust | 2/2 | 2/2 | 10.02, 10.14 vs 4.11, 4.98 base |
| Large miter, CaDiCaL | 2/2 | 2/2 | 9.60, 9.56 vs 4.11, 4.46 base |
| Large miter, Kissat | 2/2 | 2/2 | 11.22, 10.92 vs 5.93, 4.89 base |

On the CEC, actual mining+collective checking+staging took 2.21–2.23 s; the mask-free pipeline published 2,186 and 2,166 binaries. Of those, 1,685 and 1,693 overlapped the weaker eager live pool: **501 and 473** binaries absent from that pool respectively. Not a clean scheduling ablation: the earlier miner can use previously proved aliases and the phased-upfront live solver froze 2,397 observed variables. Neither evidence identifies which clause or mechanism is indispensable. On the large miter discovery cost **5.53–5.68 s**; the best unmodified checked answer was already **4.11–4.46 s**. A generic pass would therefore bake in a sizable avoidable cost. One-order Rust headroom on the known positive is only about 0.10 s under 12 s; do not infer a large ratio from an unknown baseline time. All 15 charged-panel UNSAT answers, including both late Kissat answers, independently checked against original CNF.

## Effort and what to carry forward

Started at 18:35; measurements settled by 18:56, followed by archive and verification. The budget was a cap, not a target. Pin/build, code/proof review and controls took most of the wall time, not long screens. Prototype tasks ran concurrently (8m43s and 12m07s to first delivery); one teardown issue was isolated by a four-variable reproducer before any live batch. The three overlapping evidence lanes reused existing references, runner and previous case hashes. No general feature build, no variable-order search and no large race.

| Phase | Measured elapsed scope | Accounted core-seconds |
|---|---:|---:|
| Source references and Boolean pair runs | 59.27 s queue span; separate column comparator 3.06 s | 63.80 specialized source chain + 289.98 Boolean producers |
| Carry panel and diagnostic source repeats | 3.92 s panel + 30.20 s serial repeats, plus small controls | 12.55 + 30.01, excluding small controls |
| Live screen | 24.29 s queue span | 212.36 hosts (includes local work) + 13.20 independent checks |
| Charged replays | 37.09 s queue span | 127.44 hosts + 27.51 final DRAT + 15.75 mining/collective checks |

About **0.22 core-hours** accounted in these lanes. Of the 74 physical Boolean producer runs, 44 timed out: **521.63 core-s (~0.145 core-hours)**, 83% of the Boolean producer subtotal. This does not include the two separate 20 s specialized producer timeouts. The large fraction is not a waste estimate; each timeout was in a capped matched test answering a different decision. No duplicate unchanged CaDiCaL runs in the charged lane. Archive score replay runs no solvers.

**Keep the big wins separate from tuning.** Source contracts removed search and shrank proofs; actual module boundaries made the verifier's adder check cheap; CDCL's live publication budget was not the bottleneck in the tested approach. The next engineering bet, if we can get a caller to supply correct boundary or carry metadata, is **proof-carrying contracts at that boundary**. Require a second independent real design with a checked end-to-end win and cheap rejection on a miss before making a route generic. No priority for another broad spectral/ordering screen or scheduler tweak based on these measurements.

## Reproduction

`pins.txt`, `protocol.md`, `designs.json`, and `queue-logs/` record hashes, limits, and stage completion. Older cone source reused in `prior/`. Original AIGs are from `artifact/AMulet2.0_artifact/sect5_eval/benchmarks/{aoki_unsigned,kojevnikov}` in the linked ZIP; `study_a.py prepare` validates their digests. `prepare` also emits the public-output mutant, independent column reference and both miter orders. Pin the five repository binaries to `pins.txt`. Build AMulet and Pacheck with their pinned `./configure.sh; make -j4`, GMP dev headers via an extracted Fedora RPM (no system install), `CPLUS_INCLUDE_PATH` pointing into its include tree, and `LIBRARY_PATH` to a private `libgmp.so` link to the system soname. Build the live helper with:

```sh
c++ -std=c++17 -O2 -Wall -Wextra -I tools/src/cadical/src "$d/lazy/boundary-live.cpp" \
  tools/src/cadical/build/libcadical.a -pthread -o "$d/bin/boundary-live"
```

From checkout root, after unpacking the archive into private tmpfs `d`, `uv run --no-project python "$d/score.py"` reproduces `score.txt` without running solvers. Check exact input/certificate receipts in `arithmetic-*.jsonl`, `live-*.jsonl`, and `charged-*.jsonl`; compact carry certificates are retained under `carry-results/`. Bulk CNFs and solver proof streams are omitted; hashes and original-CNF verification receipts retained. To rerun, use a fresh output directory with archived sources, pinned binaries and AIGs, `GLIBC_TUNABLES=glibc.malloc.hugetlb=2`, `ulimit -c 0`, and `uv run --no-project python` for each driver:

- `study_a.py smoke`, `prepare`, `reference --jobs 13`, `sat SEED --jobs 13` (35831 and 36013); `specialized('column-128')` from `study_a.py` separately for the generated reference.
- `study_carry.py smoke`, `panel --jobs 13`; `study_diag.py top`, `adder`, `repeat` (last two serial under lock).
- `live_prepare.py`; `study_b.py smoke`, `panel SEED --jobs 13`; `study_charged.py SEED --jobs 13` (44017 and 44111). Put each multi-worker invocation through `scripts/queue.sh` as one copy per job. Checked timings need not reproduce byte-for-byte; stored score replay does.
