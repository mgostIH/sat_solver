# Research directions (v1, 2026-11-23)

These are opinions informed by the literature archive (`docs/literature/README.md`) and the experiments in `docs/experiments/`. They are an agenda, not a plan of record. Revise them as results arrive, and keep the reasons for discarding a direction. Sections 1–7 are the 2026-11-22 text; the newest status and course below replace older ones and section 8 where they differ.

## Status and course, 2026-11-24

Sources: [director log 2026-11-24](experiments/2026-11-24-director-log.md), [speed census](experiments/2026-11-24-SpeedCensus.md), [elimination parity](experiments/2026-11-24-ElimParity.md), [incremental phases](experiments/2026-11-24-IncrPhase.md).

**Where the host stands.** Measured on renamed copies (one variable order is one draw): on `dev-race` at 20 s kissat solves about 265 of 292 instances per copy and our default about 245–250. On instances both solve, our total cost is within a few percent of kissat's (geometric means over 35 families: cycles 1.03, conflicts 0.97, propagations per conflict 0.98, cycles per propagation 1.09), so general speed is not the gap. The gap is a short list of families where our search needs several times kissat's conflicts on every copy (random circuits, subsumption tests, a termination-analysis instance, multiplier circuits, xor chains), plus more order-dependence on satisfiable instances than kissat has.

**How we work.** Screens: deterministic work budgets on four renamed copies, one `sat-bench run` per copy, `scripts/screen-compare.py`. Promotion: the wall-clock gate in `AGENTS.md`. Diagnosis: premise on five copies, then switch kissat's features off until it behaves like ours. The adaptive `sat-bench explore` was shelved after three review rounds.

**Course.** Updated after [gate G3](experiments/2026-11-24-G3-hour.md); its invalid long stage supports no default promotion.

1. Parity on the named families, one mechanism at a time:
   - kissat's learnt-clause reduction rules: **default since gate G2**;
   - constant-phase focused intervals (`--focused-phase-cycle`): opt-in. With the corrected signs, +3 solved over four G3 short copies when used alone. ModeParity measured a real cadence difference but no coverage gain on its diagnosis panel;
   - elimination scheduling: ported (`--eliminate-kissat-budget` on branch `elimbudget`). It matches kissat's counts at equal horizons but is −1 in our solver (random circuits +8), and our elimination costs 2 to 4 times kissat's cycles per resolvent on two of three instances (ElimCost);
   - **Sweeping:** opt-in. Two tested rules that permanently stopped sweeping after early zero-yield passes missed substantial later deductions; do not adopt those rules on the [existing evidence](experiments/2026-11-24-SweepEvidence.md). Adaptive scheduling remains open: test alternative signals or temporary backoff against continued sweeping, including late deductions, total work and end-to-end solve outcomes across renamed copies.
2. Incremental: keep phases and restart the rephase cycle at every call (merged). The first symbolic-execution traces are in (ConcolicTrace: VectorCAST sessions via Bitwuzla; microsecond queries, ours ≈ CaDiCaL). Next: larger sessions.
3. **Structural reasoning, before more engine tuning.** [XOR](experiments/2026-11-24-algebra-prize.md) and [counting](experiments/2026-11-24-count-evidence.md) remove search where the structure exists. [The direct-CNF campaign](experiments/2026-11-24-cnf-hour.md) now generates independently checked clausal proofs for recovered Hall obstructions and modulo-three exact-cover contradictions, including signed orders and a non-graph 3-set family. The native counting prefilter added checked answers on the linked collection but did not improve broad development PAR-2. Next question: which *additional* real caller/encoding families expose useful one-hot or capacity structure after preprocessing? Census cheaply before building more inference. The existing data do not justify a general native PB solver or a change of defaults.
   - **Subsequent direct-CNF result:** [validating and translating the actual native witness](experiments/cnf-plus-bridge.md), rather than retrying an independent detector, enabled proofs on all signed orders of two unseen register-allocation parents. Combining that service with pure parity [passed a 3 s development screen](experiments/cnf-plus-combined.md), 5.3–5.5% lower pooled PAR-2 than host twins; counting alone had failed on the broader workload. Keep the portfolio opt-in, and test exposure and full checked cost on real caller queries before a longer promotion gate.
   - **Residual Hall (2026-11-25):** [checkpoint replay and matched preloads](experiments/2026-11-25-hall-checkpoints.md) checked deductions beyond ordinary propagation on edge matching and recovered early ones from binary implication chains on a scheduling encoding. A prechecked clause at zero discovery cost did not improve coverage or pooled native timing; keep the root portfolio opt-in and do not build a general in-search Hall pass from these results.
