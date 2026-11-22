# PALSAT: Deep Cooperation of Unit Propagation and Local Search in Incomplete SAT Solving

## Citation
Mingming Jin, Zhijie Kuang, Jiongzhi Zheng, Kun Mao, and Kun He. SAT 2026, article 21. [DOI](https://doi.org/10.4230/LIPIcs.SAT.2026.21). [PDF](../2026-jin-palsat.pdf); [HTML](https://drops.dagstuhl.de/storage/00lipics/lipics-vol377-sat2026/html/LIPIcs.SAT.2026.21/LIPIcs.SAT.2026.21.html); [code](https://github.com/LlzmMing/PALSAT).

## Problem
Local search struggles with structural dependencies; use logical propagation to guide where a local-search subproblem expands.

## Method
Begin with no active variables; alternate decisions and unit propagation to expand a monotonic active set until conflict or solution. Supplement small expansions with controlled growth. A clause enters the induced local-search problem once all its variables are active. Local search repairs assignments, preserving prior state on ordinary expansion, with newly active variables randomly initialized; a most-flipped hotspot guides the next expansion. Restarts and two-step moves address stagnation.

## Claims
The authors report more solutions than the selected incomplete local-search solvers across the tested competition and FCC datasets. Component ablations show generally useful propagation and state inheritance, though effects vary and some ablations beat full PALSAT on individual datasets.

## Evidence & setup
Section 6, Table 1: 2000 SAT Competition 2021–25 instances and 10,000 FCC instances; single-threaded AMD EPYC 7H12, 1200 s and 200 s cutoffs respectively; solved counts and PAR-2. On FCC PALSAT solves 8620 versus 8017 for probCCAnr, the best listed FCC baseline. SAT24 ordering-disabled ablation solves 74 versus 69 full PALSAT.

## Limitations / caveats
Incomplete: failure to find a model never proves UNSAT. Comparisons are against incomplete solvers, not evidence of superiority over complete CDCL. FCC includes UNSAT cases, which contribute timeout penalties. This 2026 solver is distinct from the older similarly named PalSAT.

## Relevance to this project
Useful CPU local-search helper or GPU-batched search design: explore propagation-guided candidate activation while the complete solver remains responsible for completeness and model checking.

## Reproduction idea
Run released PALSAT with published single-thread budgets and multiple recorded seeds; compare full-formula local search and propagation-disabled activation with inherited versus restarted state. Validate all found assignments on original CNF and report timeouts separately.
