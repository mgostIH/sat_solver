# probSAT

## Citation
Balint and Schöning, [Choosing Probability Distributions for Stochastic Local Search and the Role of Make versus Break](https://www.uni-ulm.de/fileadmin/website_uni_ulm/iui.inst.190/Mitarbeiter/balint/SAT2012.pdf), SAT 2012. [Code](https://github.com/adrianopolus/probSAT), HEAD `d5e1d4c80fdcc89ff5db3b5e4afebd303bf78fa6`.

## Problem
Find SAT models with a simple focused stochastic local-search heuristic.

## Method
Maintain a full assignment and unsatisfied-clause set, counts of true literals and variable occurrences. Select a random unsatisfied clause. Compute each candidate variable's break count, the number of clauses made false by flipping; sample proportional to `(1+break)^(-c_b)` or `c_b^(-break)`, flip and update only affected occurrence counts. Repeat up to flip/try budgets and return UNKNOWN on failure. Optional make terms count newly satisfied clauses.

## Claims
§4/Table 2: break-only polynomial obtains PAR10 22.80 on 3sat10k vs Sparrow2011 199.78; other families favor different algorithms. Authors find make can often be omitted and parameters are distribution dependent.

## Evidence & setup
§3–4: random k-SAT training/test splits and SAT Competition 2011 sets; Harpertown 2.83 GHz, 8 GB, cutoffs 600 or 5000 s; F-race tuning, one core per run [inference].

## Limitations / caveats
Our assessment: incomplete, heavy-tailed and tuned to family; old baselines are not evidence of present dominance.

## Relevance to this project
Strong inexpensive discrete-search control for continuous GPU experiments.

## Reproduction idea
Compare CPU and batched GPU break-only search with same seeded formulas and equal time; continue if transfer-inclusive verified models/s beats CPU at useful batch sizes.