4. **Smarter exploration of mixed formulas is promising, not established generally.** [Sampling algebraic decision assignments](experiments/2026-11-24-noisy-parity-prize.md) beat uniform proposals on the historical noisy-parity encoding, but failed on independent generated matrices. [Sampling the remaining constraints for model votes](experiments/2026-11-24-residual-vote.md) recovered seven of ten further fresh matrices versus zero for shuffled votes; it missed its stronger transfer target. Use a separate [whole-set routing screen](experiments/2026-11-24-structure-routing.md) to charge recognition and misses against ordinary search. GPU work remains downstream of demonstrated host demand.
   - **Exact mixed XOR (2026-11-25):** [same-host matrix ablation](experiments/2026-11-25-mixed-xor.md) replicated the pure-XOR advantage but found no material mixed-CNF win, despite positive Gaussian dispatch on 51 of 114 mixed order-cells. No general port. Prioritize checked circuit equivalences on named miters; use only missed low-width boundary consequences for any narrower XOR follow-up.
   - **Proof-carrying cuts (2026-11-25):** [five-copy circuit transfer](experiments/2026-11-25-cut-transfer.md) found a checked 0/5 → 5/5 gain on one hard crafted-CEC parent in both references, and checked gains on two parents in Rust. That motivated starting with narrow, opt-in cuts. Depth-one semantic hashing explains the named four-input XOR-chain collapse but adds no repeating hard-panel coverage. Do not use raw merge count as a routing rule.
   - **Native cut width:** [proof-producing AIG cuts](experiments/2026-11-25-native-cuts.md) debuted as `--cut-sweep off|always|auto`, initially off. Width three sharply reduced a verified miter but showed no repeatable win on either of two hard CEC parents, even with its exact deductions preloaded. A width-five scratch build solved all ten orders with original-CNF DRAT but did not improve the broad score.
   - **Selective widening:** [simulation and width ablations](experiments/2026-11-25-targeted-cuts.md) retained 20/20 checked circuit answers with a fair 256-pattern width-five route; four and six leaves did worse on those same cones. The route reduced wide enumeration substantially but did not beat the simple width/size controls decisively on the mixed cohort. At equal 512-bit samples, AVX-512-target codegen did not improve measured routing time. Keep this as experimental evidence, not another production policy.
   - **Three first, then widen:** [the actual two-stage cascade and incidence census](experiments/2026-11-25-three-first-cuts.md) preserved all 20 checked circuit answers but saved under 1% of wide visits on those parents versus simulation-first. Many unresolved classes shared the same fan-in. On a mixed dev panel, most inputs had no recognized AND2 output; dense primes supplied many connected gates and zero narrow deductions. The cascade did not qualify for default promotion. Gate density and merge counts alone are not evidence of useful circuit reasoning.
   - **Width-three promotion:** `auto` is now the default after the [full production gate](experiments/2026-11-25-three-first-cuts.md): +4 answers at 20 s and +1 at 100 s, identical off twins, 424/424 required DRAT checks and a checked late gain. Gains were concentrated in crafted CECs; keep `--cut-sweep off` for ablation and do not ship automatic widening. A stronger wide router should establish that its targeted cones change search, not just that it proves more aliases.
   - **Other CNF representations (2026-11-25):** [matched DIP, ULC and PR screens](experiments/2026-11-25-unorthodox-cnf.md) reproduced strong dynamic-extension wins on parity and aligned-prefix wins on capacity instances, but the existing checked exact routes were faster. DIP did not transfer repeatedly on the mixed panel; aligned prefixes did not beat modern hosts on the remaining FPGA cases. Conditional-autarky probes produced no PR clauses in the tested artifact and configurations. Prioritize circuit cuts, not those ports.
   - **Small CNF interfaces:** [spectral nomination and certified free clauses](experiments/2026-11-25-separator-pilot.md) found four usable width-eight cuts in a bounded 644-parent development census. A verified Kissat gain on one XOR chain vanished after charging the projection; the exact parity route proved the same five inputs faster. Do not port balanced separation or tune more eigensolver iterations from this result. Revisit on genuine non-parity modules or small local regions with short, useful boundary clauses.
   - **Local paired cones (2026-11-26):** [seven-parent proof-checked screen](experiments/2026-11-26-local-cone-boundaries.md) did not find a repeatable new win with free binary boundary clauses. One known crafted CEC went from 0/3 to 3/3 checked at 12 s in Kissat, CaDiCaL, and Rust with auto cuts. Stop the generic cone prepass; try an explicit source-level module or arithmetic contract before more binary-equivalence mining.
   - **Source contracts and live learning (2026-11-26):** [follow-up](experiments/2026-11-26-structural-contracts.md) found independently checked arithmetic wins over Boolean search but not over AMulet, and no advantage from live CDCL publication at the tested budget. The original proof-producing cone miner *does* win fully charged on two fresh orders of the known CEC; its large-miter miss costs more than the baseline answer. Restrict further engineering to declared source boundaries or a separately evidenced cheap route.
   - **Raw floating-point CNF (2026-11-26):** [recovery and checked performance](experiments/2026-11-26-raw-float-cnf.md). Exact Tseitin ownership, scope-conditioned sampling and shared incremental proofs recovered the aligned magnitude relation on two compact HardFloat queries, 0/10 → 10/10 checked. Output-reach filtering cut charged time further. The recovered product cut did not close the monolithic formula; the wide reference lacks most matching relative-coordinate wires. Try constructing and certifying that word on `wide-close23` before generalizing; don't promote the prototype from one design lineage.
   - **Spectral embedding as solver input (2026-11-26):** [five uses checked with the embedding given for free](experiments/2026-11-26-spectral-uses.md) (variable and clause order, low-rank conflict activity, clause retention by dispersion, phases from sign patterns, a degree prior): no gain at equal work in any, with the reason for each in the note. Stop: no eigen-solver in the solver or on the GPU. By-products: huge pages for every solver process (6% to 7% of wall time at an identical search, applied); fully renamed copies run large instances at about half speed in all three solvers (a block-local copy keeps the search variation at 0.86 to 0.93 of the speed; not adopted); two open leads, a clause-polarity phase hint spread over the signed graph and kept beside the constant targets (+4 to +15 of 327 satisfiable instances on five copies, not confirmed at its pre-registered level) and probing that keeps the saved phases (passes its tick screen, needs the regular gate).
