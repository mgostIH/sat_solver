# Factoring Learned Clauses

## Citation
Florian Pollitt, Zachary Battleman, Mathias Fleury, Yakir Vizel, Marijn J. H. Heule, Armin Biere, and Randal E. Bryant. SAT 2026, article 28. [DOI](https://doi.org/10.4230/LIPIcs.SAT.2026.28). [PDF](../2026-pollitt-factoring.pdf); [HTML](https://drops.dagstuhl.de/storage/00lipics/lipics-vol377-sat2026/html/LIPIcs.SAT.2026.28/LIPIcs.SAT.2026.28.html).

## Problem
Resolution-based CDCL can be exponentially inefficient on structured families; effective, proof-compatible introduction of extension variables remains difficult.

## Method
CaDiCaL-ER revisits GlucosER: repeated learned-clause patterns trigger fresh disjunction definitions used to shorten later clauses. Definitions require lifecycle control; variables are frozen then unfrozen for BVE. CaDiCaL-FX uses occurrence lists to find XOR/ITE factoring opportunities globally, including learned clauses, and introduces gate definitions followed by resolution and deletion. The paper also constructs polynomial extended-resolution proofs of Tseitin formulas via bounded-degree XOR splitting/merging and elimination; operational heuristics are not a guarantee of polynomial solver runtime.

## Claims
The authors report large gains on particular hard combinatorial families and little overall overhead on their tested competition set for FX, not a universal speedup. Factoring learned as well as original clauses is important on some parity-heavy families.

## Evidence & setup
Section 5: AMD EPYC 7742 Bridges-2, 5000 s, 256 GB shared among 64 solvers; comparisons include CaDiCaL, GlucosER, ER, FX, and a preprocessing-tuned PP configuration. On competition Tseitin formulas, FX improves UNSAT cases substantially; satisfiable cases have no clear improvement. On mutilated chessboards ER solves cases other tested solvers do not. [Logs](https://doi.org/10.5281/zenodo.20154935).

## Limitations / caveats
Gate candidate matching can be quadratic and requires filtering and effort bounds. Definitions consume memory and can create long propagation chains. PP harms some easier SAT instances; preprocessing-only struggles on donut sizes where search-based heuristics succeed. Incrementality and extension-variable proof contracts must be handled explicitly.

## Relevance to this project
A later structural experiment, not a substitute for first-UIP CDCL, model reconstruction, and proof production. FX provides a concrete example of learning-driven reencoding.

## Reproduction idea
Implement one proof-logged XOR factoring rule behind a switch; compare no factoring, original-only, and original-plus-learned factoring on parity families and competition controls. Measure transformations, time, memory, solved counts and proof checking separately.
