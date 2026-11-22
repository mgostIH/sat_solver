# Effective Auxiliary Variables via Structured Reencoding

## Citation
Andrew Haberlandt, Harrison Green and Marijn J. H. Heule, SAT 2023, LIPIcs 271, article 11, [doi:10.4230/LIPIcs.SAT.2023.11](https://doi.org/10.4230/LIPIcs.SAT.2023.11). `papers/2023-haberlandt-sbva.pdf`; [code](https://github.com/hgarrereyn/SBVA).

## Problem
Bounded variable addition can reduce clause count but ties broken using variable order can destroy useful structure after a mere renaming, despite similar compression.

## Method
A grid contains clauses l ∨ C for each literal l in L and partial clause C in P. Replace it with |L|+|P| clauses through a fresh variable when the size decreases. Structured BVA breaks greedy ties using the number of weighted three-hop paths between variables in the variable incidence graph. The implementation emits DRAT.

## Claims
Appropriately chosen auxiliary variables can influence search beyond formula size; the three-hop heuristic improves robustness against randomization on evaluated families.

## Evidence & setup
Sections 3–6 and table 1: packing instance D5,10, a single step yields the same 9,819 clauses but 105.635 s with sorted tie-breaking and 429.396 s randomized (213.018 s heuristic). Table 3 evaluates 29,402 GBD instances: baseline 21,602 solved, original BVA 22,140, randomized BVA 22,077, randomized SBVA 22,173. There are three randomized runs, 5000 s total, 200 s preprocessing limit and ~2 GB per process; solved means any of three runs. Preprocessing plus solving counts, scranfilize does not; PAR-2 excludes cases unsolved by every configuration.

## Limitations / caveats
The family analysis in figure 9 excludes preprocessing time, unlike table 3. Compression sometimes coincides with slowdowns; stronger results concentrate in certain families. Fresh-variable replacement preserves satisfiability/projected original assignments rather than identical assignments over the extended vocabulary. A 3-hop graph can cost memory.

## Relevance to this project
A later extended-resolution/reencoding branch, not a substitute for correct BVE, proofs or the incremental interface. Treat variable ordering as an experimental confounder.

## Reproduction idea
Ablate no BVA, original BVA and SBVA with multiple independent CNF renamings; record grid choices, reduction, preprocessing cost, total solve time, proofs and SAT models. Separate packing/pigeonhole families from held-out families.