5. **Preserve typed semantics before asking SAT.** [Memory-range experiment](experiments/2026-11-24-typed-decision.md): a guarded uniform-memory fact eliminated all 2,344 decisions in our Rust backend on one KLEE query, but gained zero solves on 22 unseen mixed inputs. [Operand-width experiment](experiments/2026-11-24-typed-width.md): on three related CBMC queries a proved signed-remainder rewrite reduced CNF size ~6.6×; Lean `bv_decide` went from three SAT-subsolver timeouts to three accepted proofs of the same statements. Keep these as exact caller-side rules, not guessed DIMACS defaults. Next: measure where real assembly callers spend time and which caller facts survive their existing frontend; charge original-source proof or witness checks to the usable answer.

## Status and course, 2026-11-23 (superseded by the section above)

Sources: [project review](experiments/2026-11-23-project-review.md), [director log](experiments/2026-11-23-director-log.md), [default promotion](experiments/2026-11-23-default-promotion.md).

**Where the host stands.** On `dev-race` (292 instances selected as kissat ≤ 20 s; 20 s, one seed) the default solves 252: kissat 291 by construction, CaDiCaL 3.1.0 242, kissat without inprocessing 230, our default of 2026-11-22 219. Against kissat the remaining 39 are 31 SAT and 8 UNSAT. On commonly solved instances we are about 1.2× slower than kissat and 1.2–1.5× slower than CaDiCaL. The summary item "make the CPU solver a credible host" is met for coverage; the open host items are speed and SAT.

