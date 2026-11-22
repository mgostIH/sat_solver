# Deep cooperation of CDCL and local search

## Citation
Cai and Zhang, [Deep Cooperation of CDCL and Local Search for SAT](https://ijcai.org/proceedings/2022/0734.pdf), IJCAI 2022 extended abstract of SAT 2021 best paper.

## Problem
Improve complete CDCL search using information exchanged with incomplete local search.

## Method
At a conflict-free promising branch (trail >40% of variables or >90% of deepest trail), temporarily extend to a complete assignment even across conflicts. Invoke bounded CCAnr; restore the normal CDCL state on failure. Rephase from longest-origin, latest or best local-search assignment. Accumulate per-variable frequency of appearance in unsatisfied clauses; bump VSIDS or adjust LRB at restart. Preferences are not logical deductions.

## Claims
§6/Table 2: on SAT Competition 2020, modified Glucose solves 221 vs 159, Maple 257 vs 190, Kissat 270 vs 260. Increases vary by baseline; SAT gains can trade against UNSAT.

## Evidence & setup
§2.4: SAT competitions 2017–2020 plus 10,000 spectrum-allocation instances; Xeon Platinum 8153 2 GHz, 1024 GB RAM, one run per solver/instance, 5000 CPU s. Local-search cap 5×10^7 memory accesses.

## Limitations / caveats
Our assessment: fixed compute budgets and scheduling must account for work displaced from complete search; local search may flip prefix variables, so do not treat it as a guaranteed cube completion.

## Relevance to this project
A proven interface for advisory helpers without weakening completeness.

## Reproduction idea
Implement only target-phase import after bounded local search; compare no helper and random rephase on paired SAT/UNSAT families. Continue if time-inclusive solved count improves without significant UNSAT regression.
