# CPU SAT literature

PDFs reside in `papers/`, detailed core notes in `papers/notes/`, and citations in `papers/bib/cpu.bib`. ✓ denotes a verified PDF; ✗ denotes a documented failure. Published proceedings year can differ from the conference year.

## Index

| slug | title | venue/year | tier | PDF | tags |
|---|---|---|---|---|---|
| 2003-een-minisat | An Extensible SAT-solver | SAT 2003 (LNCS 2919, 2004) | core | ✓ | CDCL, incrementality, watched literals |
| 2009-audemard-glucose | Predicting Learnt Clauses Quality in Modern SAT Solvers | IJCAI 2009 | core | ✓ | LBD, learned clauses, Glucose |
| 2021-fleury-shrinking | Efficient All-UIP Learned Clause Minimization | SAT 2021, extended TR | core | ✓ | CDCL, all-UIP, shrinking, minimization |
| 2016-oh-dissertation | Improving SAT Solvers by Exploiting Empirical Characteristics of CDCL | NYU dissertation 2016 | core | ✓ | LBD, core clauses, retention |
| 2001-moskewicz-chaff | Chaff: Engineering an Efficient SAT Solver | DAC 2001 | background | ✓ | watched literals, VSIDS, BCP |
| 1999-marques-silva-grasp | GRASP: A Search Algorithm for Propositional Satisfiability | IEEE Transactions on Computers 48(5), 1999 | background | ✓ | conflict analysis, learning, backjumping |
| 2016-liang-lrb | Learning Rate Based Branching Heuristic for SAT Solvers | SAT 2016 | background | ✓ | LRB, branching, learning rate |
| 2015-biere-vmtf | Evaluating CDCL Variable Scoring Schemes | SAT 2015 | background | ✓ | VMTF, EVSIDS, branching |
| 2018-nadel-chronological | Chronological Backtracking | SAT 2018 | background | ✓ | chronological backtracking, CDCL |
| 2019-mohle-backing | Backing Backtracking | SAT 2019 | background | ✓ | chronological backtracking, invariants, correctness |
| 2020-li-vivification | Clause Vivification by Unit Propagation in CDCL SAT Solvers | Artificial Intelligence 279, 2020 | background | ✓ | inprocessing, vivification, propagation |
| 2017-luo-vivification | An Effective Learnt Clause Minimization Approach for CDCL SAT Solvers | IJCAI 2017 | background | ✓ | learned clauses, inprocessing, vivification |
| 2005-een-biere-satelite | Effective Preprocessing in SAT through Variable and Clause Elimination | SAT 2005 | core | ✓ | BVE, subsumption, reconstruction |
| 2011-heule-binary | Efficient CNF Simplification based on Binary Implication Graphs | SAT 2011 | core | ✓ | binary implications, probing, equivalent literals |
| 2012-jarvisalo-inprocessing | Inprocessing Rules | IJCAR 2012 | core | ✓ | inprocessing, RAT, reconstruction |
| 2023-haberlandt-sbva | Effective Auxiliary Variables via Structured Reencoding | SAT 2023 | core | ✓ | SBVA, reencoding |
| 2024-biere-congruence | Clausal Congruence Closure | SAT 2024 | core | ✓ | gates, congruence, proofs |
| 2024-biere-sweeping | Clausal Equivalence Sweeping | FMCAD 2024 | core | ✓ | sweeping, kitten, environments; the algorithm behind `--sweep` |
| 2007-een-cut-sweeping | Cut Sweeping | Cadence TR 2007 | core | ✓ | cuts, truth tables, hashing; [census](../experiments/2026-11-25-cut-sweep-census.md) |
| 2026-rigi-luperti-parallel-sweeping | Parallel SAT Sweeping on CNFs | FMCAD 2026 | background | ✓ | distributed sweeping; miters need environment depth 7 to 9 |
| 2012-manthey-bva | Automated Reencoding of Boolean Formulas | HVC 2012, proceedings 2013 | background | ✓ | BVA, reencoding |
| 2014-biere-cardinality | Detecting Cardinality Constraints in CNF | SAT 2014 | background | ✓ | cardinality, extraction |
| 2012-han-jiang-gaussian | When Boolean Satisfiability Meets Gaussian Elimination in a Simplex Way | CAV 2012 | background | ✓ | XOR, Gauss–Jordan |
| 2016-devriendt-breakid | Improved Static Symmetry Breaking for SAT | SAT 2016 | background | ✓ | symmetry, BreakID |
| 2019-ansotegui-community | Community Structure in Industrial SAT Instances | JAIR 66, 2019 | background | ✓ | communities, modularity |
| 2009-soos-cryptographic | Extending SAT Solvers to Cryptographic Problems | SAT 2009 | background | ✓ | XOR, Gaussian elimination, cryptography |
| 2012-ansotegui-community | The Community Structure of SAT Formulas | SAT 2012 | background | ✓ | community, modularity |
| 2017-heule-pruning | PRuning Through Satisfaction | HVC 2017 | core | ✓ | SDCL, PR |
| 2019-heule-encoding | Encoding Redundancy for Satisfaction-Driven Clause Learning | TACAS 2019 | core | ✓ | SDCL, SPR |
| 2014-wetzler-drat-trim | DRAT-trim | SAT 2014 | core | ✓ | DRAT, checking |
| 2021-buss-proof-complexity | Proof Complexity and SAT Solving | Handbook of Satisfiability 2021 | core | ✓ | proof complexity |
| 2025-oliveras-improving-sdcl | Improving and Understanding the Power of SDCL | JAIR 2025 | core | ✓ | SDCL, MaxSAT |
| 2023-oliveras-shorter-sdcl | Learning Shorter Redundant Clauses in SDCL Using MaxSAT | SAT 2023 | core | ✓ | SDCL, MaxSAT |
| 2017-cruz-filipe-lrat | Efficient Certified RAT Verification | CADE 2017 | background | ✓ | LRAT |
| 2021-baek-frat | A Flexible Proof Format for SAT Solver-Elaborator Communication | TACAS 2021 | background | ✓ | FRAT, LRAT |
| 2022-baek-frat | A Flexible Proof Format for SAT Solver-Elaborator Communication | LMCS 2022 | background | ✓ | FRAT |
| 2023-pollitt-lrat | Faster LRAT Checking Than Solving with CaDiCaL | SAT 2023 | background | ✓ | LRAT |
| 2011-atserias-clause-learning | Clause-Learning Algorithms with Many Restarts and Bounded-Width Resolution | JAIR 2011 | background | ✓ | CDCL, resolution |
| 2011-pipatsrisawat-resolution | On the Power of Clause-Learning SAT Solvers as Resolution Engines | Artificial Intelligence 2011 | background | ✓ (supplied by the user) | CDCL, resolution |
| 2003-zhang-cache | Cache Performance of SAT Solvers | SAT 2003 | core | ✓ | BCP, cache, watched literals |
| 2010-holldobler-resource | Improving Resource-Unaware SAT Solvers | LPAR 2010 | core | ✓ (supplied by the user) | cache, profiling, clause layout |
| 2010-manthey-resource-usage | Towards Improving the Resource Usage of SAT Solvers | POS 2010 | background | ✓ | cache, prefetch, watch lists |
| 2020-fichte-huge-pages | Towards Faster Reasoners By Using Transparent Huge Pages | CP 2020 | core | ✓ | TLB, huge pages, propagation |
| 2009-chu-cache | Cache Conscious Data Structures for Boolean Satisfiability Solvers | JSAT 2009 | core | ✓ (supplied by the user) | cache, clause packing |
| 2023-fazekas-ipasir-up | IPASIR-UP: User Propagators for CDCL | SAT 2023 | core | ✓ | incremental, callbacks |
| 2019-fazekas-inprocessing | Incremental Inprocessing in SAT Solving | SAT 2019 | background | ✓ | incrementality, restoration |
| 2016-balyo-satrace | SAT Race 2015 | Artificial Intelligence 2016 | background | ✓ | IPASIR, competition |
| 2011-heule-cube | Cube and Conquer: Guiding CDCL SAT Solvers by Lookaheads | HVC 2011 | background | ✓ | parallel, decomposition |
| 2024-schreiber-mallobsat | MallobSat: Scalable SAT Solving by Clause Sharing | JAIR 2024 | background | ✓ | parallel, distributed |
| 2025-codel-satcompetition | The Results of SAT Competition 2025 | SAT 2025 slides | background | ✓ | competition |
| 2026-fazekas-satcompetition | The Results of SAT Competition 2026 | SAT 2026 slides | background | ✓ | competition |
| 2026-pollitt-cadical3 | CaDiCaL 3.0 | SAT 2026 | core | ✓ | incrementality, BVA, scheduling |
| 2026-pollitt-factoring | Factoring Learned Clauses | SAT 2026 | core | ✓ | extended resolution, factoring |
| 2026-nadel-backtrackable | Backtrackable Inprocessing | SAT 2026 | core | ✓ | trail, simplification |
| 2026-jin-palsat | PALSAT: Deep Cooperation of Unit Propagation and Local Search in Incomplete SAT Solving | SAT 2026 | core | ✓ | local search, propagation |
| 2024-biere-cadical2 | CaDiCaL 2.0 | CAV 2024 | background | ✓ | incremental CDCL |
| 2024-anders-satsuma | Satsuma: Structure-Based Symmetry Breaking in SAT | SAT 2024 | background | ✓ | symmetry, row interchangeability, Johnson symmetry; base of the 2026 main-track winner (added by the integrating agent; abstract read only) |

