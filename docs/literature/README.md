# Literature report: entry point

The archive holds 72 papers, listed with sha256 in `papers/manifest.tsv` and downloaded by `scripts/fetch-papers.sh`; the PDFs are gitignored. There are also per-paper notes in `papers/notes/` and BibTeX in `papers/bib/`. Two area reports carry the full index tables, theme syntheses and claim checks:

- [`cpu.md`](cpu.md) covers CDCL foundations, simplification and structure, SDCL/PR, proofs, proof complexity, memory locality, incrementality and parallelism, and the 2025/2026 competition results.
- [`gpu.md`](gpu.md) covers continuous/Fourier search, GPU hybrids, local search with CDCL, learned guidance, LLM-evolved solvers, and what a single 8 GB RDNA4 budget implies.

This page is the synthesis: what the evidence says, what it means for this project, and which external claims turned out to be wrong. Reading order for a new agent: this page, then [`../research-directions.md`](../research-directions.md), then the notes for whatever you are about to implement.

## What the evidence says

### 1. Modern CDCL performance comes from structure and simplification as much as from search heuristics

- CaDiCaL 3.0 (SAT 2026) ported Kissat's clausal congruence closure, equivalence sweeping and BVA into an incremental solver. It adds incremental proofs (LIDRUPE), and it schedules search modes and simplification by deterministic "ticks" (≈ cache-line accesses) instead of conflict counts. On 400 SC2025 instances it improves over 2.0 but remains slightly behind the selected Kissat variants.
- **The SAT Competition 2026 main track was won by symmetry breaking.** satsuma-iter+kissat won the main track (276 solved vs 255) and the UNSAT track (149 vs 121). Satsuma is a static symmetry-breaking preprocessor (Anders et al., SAT 2024). Source: official slides, pp. 15 and 18.
- SBVA (2023), clausal congruence closure (2024) and learned-clause factoring (SAT 2026) all change the *representation* the search works on. Factoring helps hard combinatorial families, but its no-regression claim is only partially verified: easier pigeonhole instances regress.

### 2. Heuristic evolution by LLMs is real, effective, and already crowded

- AESAT (IJCAI 2026) evolves heuristic functions. Its AE-Kissat-MAB **won the 2025 main and SAT tracks**. It produces one function per 30–40 h of search.
- SATLUTION (NVIDIA, 2025) evolves whole solver repositories, using 800 CPU nodes for evaluation. On the authors' own rerun, its solvers beat the 2025 gold and silver entries.
  - One premise we were given is wrong: the 2025 gold was *not* human-written, since AESAT produced it.
  - The SATLUTION results come from post-competition experiments, not official entries.
- In 2026, "Lymphosat" took the SAT track of the AI-generated category. It consists of over 100 family-specific LLM-generated solvers, mostly specialised preprocessing. The organisers explicitly raise memorisation of the instance database versus generalisation.
- Implication: per-family specialisation and heuristic evolution are being pursued by groups with far more compute. Our comparative advantage is elsewhere. Any evolution we do must use held-out families.

### 3. GPU SAT: no resource-matched win over CPU CDCL on general instances yet

- Headline GPU results come with heavy CPU budgets or narrowed tasks:
  - GaloisSAT reports 8.41× (SAT) and 1.29× (UNSAT) PAR-2 ratios. It uses two A100s plus 100–128 CPU threads against single-threaded baselines, and SAT and UNSAT are pre-classified and run as separate procedures.
  - TurboSAT reports "up to 258×" on a selected instance, using a GB200 and 100–141 CPU threads against sequential CaDiCaL. It is SAT-only.
  - FastFourierSAT's 100×+ figure is gradient-evaluation speed against earlier *CPU prototypes*, not against Kissat. It ran on an A100 with FP64 for cardinality.
- **Exact batched GPU propagation (GPAP, 2026) is the most solid GPU result,** but it is for *sampling* throughput. Its OpenCL backend exposes batched assumption checks, probing and entailed-clause mining through a C ABI. That backend is the realistic path to an RX 9070 XT.
- Numerical caveats are real:
  - AFSAT finds FP64 catastrophic cancellation in DFT evaluation for aligned constraints of length ≥ 48. Throughput peaks and then falls as batch size grows.
  - The CLS study's "promising" random 3-SAT result fixes 15–20% of variables from a *known solution*. Continuous search alone solved none of those instances.
