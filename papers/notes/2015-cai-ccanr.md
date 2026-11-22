# Cai, Luo and Su — CCAnr (SAT 2015)

## Citation
Shaowei Cai, Chuan Luo and Kaile Su, “CCAnr: A Configuration Checking Based Local Search Solver for Non-random Satisfiability,” SAT 2015, LNCS 9340, pp. 1–8, [doi:10.1007/978-3-319-24318-4_1](https://doi.org/10.1007/978-3-319-24318-4_1). [PDF](../2015-cai-ccanr.pdf).

## Problem
Use stochastic local search effectively on structured, non-random SAT instances, avoiding short cycles without abandoning greedy progress.

## Method
- Maintain a complete assignment, clause weights, unsatisfied-clause set, flip ages, variable occurrence lists and weighted `score(x)`: weight newly satisfied minus weight newly falsified by flipping `x`. Maintain each clause's true-literal count and incrementally update scores and the unsatisfied set on flips and weight changes. [INFERENCE] These data structures implement the paper's selection rules efficiently.
- Variables are neighbors if they share a clause. A configuration-changed flag records whether any neighbor has flipped since the variable's last flip: initialize flags as changed, clear the flipped variable's flag and mark its neighbors changed after each flip. [INFERENCE] Initialization and this bookkeeping are an implementation of the paper's configuration definition; deduplicate neighbors or idempotently set flags through occurrences.
- Choose a configuration-changed decreasing (CCD) variable with positive score, maximizing score and breaking ties by oldest last flip. If none exists, aspiration permits any significant decreasing variable with score strictly greater than average clause weight; choose greatest score, then oldest. Otherwise increment every unsatisfied clause's weight by one, recompute the average, and if it exceeds `γ`, smooth every weight as `ρ*w(c) + q*average`. Select a uniformly random unsatisfied clause and flip its highest-score variable, oldest on ties, regardless of configuration flag. Update scores after the weight changes before focused selection. [INFERENCE] Uniform selection and score-update ordering are implementation choices consistent with the described algorithm.
- Section 2.3 parameters: `γ=300`, `ρ=0.3`, `q=0` when clause/variable ratio `r≤15`, otherwise `q=0.7`; a fixed `q=0.7` performs similarly. Start from a random complete assignment and stop on a model or time limit. The paper does not specify weight initialization, smoothing rounding, or exact incremental bookkeeping; [INFERENCE] use unit initial weights and explicitly define numeric/rounding behavior, or consult original code for exact reproduction.

## Claims
Section 3/Table 1: on 150 hard-combinatorial SAT and 150 application SAT instances, CCAnr solves 56 and 29; CCAnr+CP3 solves 60 and 35; CPSparrow solves 55 and 28. Table 2: replacing greedy focused selection with random gives 47 and 25; oldest gives 41 and 22. Fixed `q` solves 54 and 28. CCAnr solves 13 hard-combinatorial instances not solved by CDCL competitors in that competition.

## Evidence & setup
SAT Competition 2014 hard-combinatorial SAT and application SAT benchmarks; GNU/Linux, two Intel Core i7 2.4 GHz cores, 7.8 GB RAM, one run per solver per instance (§3). CCAnr uses unit propagation before search; CP3 preprocessing is a separate variant. The paper also quotes third-party bit-vector SMT results, not native SAT runs.

## Limitations / caveats
Our assessment: one run and competition-era solvers do not characterize heavy-tailed variation or current CDCL hybrids. The paper does not establish bounded phase-source gains or GPU speedups. SLS is incomplete; neither an assignment nor a score is a proof of satisfiability or unsatisfiability.

## Relevance to this project
[INFERENCE] For bounded CPU rephasing, snapshot an appropriate formula and complete assignment, run independently with an explicit flip/work/time budget, retain the best assignment and import it only as decision phase preferences; preserve root facts, assumptions, clause/reason state, propagation and completeness. Validate any claimed model against the active formula; failure returns only advisory phases. Compare with probSAT, which samples variables from a random unsatisfied clause using break-based probabilities and needs no global CCD/aspiration set, clause weights or neighbor-change bookkeeping. GPU later additionally needs occurrence/score-update synchronization, transfer-inclusive budgets and stale-snapshot handling; do not import its state as logical deductions. See the 2022 target-phases and deep-cooperation notes.

## Reproduction idea
[INFERENCE] Compare equal-budget CCAnr and probSAT phase sources against no helper and random rephasing, using paired seeds on held-out structured SAT and UNSAT instances; include helper time, best unsatisfied count, verified models, solved counts and UNSAT regressions. Continue only for repeatable time-inclusive benefit over both controls; otherwise stop.