## Synthesis by theme

### CDCL foundation


- MiniSat is an implementation-oriented, incremental CDCL foundation, not a current solver performance baseline. Its PDF font encoding defeated local text extraction; the core note explicitly distinguishes externally corroborated basics from untranscribed numerical results. Citation labels SAT 2003 event vs 2004 LNCS publication.
- Luo et al. (2017), abstract and §1: select learned clauses and use unit propagation before selected restarts, evaluated in five solver implementations on application and hard combinatorial categories of SAT competitions 2014 and 2016. This original study concerns learned clauses; the 2020 journal extension additionally examines original clauses and re-vivification.
- Glucose defines LBD as distinct decision levels in a clause, and uses low LBD to guide learned-clause retention. Its 2006 race ablation reported 70 baseline vs 82 aggressive deletion+LBD (200 instances, 1000s); full Glucose vs PicoSAT 176 vs 153 on 234 preprocessed SAT 2007 industrial instances (10000s, 1GB). Full solver comparison has confounders. See original §§3–5, Tables 3–4.
- Chaff combines an efficient BCP implementation including two watched literals and VSIDS. GRASP supplies historical conflict analysis, learning and nonchronological backtracking; neither should be interpreted as a current CPU baseline.
- Liang et al. §6: on 1975 competition application and hard combinatorial instances, MiniSat 2.2 with LBD reduction solved 1279 with LRB, 1179 VSIDS, 1235 CHB; 5000 s, 7.5GB on Xeon E5-2609. LRB updates an exponentially weighted score on unassignment based on learned-clause participation and adds reason-side and locality terms; maximizing learning quantity is not the same as proving clause quality.
- Biere–Fröhlich §§1–3: EVSIDS, carefully implemented VMTF and ACIDS performed similarly in their empirical study; VMTF moves recently conflict-involved variables to the front, and originated in Ryan's Siege. Their unrestricted implementation differs from Siege's restricted subset. Similarity on their workloads does not establish universal equivalence.
- Nadel–Ryvchin §§1–3: combining chronological and nonchronological backtracking can preserve assignments; their Maple experiment gained three solved benchmarks and Open-WBO five, within their reported sets. Their backtracking policy delays chronological choices and uses a jump-distance threshold, not an unconditional replacement; the trail can have nonmonotonic decision levels. 1800-second cutoff and Xeon 3 GHz, 32GB; do not infer general speedup.
- Möhle–Biere §§1–3 formalize/generalize the earlier method and independently implement it in CaDiCaL. Classical assumptions of ordered trail levels and full propagation at earlier levels cease to hold; their correctness argument requires the revised invariants. Treat chronological mode as a later isolated variant, not a one-line change.
- Li et al. introduction, §§4–6: vivification negates candidate literals and uses unit propagation / conflict reasoning to derive a shorter implied subclause, with selection and scheduling controlling cost. Extended approach reportedly solved 34 more of 1450 instances than Maple LCM; experiments involved application and hard combinatorial SAT competition families and multiple solver variants. Replacements must remain logically justified and compatible with proof logging; time spent on ineffective vivification can overwhelm gains.