**What changed in how we work** (rules in `AGENTS.md`, "Promoting defaults"):

- Techniques kissat or CaDiCaL ship are promoted by mechanism parity plus non-inferiority, not by a superiority test. Every large step on 2026-11-23 came from comparing counters with the reference on named instances: factoring's budget (reg-n), factoring after substitution with duplicate binaries removed (puzzle), per-root-unit arena scans, dead entries in the VMTF queue.
- The benchmark for anything the references lack is `dev-hard`: the 294 dev instances kissat does not solve in 60 s. Such techniques are first tried on kissat or CaDiCaL themselves.

**Course.**

1. *Host, bounded.* Finish what is diagnosed, then stop adding passes:
   - per-pass cost against kissat's own profile (factoring, subsumption and elimination are the largest non-propagation costs on the worst instances);
   - XOR and ITE gates in congruence closure with proof chains (AND gates exist on branch `equiv`); this is the technique bit-blasted formulas need most;
   - SAT instances: 31 of the 39 losses; no mechanism identified yet, initial phase `true` was tested and rejected;
   - chronological backtracking (one miter instance: 2.2× in kissat when switched off);
   - one framework for passes (occurrence lists, renaming, scheduling, proof emission) before any further pass.
2. *Stronger reasoning on `dev-hard`.* First screen: symmetry breaking (satsuma) in front of kissat solves coloring-clique 5/5 where kissat solves 0/5, and no other family; the matching and counting families (rooks, perfect-matching, interval-matching, tournament, sgen) are solved by no arm at 120 s. A second screen with pseudo-Boolean, parity and PR tools decides which engine to build with proofs.
3. *Incremental and concolic.* IPASIR C ABI, a query-trace corpus, CaDiCaL as baseline. Not started.
4. *GPU.* One throughput test of exact batched propagation on the RX 9070 XT decides whether any GPU candidate filter is worth building. The final solver uses one GPU. Not started.
5. *Threads.* Single-thread results are the experimental measure; a portfolio is worth showing to scale, later.

## Summary

1. **Make the CPU solver a credible host before claiming anything with it.** Improvements to a weak solver are cheap and rarely transfer. Close the obvious gap to Kissat/CaDiCaL with the standard techniques: inprocessing with reconstruction and proofs, rephasing/target phases, mode switching. Wherever possible, check that a technique's effect also shows up in a strong solver: as a preprocessor in front of kissat, or through IPASIR-UP in CaDiCaL.
2. **Build one GPU primitive first: exact batched clause evaluation/propagation over many assignments.** The same kernel serves:
   - probing and short-clause mining (exact; the CPU rechecks by RUP);
   - local search (discrete, with continuous as a variant);
   - checking many candidate models or sibling queries in concolic execution.

   This is the GPU direction with the best evidence (GPAP), it fits 8 GB, and it needs no FP64.
3. **Prefer "stronger reasoning" research over heuristic tuning.** Symmetry breaking (2026 competition winner), structure recovery, Gauss–Jordan and PR/SDCL give exponential separations on the families where CDCL is provably weak. Heuristic evolution by LLMs is proven but crowded and compute-hungry, as AESAT, SATLUTION and Lymphosat show.
4. **Keep incremental solving first-class.** Concolic execution lives on assumption-heavy query streams. Competitions under-weight that workload, which is good for us: less crowded, and directly useful for the end goal.
5. **Hold every hybrid claim to resource-matched controls.** The definition agreed with the user: same CPU, same thread count (host threads feeding the GPU included), plus one consumer GPU that would otherwise be idle; the measure is the wall-clock improvement over the CPU-only baseline. Don't pre-classify SAT/UNSAT. Include random-hint and CPU-helper controls. Most published GPU SAT speedups do not survive these: they add 100+ CPU threads and datacenter GPUs, and compare against single-threaded baselines.

## 0. Status at the end of 2026-11-22

