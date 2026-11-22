# Hölldobler, Manthey and Saptawijaya — Improving Resource-Unaware SAT Solvers (LPAR 2010)

## Citation
Steffen Hölldobler, Norbert Manthey and Ari Saptawijaya, LPAR 2010, LNCS 6397, pp. 519–534, [doi:10.1007/978-3-642-16242-8_37](https://doi.org/10.1007/978-3-642-16242-8_37). [PDF](../2010-holldobler-resource.pdf).

## Problem
Improve memory-resource use in a CDCL solver while preserving its search path.

## Method
- Profile propagation and conflict analysis with sampled cycles, stall cycles and L2 events, plus clause-literal accesses. Baseline riss separately allocates clause headers and literal arrays and processes binary watches separately.
- Cache clause: embed four literals in the 32-byte header, with longer clauses using a separate literal array. A slab allocator packs fixed-size headers into page-aligned 4 KB blocks, amortizing allocator metadata. Alternative flattened clauses put header and literals in one array; variable-size slabs require a size-class allocator.
- Propagation prefetching: prefetch a watch list when its literal is queued; before processing a list, prefetch its clause headers. An alternative prefetches lists for the first `d` queued literals. Conflict-analysis prefetching instead anticipates reason clauses.
- Lazy watch maintenance scans with read/write positions, retaining surviving watches and closing the remaining gap once propagation stops, including on conflict. Reuse cleared conflict-analysis vectors; separately test packed assignments/booleans and combined reason/level data.

## Claims
**Verdict on “slab plus alternative clause representations bought up to 23%, and prefetching about 12% more”: partially verified.** Section 5.1 reports 23% average runtime improvement for cache clause plus slab versus basic riss; flattened clause plus slab gives 22%, flattened plus malloc 21%, cache clause alone 19%, slab alone no runtime gain. Its 12% is a separate first-prefetch-scheme result **without clause representation improvement**, not an additional 12% demonstrated on top of the slab combination. Section 5.4/Table 3 gives combinations rather than isolated additive effects: best Comb6 uses 39.7% of baseline cycles (60.3% reduction); Table 4 breaks down cycles. The paper describes up to 83% and 60% average combined improvement. Section 5.3 reports 20% average improvement from propagation prefetching in MiniSAT 2.0, with no further gain from adding slab.

## Evidence & setup
Sections 2–3: 64-bit C++ riss, GCC 4.1.2 `-O3`, 40 SAT Competition 2009 industrial instances selected because baseline riss solved them within 45 minutes, 9.5 hours aggregate runtime; AMD Opteron 285 2.66 GHz, 1024 KB L2, 2 GB RAM, 64-byte cache line. HPCToolkit/PAPI samples total cycles, resource stalls and L2 hits/misses. MiniSAT 2.0 comparison covers 39 of 40 baseline-solvable instances (§5.3). Table 1 assigns 91.65% of baseline cycles to propagation.

## Limitations / caveats
Our assessment: baseline-selected industrial instances and old hardware limit generalization. The paper's percentages called “speedup” are runtime improvements, not necessarily multiplicative speedup ratios. Prefetching interacts with blockers; §6 explicitly notes MiniSAT 2.1's blocker interferes with this approach. Avoid inferring additive gains or changed-search-path results from these experiments.

## Relevance to this project
Our arena already flattens headers and literals; `propagate` uses blocking literals, binary tags, and linear read/write watch compaction, including preserving the unprocessed suffix on conflict. Thus the headline riss fixes are partly present. [INFERENCE] Prefetch only clause bodies for upcoming non-binary, non-satisfied watches as an isolated, architecture-sensitive experiment; it can issue wasted reads and compete with the existing blocker.

## Reproduction idea
[INFERENCE] Compare baseline against a gated propagation prefetch variant on paired industrial SAT/UNSAT instances, preserving watch order and search counters; measure runtime, instructions, cache misses and memory, including small cases. Continue only for repeatable end-to-end improvement on held-out instances without material regressions; otherwise remove it.