### Formula structure and simplification

* Soos, Nohl and Castelluccia (SAT 2009, sections 3.1–3.2): native XOR clauses provide CNF explanations; Gaussian elimination over GF(2) keeps a second matrix for reasons and uses depth-limited scheduling. The authors report only 1–5% improvements from elimination on their Bivium/Trivium settings, and no overall improvement on other ciphers, despite a smaller search space; the much larger abstract headline also combines encoding and solver changes. This is not evidence of a general Gaussian-elimination speedup.
* Ansótegui, Giráldez-Cru and Levy (SAT 2012, sections 4–6): graph folding and label propagation estimate modularity for 100 SAT Race 2010 industrial instances and random controls. Reported random 3-CNF at ratio 4.25 has modularity 0.170 for 10,000 variables (table 6); family medians on industrial data are usually much higher, with grieu an exception. Their initial learned clauses can be locally concentrated, while later clauses substantially change the original partition. The graph definitions and approximate partitioning affect the result.
* BVA (Manthey et al., sections 3–5) identifies resolvent grids and trades clauses for a fresh variable, using a size bound. On SAT 2009 application instances Lingeling solved 196 with BVA versus 190 without, and 169 versus 162 on SAT 2011, 900 s including preprocessing. Pattern search can cost time; it is an old solver comparison, not a general speedup. HVC 2012 proceedings were published 2013.
* Cardinality detection (Biere et al., sections 3–5): greedy binary NAND-graph cliques recover candidate at-most-one constraints; ternary analysis handles at-most-two, while more costly unit-propagation testing can recover at-most-k. In 9×9 Sudoku, syntactic detection found 300/324, semantic found all 324; tests focus on selected encodings and academic families. Incomplete extraction does not justify deleting clauses unless the replacement plus retained clauses is proved equivalent.
* XOR (Han and Jiang, sections 3 and 5): SimpSat uses bit-packed GF(2) Gauss–Jordan rows and watched variables, with clausal explanation of XOR consequences; it finds every implication of the extracted linear subsystem for the current assignment, not all consequences of arbitrary mixed CNF/XOR. Compared to CryptoMiniSat 2.9.1 GE, the paper reports family-average 1.69× Bivium and 2.00× Trivium on selected cryptanalysis cases; CRC and 3-regular examples are also studied. Matrix maintenance and explanations have cost; these are not current baselines.
* BreakID (Devriendt et al., table 3): graph automorphism generators, compact lex leaders, row interchangeability and group-derived binary constraints; for 2014 hard-combinatorial competition, Glucose solved 164/300, BreakID 183 and BreakID with 100 s detection cap 187; application track 214 versus 209 and 211 respectively. Symmetry breaking preserves a representative solution, not all models, and overhead/auxiliary variables matter.
* Community structure (Ansótegui et al., sections 5–7): weighted variable/clause graphs and approximate Louvain modularity reveal high modularity in many competition application instances; across the 2010–2017 set of 2550, mean VIG modularity 0.785 with 3.7% memory-outs (table 4). Learned clauses often bridge communities; a preprocessor learns clauses on pairs of communities, with measured improvements on several solvers. This is correlational and benchmark/graph-representation dependent, not evidence that high modularity alone predicts runtime.



