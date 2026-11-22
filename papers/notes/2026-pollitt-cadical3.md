# CaDiCaL 3.0

## Citation
Florian Pollitt, Mathias Fleury, Katalin Fazekas, Nils Froleyks, André Schidler, Dominik Schreiber, and Armin Biere. SAT 2026, article 40. [DOI](https://doi.org/10.4230/LIPIcs.SAT.2026.40). [PDF](../2026-pollitt-cadical3.pdf); [HTML](https://drops.dagstuhl.de/storage/00lipics/lipics-vol377-sat2026/html/LIPIcs.SAT.2026.40/LIPIcs.SAT.2026.40.html).

## Problem
Preserve a full incremental interface and efficient checkable proofs while bringing strong modern inprocessing into a practical CDCL solver.

## Method
Port clausal congruence closure, equivalence sweeping with a nested Kitten solver, and bounded variable addition (BVA) from Kissat. Closure extracts AND/XOR/ITE gates and merges equivalent outputs; sweeping checks candidate equivalences using a subsolver. BVA introduces internal extension variables and requires an API allocating external variables without collisions. LRAT supports hinted proofs; incremental LIDRUPE restricts RAT witnesses to latent variables absent from inputs, assumptions and temporarily eliminated clauses. The propagate/implied API exposes immediate consequences under assumptions, not all semantic implications. Deterministic ticks approximate cache-line accesses to schedule search modes and simplification.

## Claims
The authors report substantial improvement versus 2.0, near-leading stand-alone performance and improved proof-checking workflow. Tick scheduling reduces extreme imbalances between stable and unstable search.

## Evidence & setup
Sections 6–7: 400 SAT Competition 2025 instances, AMD EPYC 7343, 5000 s per run; 3.0 improves over 2.0 but is slightly behind the two selected Kissat variants overall. In CaMiCaL on HWMCC 2025 AIGER problems, 3.0 solves 141,931 bounds versus 141,507 for 2.0 at 5000 s. Proof experiments include Lrat-Trim, Dpr-Trim and verified Cake-Lpr, including elaboration for Kissat. [Logs](https://doi.org/10.5281/zenodo.18924223).

## Limitations / caveats
The small aggregate bound improvement is workload-specific, not a universal incremental speedup. Ticks approximate cost, not wall-clock time. RAT additions are not generally safe across incremental input changes; the latent-variable contract and proof checker are essential. This is a mature 64 KLOC system, not an initial implementation recipe.

## Relevance to this project
Baseline for an incremental CPU solver, structural reasoning, proof interfaces, and deterministic resource budgets; prioritize correctness and standard CDCL before gate extraction and BVA.

## Reproduction idea
Compare 2.0/3.0 on fixed single-shot and incremental suites, record solve/check/elaboration time separately and measure tick versus wall-time mode balance. Validate models and independently check proofs.