Evidence-based changes to the agenda below; details are in `docs/experiments/`.

- **Benchmarks and method.** The GBD `dev`/`heldout` sets exist; the quick set is chosen by kissat time only. A single run per instance is a lottery on SAT instances (same build, another seed: 1.8 s versus a timeout). Merge decisions use `REPEAT=3 scripts/ab.sh --full`.
- **On by default:**
  - C1 (mode switching, target/best phases, rephasing with a walk);
  - root subsumption and vivification;
  - block-UIP shrinking and three LBD tiers;
  - watch cleanup proportional to deletions.

  On `dev` at 100 s, the current defaults solve 120 of 240 runs (3 seeds, about 40/80 per seed); kissat solves all 80. At 200 s, the solver before C1 solved 30/80 and C1 50/80.
- **Opt-in, proof-checked, awaiting evidence:**
  - failed-literal probing;
  - equivalent-literal substitution, with model reconstruction and incremental mapping;
  - BVE with incremental restoration;
  - SAT sweeping;
  - saved-position watch scans.
- **Corrections:**
  - Kissat 4.0.4 has no failed-literal probing. Its `--probe` bundle is congruence, substitution, backbone, vivification and sweeping.
  - On ad9eb9, kissat's ×12 comes from sweeping during search, not from elimination.
  - Our sweeping reaches kissat's reduction before search starts, but finds 250 substitutions by 30k conflicts where kissat finds 750 by 19k. Each mini-solver query costs too much. A kitten-style mini solver is the next step there.
  - Inprocessing must not force restarts: forced vivification restarts cut stable-mode runs short, measured on ec84eecb.
- **GPU track re-ranked.** CPU failed-literal probing did not reduce conflicts on our instances, so G1's first use case, batched GPU probing, lost its motivation. Better-founded GPU uses now:
  - bit-parallel random simulation of extracted gates, to produce sweeping/equivalence candidates (after gate extraction exists);
  - batched screening of sibling queries and cached models for concolic execution (section 5).

  Per-formula kernel specialisation (JIT) would use HIPRTC from Rust, and only if simulation turns out to dominate.

## 1. Positioning

| Area | State of the art | Crowding | Our angle |
|---|---|---|---|
| Sequential CDCL heuristics | Kissat lineage + LLM-evolved variants (AE-Kissat-MAB won 2025) | Very high | Use, don't compete. Evolve only our own components, on held-out families. |
| Family-specific solvers | Lymphosat: 100+ LLM-generated per-family solvers (2026 AI track) | Rising fast; generalisation questioned | Only for families we actually care about (concolic queries). |
| Structure/simplification | CaDiCaL 3.0 congruence/sweeping/BVA; satsuma symmetry (2026 winner) | Medium | Proof-producing structure reasoning; GPU-assisted detection/probing. |
| Strong proof systems | SDCL/PR research prototypes; MaxSAT-guided PR (2023/2025) | Low | Practical pruning checks, possibly batched on GPU. |
| GPU SAT | Heavy-resource papers (GaloisSAT, TurboSAT), exact BCP for sampling (GPAP) | Medium, weak evidence | Honest single-consumer-GPU evaluation; exact bounded GPU work. |
| Incremental / concolic | CaDiCaL (IPASIR, IPASIR-UP, LIDRUPE proofs), backtrackable inprocessing | Low–medium | Query-stream benchmarks, assumption-aware simplification, batched query pre-filtering. |

## 2. Phase 0: infrastructure (in progress)

Done in the first session:
- correctness-first workspace with differential, metamorphic and proof-checking tests;
- pinned baselines (kissat 4.0.4, cadical 3.1.0, drat-trim);
- a harness with model and proof verification;
- a generated dev suite;
- the paper archive.

Still missing, in priority order:

1. **Real benchmark sets.**
   - Fetch a family-labelled subset of SAT Competition 2025/2026 instances from GBD into a dev set.
   - Build a separate held-out set, split by family, that agents do not tune on.
   - Record hashes in a manifest.