- GpuShareSat keeps CDCL on the CPU and uses GPU bitwise screening to share clauses. ParaFROST does GPU inprocessing with proofs and model reconstruction. Both are sound architectures, but both are engineering-heavy.

### 4. Local search helps CDCL through phases, not as a solver

- Target phases and rephasing driven by bounded local search (Cai, Zhang, Fleury, Biere, JAIR 2022) are established and standard in Kissat. This is the safe interface for any GPU search helper: it suggests phases, and CDCL stays in charge of completeness.
- probSAT is the mandatory discrete baseline for any continuous or GPU local search.
- NeuroCore's random-refocusing ablation matched its learned guidance on SATCOMP-2018. Random guidance is therefore a mandatory control for any "learned guidance" claim.

### 5. Theory: where CDCL is provably weak

- CDCL with restarts can simulate resolution under specific models (Atserias–Fichte–Thurley; Buss–Nordström chapter). This does *not* mean that every practical gap is heuristic. Proof size, search and runtime are separate questions.
- Pigeonhole, Tseitin/parity and similar families are exponentially hard for resolution. They need stronger reasoning: symmetry, PR/SDCL, Gauss–Jordan, or extended resolution.
- SDCL gives short PR proofs for pigeonhole without new variables. Its pruning checks are expensive, and recent work (Oliveras et al. 2023/2025) uses MaxSAT to learn shorter PR clauses. Checking needs PR-capable tools (dpr-trim). The 2026 competition lists GRAT, DPR-trim, VeriPB and SR as available checkers.

### 6. Hardware locality matters, and the gains are workload-specific

- Watched literals reduce memory traffic as well as work (Zhang & Malik 2003).
- Transparent huge pages cut runtime by 18.7% on commonly solved instances for Glucose (Fichte et al. 2020). On sampled MiniSat/Glucose runs, about 90% of TLB misses came from propagation.
- The often-quoted "23% from slab allocation + 12% prefetching" (Hölldobler et al. 2010) is **unverifiable**: the paper is unobtainable and its abstract lacks those numbers.

## Claims we were given, as checked

| Claim | Verdict |
|---|---|
| FastFourierSAT 100×+ is vs CPU prototypes, not Kissat; A100; FP64 for cardinality | Verified |
| AFSAT: batch throughput non-monotone; FP64 DFT cancellation near length 50; best-of-warm-runs reporting | Verified (≥ 48) |
| CLS study fixes 15–20% of variables from a known solution | Verified |
| GPAP improves sampling, not SAT/UNSAT; OpenCL supports checks/probing/mining but not sampling | Verified |
| GaloisSAT 8.41×/1.29×, pre-classified, 100/128 threads, 2× A100 | Verified; "2025 winner ≈ 2× 2006 winner" is the authors' benchmark-specific claim |
| SATLUTION beat human-written 2025 winners | **Wrong**: the 2025 gold was AESAT's LLM-evolved solver; the SATLUTION result is a post-hoc rerun |
| AE-Kissat-MAB won the 2025 main track | Verified |
| Slab allocator 23% + prefetch 12% (2010) | Partially. §5.1: 23% average runtime reduction for "cache clause" + slab vs basic riss. The 12% is a *separate* prefetching result, not additional on top. The best combination used 39.7% of baseline cycles. Setup: riss, 40 SC2009 industrial instances, Opteron 285 (2010-era) |
| Huge pages "nearly free" speedup | Partially: real (≈19% on Glucose), but system- and workload-dependent |
| CDCL simulates resolution, "so the gap is heuristics" | Partially: the theorem holds for the CLR model (asserting learning, suitable restarts, nondeterministic decisions; Pipatsrisawat & Darwiche 2011 §§5–6). The inference that the practical gap is only heuristics does not follow |
| CaDiCaL 3.0 features, Factoring no-regression, Backtrackable Inprocessing 1.5× | Verified / partially / partially (1.48× is a ratio of *additional* BMC bounds) |

## Missing papers

None. The user supplied the five papers that could not be downloaded automatically (manifest source `manual`).

Also worth adding later, not yet archived: Kissat-MAB (Cherif, Habet, Terrioux); the satsuma-iter and Lymphosat system descriptions once the SC2026 proceedings appear; the IDRUP/LIDRUP incremental-proof formats; and Gauss–Jordan in CryptoMiniSat 5 (Soos, Gocht, Meel, CAV 2020).