First implement complete, independently checkable incremental CDCL. Use 2.0/3.0 as external references. Subsequent controlled research branches can target gates and proof-aware factoring, then assumption-level reversible inprocessing. PALSAT suggests an incomplete helper only; independently verify its candidate models and keep UNSAT authority with complete search. Compare whole-system time and appropriate workload-specific controls.


### Proofs and redundancy

PR/SPR additions are satisfiability-preserving rather than necessarily entailed; treat them differently from standard CDCL clauses under assumptions and changing queries. Current database matters: individually valid redundancy relative to the original formula need not compose. SDCL suggests targeted late-stage experiments on structured hard families, not a replacement for a correct CDCL baseline. Proof search power, search runtime, certificate size, translation and checking are separate measurements. Start with independently checked RUP/DRAT and model verification; arbitrary PR needs suitable PR proof support or translation, not an unqualified claim that DRAT-trim directly accepts every PR step.

LRAT supplies explicit checking hints for certified RAT verification (Cruz-Filipe et al., 2017); FRAT provides a flexible solver-to-elaborator proof format (Baek et al., 2021/2022). Pollitt et al. (2023) investigate efficient native LRAT production and checking. Atserias et al. (2011) study clause learning, restarts and bounded-width resolution; the inaccessible Pipatsrisawat–Darwiche (2011) paper studies clause learning as a resolution engine [unverified: full text unavailable].


