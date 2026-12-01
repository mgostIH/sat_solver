# Clausal Equivalence Sweeping

## Citation
Armin Biere, Katalin Fazekas, Mathias Fleury and Nils Froleyks, FMCAD 2024, 6 pages, [doi:10.34727/2024/isbn.978-3-85448-065-5_29](https://doi.org/10.34727/2024/isbn.978-3-85448-065-5_29). `papers/2024-biere-sweeping.pdf`. Source and logs: cca.informatik.uni-freiburg.de/ces, Zenodo 11203283.

## Problem
Hybrid equivalence checkers sweep on the circuit and call SAT on small parts; a monolithic SAT solver on the CNF of the whole miter loses that. Congruence closure recovers structural hashing on CNF but not semantic equivalences.

## Method
The algorithm our `sweep.rs` and Kissat's `sweep.c` implement.

- Full sweeping of a formula G: take a model, start with all its true literals as backbone candidates and as one equivalence class; test each backbone candidate by a SAT call on `G ∧ ¬l`; then test pairs of a class by two SAT calls; every model refines candidates and classes.
- Bounded sweeping: apply this only to the *environment* of a variable (clauses within breadth-first distance k, starting at 2 and raised to 3 after a completed round, at most 8,192 variables and 32,768 clauses), simplify the whole formula with what was proved, reschedule variables of changed clauses.
- An embedded small solver (Kitten) answers the queries. After each model, single literals are flipped through the watch lists to drop candidates without further SAT calls.
- Effort is limited relative to search ticks and the pass is resumed in the next inprocessing round.

## Claims
Sweeping makes monolithic solving of optimised miters comparable to ABC `&fraig -y`, and it also helps on SAT Competition formulas.

## Evidence & setup
HWMCC'12 optimised miters (341): Kissat default 336, without sweeping 329, ABC 335, at 5,000 s. HWMCC'20 optimised (324): 309 against 305 without sweeping, ABC 320. SAT Competition 2022: 315 against 312; 2023: 275 against 275. Sweeping takes 4.5 to 22% of the run time on average per set. 91 to 96% of the Kitten queries are satisfiable, and 13 to 64 literals are flipped per satisfiable query. Proofs are checked with dpr-trim.

## Limitations / caveats
- Incomplete: only equivalences implied inside a bounded environment are found.
- The gains on competition sets are small (0 to 3 instances of 400); the case rests on miters.
- More than nine in ten queries only refine candidates. The paper presents flipping as the remedy and does not consider other candidate sources.

## Relevance to this project
This is the reference for our opt-in `--sweep`. Two points bear on the cut-sweeping question ([census](../../docs/experiments/2026-11-25-cut-sweep-census.md)): the 91 to 96% satisfiable queries are the cost that hash-collision candidates avoid, and breadth-first environments of depth 2 to 3 are the wrong shape for equivalences with a narrow common cut several gate levels down (Kissat's complete root pass proves 15 of 3,535 cut merges on one CEC instance).

## Reproduction idea
Already ported. A useful extra counter: per proved equivalence, the size of the smallest common cut in the gate DAG, to see what share of sweeping yield is cut-reachable on each family.
