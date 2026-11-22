# Backtrackable Inprocessing

## Citation
Alexander Nadel. SAT 2026, article 27. [DOI](https://doi.org/10.4230/LIPIcs.SAT.2026.27). [PDF](../2026-nadel-backtrackable.pdf); [HTML](https://drops.dagstuhl.de/storage/00lipics/lipics-vol377-sat2026/html/LIPIcs.SAT.2026.27/LIPIcs.SAT.2026.27.html); [full version](https://arxiv.org/abs/2605.03654).

## Problem
Global-level simplification misses reductions that become valid only under decisions or assumptions; those changes must be undone when backtracking invalidates their justification.

## Method
Backtrackable inprocessing supports subsumption, self-subsuming resolution and bounded variable elimination at arbitrary decision levels. A conditionally removed clause is stashed at its dependency level, while an active deputy represents it and is protected from deletion. Backtracking below the dependency restores the stashed clause and updates deputies. The design handles incremental queries and further bookkeeping for elimination and restoration.

## Claims
The framework permits arbitrary-level application, but the demonstrated performance benefit concerns incremental preprocessing after assumptions, not arbitrary search-time schedules. Best strategy DYN solves about 1.5 times as many additional hard bounds as global-level preprocessing, relative to the same no-inprocessing baseline.

## Evidence & setup
Section 5: 298 of 300 HWMCC 2017 bit-level models, unrolled to bound 100; two excluded for unrolling memory exhaustion. Island, an IntelSAT fork, stops at the first SAT bound, with 1 hour per benchmark on Xeon E5-2690 v4 and 256 GB. Relative to vanilla Island, global BASE yields 640 additional bounds and DYN 948, a difference of 308; AL yields 197 more than BASE. [Software and benchmark artifact](https://doi.org/10.5281/zenodo.20034734).

## Limitations / caveats
The 948/640 ratio is for extra bounds over vanilla, not total bounds, runtime speedup, or all SAT instances. Empirical evaluation is restricted to BMC and incremental preprocessing; the paper points to the full version for proofs. Managing active reasons, eliminated variables and restored clauses is correctness-critical.

## Relevance to this project
A later experiment after assumptions, reliable backtracking, model reconstruction and ordinary inprocessing. It illustrates the difference between global entailment and trail-conditional transformations.

## Reproduction idea
First implement level-indexed stashing/deputies for subsumption only; compare against global simplification and no simplification on incremental BMC under identical budgets. Check every query against a fresh solver and validate reconstructed models; then separately evaluate BVE.