### Locality


1. **Verdict: supported in a historic controlled experiment, not a current performance guarantee.** Watched literals can reduce total propagation work as well as misses: Zhang and Malik, Section 2, Table 2, same-search-path modified zChaff, 8 instances, Pentium III. On `too_largefs3w8v262`, one-counter, compact-one-counter and two-watch runtimes were 329.31, 141.19 and 41.62 seconds; compact layout alone had similar instruction/access counts to scattered counters.
2. **Verdict: supported in the reported configurations, workload-dependent.** TLB and cache data locality are different levers: Fichte et al. manuscript Sections 3.1 and 5.2, Table 2. MiniSat and Glucose samples attributed approximately 90% of TLB misses to propagation; huge-page-enabled Glucose aggregate common-solved runtime was 3.72 h vs 4.58 h (18.7% saved), on specific 2010s Xeons. Table excludes instances not solved in both arms; THP is a hint and effectiveness/overhead require actual backing and memory measurement.

**Chu et al. background:** The distinct Manthey–Saptawijaya POS paper, Section 5.1 and references, attributes clause packing (storing some clause literals directly in watch lists) and compressed assignment to Chu et al.; it says packing can avoid a clause-fetch cache miss but may change the search path. This is secondary evidence only: the original experimental setup and quantitative results are unverified. Distinguish packing from ordinary blocking literals; consult the original before reproducing its exact scheme.


### Incremental and parallel

- Incremental inprocessing combines formula simplification and incremental addition while preserving satisfiability of future queries. IPASIR-UP §2.4 says its implementation instead freezes observed variables because fine-grained restoration during search remains challenging.
- SAT Race 2015 introduces the incremental library competition and IPASIR (pp. 1–2).
- Cube-and-conquer splits search into cubes with lookahead, then uses CDCL to solve subproblems (pp. 1–3).
- MallobSat studies scalable distributed solving with compact clause sharing and filtering (pp. 1–2).
- Official slides identify 2025 overall main-track winner AE-Kissat-MAB (327 solved, PAR-2 2264.73), parallel MallobSat (337, PAR-2 394.56); 2026 main satsuma-iter+kissat (276, PAR-2 3647.02), parallel mallob-quick (300, PAR-2 346.504). Rankings use PAR-2, not just solved counts. 2025 and 2026 slides pp. 13,19 and 11,18 respectively. The results.html pages currently contain identical stale data; use the official slides instead.
- 2026 slides (pp. 15, 20; read by the integrating agent): satsuma-iter+kissat (static symmetry breaking preprocessing) also won the UNSAT track, 149 solved vs 121 for second-placed Kissat-MAB-HyPreV2. The SAT track lists "Lymphosat" (Harrison Green), an AI-generated entry. The organisers describe it as "over 100 family-specific LLM-generated solvers using mostly specialized preprocessing (including proofs)", and they raise generalisation versus memorisation of the instance database as the open issue for AI-generated solvers.



