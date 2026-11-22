# IPASIR-UP: User Propagators for CDCL

## Citation
K. Fazekas, A. Niemetz, M. Preiner, M. Kirchweger, S. Szeider, A. Biere, SAT 2023, [doi:10.4230/LIPIcs.SAT.2023.8](https://doi.org/10.4230/LIPIcs.SAT.2023.8).

## Problem
Standard IPASIR cannot inspect or guide the solver during search, making integrations such as SMT and symmetry filtering solver-specific.

## Method
Section 2 refines the solving state into decision, BCP, conflict analysis, learning and solution analysis. A single connected external propagator observes explicitly registered variables. Notify assignments (including permanent fixed assignments), every decision level, and the target level on backtrack; pending notifications must precede callbacks. The client rolls back non-fixed assignments above that level. Only after assumptions are satisfied can a callback suggest decisions. During BCP the client can emit a literal without immediately supplying its reason; if conflict analysis needs it, the client provides the reason clause literal by literal. The client may add clauses after BCP or reject a full model and supply clauses; unit or falsified clauses return control to propagation or conflict analysis. External clauses are recorded as irredundant inputs for proof purposes. Observed variables are frozen and must be clean with respect to the reconstruction stack, preventing unsafe inprocessing or restoration on incremental clause addition.

## Claims
On 391,363 non-incremental SMT-LIB instances, cvc5 with the modified CaDiCaL solved 340,878 versus 339,798 for cvc5 1.0.5; 1.16× faster on the 336,533 commonly solved (Table 2, §4.2). On 10-vertex unlabeled graph enumeration, the IPASIR-UP version took 50,815.60 s vs 109,443.72 s using IPASIR for enumeration (§4.1, Table 1). Authors report ~800 C++ lines in CaDiCaL and ~700 in its model-based tester.

## Evidence & setup
Graph generation compared CaDiCaL variants and clingo on Xeon E5-2640v4; SMT used non-incremental SMT-LIB 2022, one Xeon E5-2650v4 core, 8 GB, 300 s per instance, unknown treated as timeout (§4). Runtime and solved counts varied by SMT division; the authors report a regression in UFNIA.

## Limitations / caveats
The cvc5 experiment is not an incremental benchmark; its proof production was not supported, and the paper describes proof support in the solver as experimental (§4.2, §5). Freezing observed variables restricts simplification. Client-provided reasons and constraints are part of the correctness boundary, not automatically certified consequences of the CNF.

## Relevance to this project
First implement sound incremental assumptions and reconstruction; preserve trail and reason interfaces so a future concolic or theory client can observe reversible state without exposing mutable solver internals.

## Reproduction idea
Use small graph enumeration with identical encoding and blocking clauses: compare restart-per-model IPASIR against in-search blocking with synchronized notifications, validating enumeration against an independent graph oracle. Continue only if all models and backtracking invariants match and end-to-end enumeration improves after callback overhead.
