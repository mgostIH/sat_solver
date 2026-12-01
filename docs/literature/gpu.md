# GPU, local search, and learned SAT guidance

The PDF marker refers to an archived paper in `papers/`; core notes are in `papers/notes/`. Claims are authors' results, not universal performance guarantees. [unverified] indicates portions not read or experimentally checked; [INFERENCE] marks our own extrapolation. The CPU solver remains responsible for completeness, model validation and proofs.

## Index

| Slug | Title | Venue/year | Tier | PDF | Tags and background summary |
|---|---|---|---|---|---|
| 2020-kyrillidis-fouriersat | Solving Hybrid Boolean Constraints in Continuous Space via Multilinear Fourier Expansions | AAAI 2020; AI journal 2021 archived | core | ✓ | Walsh, PB, continuous |
| 2021-kyrillidis-gradsat | On Continuous Local BDD-Based Search for Hybrid SAT Solving | AAAI 2021 | core | ✓ | BDD, gradient, PB |
| 2025-cen-fastfouriersat | Massively Parallel Continuous Local Search for Hybrid SAT Solving on GPUs | AAAI 2025 | core | ✓ | GPU, Fourier, numerical precision |
| 2026-christopher-afsat | Accelerated Fourier SAT | arXiv 2026 | core | ✓ | PB, batching, FP64 |
| 2026-christopher-cls | A Study of Parallel Continuous Local Search | arXiv 2026 | core | ✓ | redundancy, partial assignments |
| 2026-nadel-gpap | SAT Sampling at Scale via GPU-based Boolean Constraint Propagation | arXiv 2026 | core | ✓ | sampling, BCP, probing |
| 2026-kim-galoissat | GaloisSAT: Differentiable Boolean Satisfiability Solving via Finite Field Algebra | arXiv 2026 | core | ✓ | GPU guidance, CDCL, cubes |
| 2025-dai-turbosat | TurboSAT: Gradient-Guided Boolean Satisfiability Accelerated on GPU-CPU Hybrid System | arXiv 2025 | core | ✓ | GPU, differentiable, CDCL |
| 2021-prevot-gpusharesat | Leveraging GPUs for Effective Clause Sharing in Parallel SAT Solving | SAT 2021 | core | ✓ | portfolio, bitsets, sharing |
| 2024-osama-parafrost | Certified SAT Solving with GPU Accelerated Inprocessing | FMSD 2024, online 2023 | core | ✓ | GPU, BVE, proof, reconstruction |
| 2025-liu-simulation-sweeping | Simulation-based Parallel Sweeping: A New Perspective on Combinational Equivalence Checking | DAC 2025 | background | ✓ | GPU exhaustive simulation over common cuts of AIG node pairs; 48 GB GPU, circuits of 10^7 nodes; cut-selection ideas transfer to a CPU pass |
| 2026-sun-heterogeneous-cec | Heterogeneous Synergy: Fusing SAT Solvers and GPU Simulation for CEC | ICCAD 2026 | background | ✓ | cut simulation first, SAT only for pairs without a usable cut, rising conflict limits; 16 threads plus an 80 GB GPU against one-thread baselines |
| 2015-dalpalu-cudasat | CUD@SAT: SAT Solving on GPUs | JETAI 2015 (author draft) | background | ✓ (supplied by the user) | GPU BCP. About 15× against the authors' sequential scan-based CPU prototype on a replicated-clause stress test (§5.1, Table 1); not compared with watched-literal propagation. |
| 2012-balint-probsat | Choosing Probability Distributions for Stochastic Local Search and the Role of Make versus Break | SAT 2012 | core | ✓ | SLS, break counts |
| 2022-cai-deepcooperation | Deep Cooperation of CDCL and Local Search for SAT | IJCAI 2022 extended abstract of SAT 2021 | core | ✓ | phases, conflict frequency |
| 2022-cai-targetphases | Better Decision Heuristics in CDCL through Local Search and Target Phases | JAIR 2022 | core | ✓ | phases, CDCL, SLS |
| 2015-cai-ccanr | CCAnr: A Configuration Checking Based Local Search Solver for Non-random Satisfiability | SAT 2015 | core | ✓ (supplied by the user) | SLS for structured instances; integrated with Glucose and Maple in Cai–Zhang. See the core note. |
| 2019-selsam-neurosat | Learning a SAT Solver from Single-Bit Supervision | ICLR 2019 | background | ✓ | GNN classification and model extraction; NeuroCore §1 contrasts toy-problem end-to-end prediction with solver guidance. |
| 2019-selsam-neurocore | Guiding High-Performance SAT Solvers with Unsat-Core Predictions | SAT 2019 | core | ✓ | GNN, branching, random control |
| 2023-guo-survey | Machine Learning Methods in Solving the Boolean Satisfiability Problem | Machine Intelligence Research 2023 | background | ✓ | Survey of ML methods for SAT. [unverified] Full survey not read. |
| 2025-yu-satlution | Autonomous Code Evolution Meets NP-Completeness | arXiv 2025 | core | ✓ | LLM, repository evolution, correctness gates |
| 2026-luo-aesat | Bridging LLMs and SAT Solving: Automated Evolution of High-Performance Heuristics | IJCAI 2026 | core | ✓ | LLM, evolution, MAB |
| 2024-sun-autosat | AutoSAT: Automatically Optimize SAT Solvers via Large Language Models | arXiv 2024 | background | ✓ | LLM generates heuristic variants for existing solvers using hill climbing or evolutionary search; authors report improvements on several distributions (abstract). |