The IPASIR-UP paper names [CaDiCaL](https://github.com/arminbiere/cadical) HEAD e4d9bd93af444c6575a908a24da2c4130cb2a1c7, [cvc5](https://github.com/cvc5/cvc5) HEAD 0782632364f3748b0ccafe2ff3fedcc62917a92c, and [SAT modulo symmetries](https://github.com/markirch/sat-modulo-symmetries) HEAD 63958bd09a871e484c59270a1d0f22d482dc5770; the [IPASIR API](https://github.com/biotomas/ipasir) HEAD 461a8f4611c41980037723d0e26856fb224ab188. Revisions observed via ls-remote, not necessarily paper versions.

Other paper code repositories: [SBVA](https://github.com/hgarrereyn/SBVA) HEAD `35e74d02aa1b0970d53fef1c86171e596d0da453`; [PALSAT](https://github.com/LlzmMing/PALSAT) HEAD `27f4ba25a641a8953963e944264910913e954266`. Observed HEADs, not necessarily experimental versions.



## Claim verification

| Claim | Verdict | Evidence and qualification |
|---|---|---|
| 1. LPAR 2010 slab and clause representations up to 23%, plus prefetch 12% | Partially verified (paper later supplied by the user) | §5.1: 23% average runtime reduction for cache clause + slab vs basic riss; prefetching 12% is a separate experiment without the clause changes, not 12% more on top. Combinations (Table 3) reach 39.7% of baseline cycles. 40 SC2009 industrial instances, Opteron 285; see [note](../../papers/notes/2010-holldobler-resource.md). |
| 2. Huge pages reduce propagation TLB misses with nearly free speedup | Partially verified | Fichte et al. §§3.1, 5.2, Table 2: approximately 90% of sampled TLB misses in propagation; Glucose 3.72 vs 4.58 hours on common-solved cases. THP effectiveness, allocation overhead and system costs are workload-dependent. |
| 3. CDCL with restarts polynomially simulates general resolution, so gap is heuristics | Partially verified | Pipatsrisawat & Darwiche 2011 §§5–6 (Theorems 1–4) prove it for the CLR model: asserting learning, suitable restarts, nondeterministic decisions. Atserias et al. give the bounded-width analogue. Existential proof simulation does not identify all practical performance gaps as heuristics; see [note](../../papers/notes/2011-pipatsrisawat-resolution.md). |
| 4. SDCL has short pigeonhole proofs without new variables; practical pruning remains hard | Verified with qualifications | Heule et al. 2017 §§5,7; 2019 §§4,7. These are family-specific constructions/experiments and reduct checks add substantial cost, not an efficient universal procedure. |
| 5. CaDiCaL 3.0 adds Kissat closure, sweeping, BVA, implied literals and work-based scheduling | Verified with qualifications | 2026 CaDiCaL abstract and §§3–6; implied literals are propagation consequences under assumptions, not all logical consequences; work estimates are deterministic ticks. |
| 6. Factoring helps hard combinatorial cases without competition-set degradation | Partially verified | Factoring §§3,5 report gains and competition aggregate; family outcomes vary, with easier pigeonhole instances degrading. No universal no-regression conclusion. |
| 7. Backtrackable inprocessing solves about 1.5× as many difficult BMC bounds vs global preprocessing | Partially verified | Nadel §§1,5: 948 versus 640 additional bounds over vanilla, on 298 HWMCC instances. 1.48× is the ratio of the increments, not total solved bounds or speed. |
| 8. PALSAT is incomplete and compared only against incomplete solvers | Verified | Jin et al. §6 and Table 1. Failure to find a model is not UNSAT. |
| 9. SBVA and clausal congruence closure are recent structure-exploiting wins | Verified with qualifications | SBVA §5 and CCC §7 compare selected instances and competition sets; outcomes depend on benchmarks, baseline and overhead; see core notes. |

## Download failures

- Hölldobler et al. 2010 and Chu et al. 2009 were unreachable automatically (Springer returned HTML, academia.edu 403, the author host served an anti-bot page, IOS Press 403). The user supplied both later; their manifest source is `manual`.
- Pipatsrisawat and Darwiche 2011: the [author PDF](https://reasoning.cs.ucla.edu/fetch.php?id=109&type=pdf) timed out. The user supplied the paper later (manifest source `manual`).