2. **Incremental benchmarks and API.**
   - An IPASIR C ABI.
   - Incremental fuzzing against fresh solves at larger scale.
   - Eventually, recorded query traces from a concolic engine (e.g. KLEE/SymCC via an IPASIR shim) as the realistic workload.
3. **Profiling setup.** `perf stat`/`perf record` recipes for propagation counters (cache/TLB misses, IPC), and a deterministic "ticks" counter in the solver so work can be compared independently of timing noise.

## 3. CPU track

**C1. Baseline completeness (next).** Ordered by expected impact per effort, per the literature:
- rephasing with target/best phases plus stable/focused mode switching (Cai et al. JAIR 2022; Kissat practice);
- a simplification framework: a reconstruction stack plus proof logging for subsumption, BVE and equivalent-literal substitution, then vivification;
- failed-literal probing;
- chronological backtracking only later, with its revised invariants (Möhle & Biere 2019).

Each item gets its own `configs()` stress entry in the differential tests and a dev-suite sweep.

**C2. Data layout and memory (good agent work, measurable).** Experiments:
- inline binary watches (already present) and ternary special-casing;
- clause-arena layout: headers, literal packing, and reordering clauses by first use or by community;
- prefetching in watch-list traversal;
- THP via `madvise` on the arena and watch storage. Fichte et al. measured ≈19% for Glucose; check whether it holds for a Rust allocator setup;
- variable renumbering by community structure (Ansótegui et al.).

Hypothesis: 10–30% on propagation-bound industrial instances. Use perf counters to attribute the effect. Hold the solver's decisions fixed (same search path) when comparing layouts, so measurements isolate memory effects. Zhang & Malik used this "same search path" methodology.

**C3. Structure-aware reasoning (research).**
- Symmetry: first reproduce the satsuma + kissat effect with the external tool on symmetric families. Then study proof-producing symmetry handling. Static breaking needs dominance/PR proofs: VeriPB and dpr-trim are accepted checkers as of 2026.
- XOR/Gauss–Jordan for parity families. Our Tseitin generator is a ready-made hard family.
- Factoring learned clauses / extended resolution (SAT 2026), one carefully specified rule at a time.

**C4. SDCL/PR.** This is the user-suggested "top pick" for agents. It is theoretically the most exciting, and practically hard: pruning checks are SAT calls on reducts.
- Start with pigeonhole/mutilated-chessboard-style families. Check the PR proofs with dpr-trim.
- Measure what fraction of time goes into reduct checks.
- Batching the reduct checks with the GPU propagation primitive is a speculative link to the GPU track [INFERENCE].

## 4. GPU track

**G1. The primitive: batched exact clause evaluation and propagation** (Experiment A of the guidance).
- Data layout: shared CSR occurrence lists of the formula, plus per-candidate assignment bitsets and per-clause counters, packed as in GPAP.
- Operations:
  - evaluate B full assignments (unsat-clause counts and break/make scores);
  - propagate B partial assignments to a fixpoint or a conflict.
- Validation: every GPU conclusion is rechecked on the CPU. Failed literals and binary implications are rechecked by RUP before import.
- Memory model: ≈ 4·m_nonbinary·B + B·(n/4 + 4n) bytes plus the formula. Size B from the 8 GB budget and from measured useful throughput, not from what fits.
- Baselines:
  - CPU watched-literal propagation of the same B assumption sets, on 1 and on k threads;
  - GPAP's OpenCL backend through its C ABI, as an external reference implementation.
- Continue if GPU throughput beats CPU k-thread throughput at equal host cores **and** the end-to-end effect is positive. Measure it as the downstream solve-time effect of the mined clauses, with mining time included, under the same total time budget.

**G2. Local search on the GPU as a phase adviser** (Experiments B/C).
- First implement bounded CPU local search (probSAT-style) and rephasing in our CDCL; it is the control.
- Then compare GPU discrete local search against GPU continuous search, using the product formulation in FP32. The cardinality DP from the guidance is a later variant. Use the same assignment-evaluation kernels.
- Interface: asynchronous; the GPU returns best assignments, the CDCL imports them as phases (never as facts) and verifies any full model.
- Controls: random phases, the CPU local search with the same wall-clock, and the same helper attached to kissat (by passing phases) so a weak host doesn't inflate the result.
- Expected: helps on satisfiable random/crafted families and does nothing for UNSAT. That is fine, provided we report it that way.