Kissat's local search is inspired by probSAT and YalSAT, per Cai et al. JAIR §2.4; it is not a separate paper entry here. Kissat-MAB is relevant as the base of AESAT (§4) but its standalone paper was not read [unverified].

## Synthesis

### Continuous and discrete search

Walsh extensions and BDDs make structured constraints differentiable; their optimizers are incomplete even when the mathematical objective exactly encodes satisfying vertices. FastFourierSAT uses parallel transforms, GradSAT uses BDD message passing, and AFSAT identifies severe numerical and batch-size constraints. The CLS study's native PB advantage is partly representation-dependent. Gradient interactions can harm a redundant encoding, but the observed example does not prove redundancy always hurts. Discrete probSAT is an essential baseline, not merely a historical curiosity.

### Bounded GPU assistance

GPAP is exact BCP across independent assignments, trading watched-literal locality for compact per-job counters and GPU throughput. Its measured workload is *sampling*, not complete SAT solving. ParaFROST changes the logical database and must reconstruct models and emit proofs. GpuShareSat ranks already implied learned clauses; its 2021 paper and 2020 arXiv preprint report different experiments. TurboSAT and GaloisSAT generate search hints, not standalone proofs. Their strong results are resource- and setup-sensitive: fixed equal host and device budgets and unknown input status are vital controls.

### Local search, ML, and code evolution

Target phases and bounded local-search rephasing are established mechanisms for safely influencing CDCL decisions; conflict-frequency guidance may help but costs time. NeuroCore's corrected random-refocusing ablation matches learned refocusing on SATCOMP-2018, making random guidance a mandatory control. SATLUTION evolves repositories while AESAT evolves individual heuristic functions: both report impressive results under their own evaluation, but neither testing nor benchmark leadership proves general correctness or generalization. AESAT itself generated the 2025 gold solver, contrary to describing every 2025 winner as human-written.

### Open questions

[INFERENCE] Under-explored for this project are whether search-derived, non-oracle partial assignments help GPU completion; whether GPU-probed clauses repay CPU validation and transfer; and whether numerical representation beats discrete local search on real concolic query families. Evaluate original-formula model validity, RUP/proofs, held-out families and full wall-clock cost. Batch sizing should optimize useful throughput rather than VRAM occupancy.

## Claim verification

