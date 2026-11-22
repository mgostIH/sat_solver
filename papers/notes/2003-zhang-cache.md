# Zhang and Malik — Cache Performance of SAT Solvers (SAT 2003)

**Citation.** Lintao Zhang and Sharad Malik, “Cache Performance of SAT Solvers: A Case Study for Efficient Implementation of Algorithms,” SAT 2003, LNCS 2919, pp. 287–298. [PDF](../2003-zhang-cache.pdf). The proceedings volume appeared in 2004; SAT 2003 is the conference year.

**Problem.** How do propagation mechanisms and memory layout change cache behavior and runtime in CDCL-like solvers?

**Method.** Within a modified zChaff framework forcing the same search path, compare two counters per clause, one counter, a separate compact counter array, and two watched literals; also sample several separately developed solvers.

**Claims.** On selected instances two-watched literals was fastest; compact counters alone could roughly halve runtime relative to scattered counters, despite similar instruction and data-access counts (Section 2, Table 2). Changes in algorithm and locality both matter; cache miss rate alone is not a full solver quality metric (Section 3).

**Evidence & setup.** Eight selected application and random instances; 1.13 GHz Pentium III, 1 GB RAM, simulated L1/L2 caches with Valgrind, native runtimes. For `too_largefs3w8v262`, Table 2 reports 329.31 s for one counter, 141.19 s for compact counters, 41.62 s for watches; forced search path is specific to the mechanism comparison.

**Limitations / caveats.** Historic hardware, solver and small selected sample; solver-to-solver comparisons have different heuristics and search paths. Results do not predict current speedups or isolate cache effects from all instruction/work differences.

**Relevance to this project.** Two watches and contiguous hot data are practical defaults; avoid using fewer cache misses as the sole optimization target.

**Reproduction idea.** For fixed formulas and deterministic solver configurations, record propagation work, instructions, cache/TLB misses, and wall time. Use fixed-trace replay for a layout-only comparison and end-to-end runs separately.
