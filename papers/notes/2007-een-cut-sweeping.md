# Cut Sweeping

## Citation
Niklas Eén, Cadence Research Labs, Technical Report CDNL-TR-2007-0510, 21 May 2007, 4 pages. `papers/2007-een-cut-sweeping.pdf` (author's copy at minisat.se). Not peer reviewed. ABC carries an implementation as package `csw` (`src/opt/csw`) [unverified beyond the existence of the source files].

## Problem
BDD sweeping and SAT sweeping find equivalent nodes of a circuit but do not scale past about a million gates within practical time budgets (hardware emulation, FPGA synthesis).

## Method
One bottom-up pass over a structurally hashed AIG with k-feasible cut enumeration. Every cut carries the node's function over the cut leaves as a 2^k-bit truth table.

- Cuts are normalised: leaves sorted by a global order, truth table complemented so that its lowest bit is zero (so `f` and `¬f` hash alike).
- Merging two fanin cuts: union of leaves (abort above k), truth tables stretched to the union and ANDed, then leaves the function does not depend on are removed.
- A hash table maps `(leaves, truth table)` to a node. A second node arriving with the same key is equivalent and is replaced at once; an empty cut means a constant, a one-leaf cut an alias.
- Only N "priority" cuts are kept per node, ranked by `Σ 1/fanout(leaf)` (low is good); a single-fanout node is never used as a leaf.

The method is incomplete by construction: equivalences that need satisfiability don't-cares at the cut, or a common cut wider than k, are missed.

## Claims
10 to 100 times faster than SAT sweeping on large designs while removing 50 to 90% of the gates SAT sweeping removes.

## Evidence & setup
Six proprietary designs (0.7 to 17.4 million AND gates) from the regression set of Cadence's Palladium emulation compiler, against ABC `fraig` in its default mode (100 backtracks per query). With `k=12, N=10`: 53 to 89% of ABC's reduction in 74 to 311 s against 2,154 to 22,422 s; with `k=8, N=5`: 48 to 80% in 8 to 40 s. ABC did not finish the largest design in 24 h. One table, no variance, no public benchmarks, a first implementation on both sides by the author's own remark.

## Limitations / caveats
- Needs a DAG of gates with known direction. A CNF has to be turned into one first.
- The designs are unoptimised emulation netlists with much local redundancy; optimised miters may behave differently.
- The 2007 baseline is far from today's sweepers (`&fraig -y`, kitten-based clausal sweeping).
- Nothing on proofs.

## Relevance to this project
Verified here on `dev-race` ([census](../../docs/experiments/2026-11-25-cut-sweep-census.md)): on plain-AIG CEC and miter instances the method finds thousands of proof-checked equivalences where our congruence closure finds none and Kissat's complete root sweep finds 15; the cut share of the simulation upper bound is 83 to 99% on four families, in line with the paper's claim, and 26% on one large miter. The fanout rule loses merges on CNF-derived gates and should not be ported as is. Its place would be between congruence closure and the first variable elimination, with either case-split RUP lemmas over the cut leaves or the existing kitten prover on the cone as proof route [INFERENCE].

## Reproduction idea
`docs/experiments/cut-sweep-census/census.py` is a direct reimplementation on gates recovered from CNF. Next: the same front-end before kissat and CaDiCaL on the circuit families of `dev-hard`.