| # | Verdict | Evidence |
|---|---|---|
| 1 | Verified | FastFourierSAT abstract/§3–4: 100+× is gradient evaluation against FourierSAT/GradSAT CPU prototypes, not Kissat; A100 40 GB, cardinality path FP64. |
| 2 | Verified | AFSAT full manuscript §§3.5, 4.1–4.2: FP64 cancellation for aligned length ≥48; batch throughput peaks then falls; best of several runs after caches/compilation warm. Only the DFT route is implicated. |
| 3 | Verified, limited scope | CLS manuscript §§3.1–3.2: redundant EO encoding inhibits the example, no tested hard random 3-SAT instance solved by CLS alone; 15–20% fixed from a known solution. Figure and text differ slightly on size range. |
| 4 | Verified | GPAP abstract and §4: shared formula, independent partial assignments; §6 sampling. Repository [OpenCL docs](https://github.com/yogevshalmon/gpap/blob/main/docs/OPENCL.md) list checks/probes/mining and C ABI, explicitly refuse sampling/device pointer API. |
| 5 | Partially verified | GaloisSAT abstract, §§2.3/3 and Table 3: PAR-2 8.41×/1.29×, separate pre-classified SAT/UNSAT experiments, 100/128 CPU threads, single-thread backbones and two A100s. The ~2× 2025/2006 comparison is the authors' benchmark-specific claim, not a generally established historical fact. |
| 6 | Verified | TurboSAT abstract and §§III–IV: differentiable parallel GPU exploration and CDCL CPU refinement. |
| 7 | Verified | GpuShareSat SAT 2021 §§4–5: bit-vector/group screening for prior unit/conflict triggers and worker-specific import. |
| 8 | Partially verified | SATLUTION abstract, §2 and Table 1: repository scale and 2024 seeds; authors' 2025 rerun beats gold/silver. However AESAT §5 identifies the 2025 gold as LLM-evolved, so 'human-written 2025 winners' is wrong. Results are post-competition experiments, not official entrants. |
| 9 | Verified | AESAT abstract and §5: evolves heuristic functions; identifies AE-Kissat-MAB as 2025 main and SAT track winner. |

## What a single consumer AMD GPU (16 GB card, 8 GB budget, RDNA4, FP64 rate low) changes

- **GPAP:** integer atomics rather than FP64; budget approximately `4 B m_nonbinary + B(2n/8 + 4n)` bytes plus shared formula, output buffers and runtime (§4.2). OpenCL allocation limits and device compilation matter; cap `GPAP_VRAM_BUDGET_MIB` and test the actual driver. No full OpenCL sampling.
- **FourierSAT/GradSAT/FastFourierSAT/AFSAT:** floating-point accuracy is algorithm-dependent. FastFourierSAT cardinality uses FP64; AFSAT shows FP64 alone is not enough for some length ~50 DFTs. RDNA4's low FP64 rate makes direct FP32 CNF products or a stable cardinality DP attractive [INFERENCE], but compare against exact values; do not claim FP32 is generally sufficient. B batched candidates cost O(Bn) for each optimizer state, and DFT/evaluation temporaries and O(k²) matrices add to this; avoid materializing O(B·occurrences) intermediates.
- **CLS study:** shares AFSAT's batch and precision constraints. Sweep runtime per useful descent, not maximum fitting batch; oracle prefixes are diagnostics only.
- **TurboSAT:** sparse formula matrix plus O(Bn) assignment/optimizer state and potentially O(Bm) result/gradient buffers; smooth arithmetic may use FP32 [INFERENCE, precision requirement unverified]. Compare streamed sparse evaluation to materialization and include transfer cost.
- **GaloisSAT:** logits alone have shape B×n-transformed×2; straight-through/autodiff intermediates and Tseitin-expanded clauses add memory. FP32 plausibility is [INFERENCE]; validate rounded models, shrink B and compare one GPU with CPU-only equal-core baselines.
- **GpuShareSat:** integer bitsets and clauses require no FP64; memory scales with learned clause literals and packed snapshots, potentially millions of retained clauses. A bounded queue/drop policy affects usefulness but not soundness if imports are valid.
- **ParaFROST:** integer clause/occurrence arrays, resolvents, GC scratch and proof buffers compete for 8 GB; BVE can expand memory. No FP64 need; offload only bounded independent work with proof/reconstruction support.
- **NeuroCore:** learned embeddings scale as O(d(n+m)) plus sparse incidence and inference workspace; inference may use FP32 [unverified]. A 10-million-cell cutoff in the original is not an 8 GB portability guarantee.

For example, four FP32 B×n arrays at B=128, n=1,000,000 already occupy 2.048 GB decimal before formulas or temporary buffers. The 16 GB physical card is not a license to exceed the 8 GB budget; no RX 9070 XT speedup has been measured here.

## Repository snapshots

Observed HEAD via `git ls-remote` (not cloned): [FastFourierSAT](https://github.com/seeder-research/FastFourierSAT) `dd1e894c56c0407190e0f01378ba7d7ed5cd3b12`; [AFSAT](https://github.com/cjchristopher/accelerated-fourier-sat) `405b96d9aa55ec119124dce3ccdae569185a632e`; [GPAP](https://github.com/yogevshalmon/gpap) `e61738731445a874e8b460c9009cd459849d1cde`; [GpuShareSat](https://github.com/nicolasprevot/GpuShareSat) `24062c52162693237a5f12f9cf8a2dd298a23f8c`; [ParaFROST](https://github.com/muhos/ParaFROST) `553817f693fba75fb459c754d5717c12bfeedf7f`; [probSAT](https://github.com/adrianopolus/probSAT) `d5e1d4c80fdcc89ff5db3b5e4afebd303bf78fa6`; [NeuroCore](https://github.com/dselsam/neurocore-public) `b9f9040827544483049f31dada95ab8722955f8b`; [AESAT](https://github.com/FSQH-dh/AESAT) `6c9fa385dc59ab3775388eea44ace878c2aefe88`.

## Download failures

- `2015-cai-ccanr`: the [Springer PDF](https://link.springer.com/content/pdf/10.1007/978-3-319-24318-4_1.pdf) returned HTML; the user later supplied the paper (manifest source `manual`).
- `2015-dalpalu-cudasat`: the [publisher PDF](https://www.tandfonline.com/doi/pdf/10.1080/0952813X.2014.954274) returned HTTP 403. The user supplied the author draft later (manifest source `manual`).

The initially supplied Freiburg URLs for target phases and ParaFROST timed out, but the same papers were retrieved from JAIR and Eindhoven's open institutional repository respectively.