**G3. Later:** clause-sharing screening in the style of GpuShareSat (needs a CPU portfolio first), and GPU inprocessing in the style of ParaFROST (a heavy engineering investment; only if C1 shows simplification dominates on our workloads).

## 5. Toward concolic execution and SMT

The order from the earlier discussion still looks right:
1. Incremental SAT done properly: IPASIR semantics, assumption-aware simplification, query traces.
2. Bit-vector SMT via bit-blasting on top, where SAT speed transfers directly.
3. MaxSAT / PB / model counting when a concrete need appears.

IPASIR-UP-style external propagators are the route to theory reasoning without becoming a full SMT solver.

There is a GPU synergy specific to concolic execution [INFERENCE]: engines issue many sibling queries $F \wedge \neg b_i$ and keep caches of earlier models, as KLEE's counterexample cache does. G1's kernel can evaluate every cached model against every new query, and propagate every sibling query, in one batch. Queries refuted by propagation, or satisfied by an old model, never reach CDCL. This is exactly the workload where a batched exact GPU primitive could pay, and it needs no claims about general SAT.

## 6. Not recommended now

- **Full CDCL on the GPU.** Conflict analysis and learning are sequential and data-dependent. Prior GPU CDCL work compares against weak CPU propagators.
- **LLM evolution of Kissat heuristics.** Crowded, compute-heavy, and prone to overfitting the instance database. If we evolve anything, evolve our own policies (restart, phase, inprocessing schedule) and validate on held-out families.
- **Continuous solvers as complete solvers,** and any "GPU speedup" measured against single-threaded baselines while using many CPU threads.

## 7. GPU tooling choice

| Option | For | Against |
|---|---|---|
| **HIP C++ kernels + thin C ABI, called from Rust** (recommended start) | Installed (HIP 7.2), mature; integer atomics and wave intrinsics; rocprof/rocgdb; offline compile with hipcc or runtime HIPRTC | C++ kernels in a Rust project; ROCm-only |
| AMD Loom (`hrx-loom`) | Used successfully here before (SigLIP BF16, `loom_test/REPORT.md`): fixtures (`check.case`), benchmark reports, ISA metadata | Technology preview; MLIR-like IR rather than a high-level language; our kernels are integer/atomic/irregular, unlike the dense matrix work it was proven on; Rust integration (hrx-rs) untested here |
| CubeCL (Rust kernels → HIP or Vulkan) | Kernels written in Rust; one source for HIP and Vulkan (used in `Rust/ROCm_test`) | Weak results on some non-matmul paths in that assessment; atomics/irregular-access maturity unverified for our use |
| OpenCL via GPAP | An existing, exact, batched propagation engine with a C ABI | External code; sampling unsupported on OpenCL; validate on gfx1201 first |
| wgpu/WGSL (Vulkan) | Portable to any consumer GPU | No 64-bit atomics guarantee; less tooling |

Proposal: write G1's two kernels (batched evaluation, batched propagation with atomics) in HIP first. Put them behind a `gpu` cargo feature in a `sat-gpu` crate that selects the device by PCI bus ID. Port the evaluation kernel to Loom and CubeCL only as a measured comparison. Use one GPU for development, keep the other free for timing runs, and record which is which.

## 8. Next milestones (revised 2026-11-22)

1. Merge the remaining opt-in features after review. Choose defaults from seeded `dev` A/Bs: vivification without forced restarts, saved-position watches, probing and substitution, BVE.
2. Safe-Rust hot-path pass (bounds checks, release profile), trajectory-preserving.
3. Sweeping v2: a kitten-style mini solver and a persistent re-sweep queue; then gate extraction and congruence closure.
4. IPASIR C ABI and incremental fuzzing at scale.
5. `sat-gpu` crate, starting with bit-parallel gate simulation for equivalence candidates, measured against CPU simulation at the same thread count.

Each milestone ends with an experiment note and a reviewed commit.
