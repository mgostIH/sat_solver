# GradSAT

## Citation
Kyrillidis, Vardi and Zhang, [On Continuous Local BDD-Based Search for Hybrid SAT Solving](https://arxiv.org/abs/2012.07983), AAAI 2021.

## Problem
Support constraints with compact binary decision diagrams (BDDs), including small-coefficient pseudo-Boolean constraints, without enumerating a Walsh polynomial.

## Method
Represent each constraint by a BDD with variable-labelled decision nodes and true/false sinks. Evaluate the multilinear extension by combining each node's low/high child values using the corresponding variable's continuous weight; propagate derivatives backward through this DAG and sum gradients across constraints. Run bounded continuous local search, reweight/restart and validate rounded assignments. For symmetric constraints BDD size and gradient work are O(k²); shared nodes must accumulate all incoming derivative contributions.

## Claims
Authors report GradSAT can complement SAT/MaxSAT portfolios; FastFourierSAT §3.1 contrasts its O(k²) work with FourierSAT's O(k³).

## Evidence & setup
Paper abstract describes diverse hybrid benchmark instances. [unverified] Exact hardware, baselines and cutoff not independently extracted.

## Limitations / caveats
Our assessment: BDD size is order-sensitive and may be exponential; local search is incomplete. Numerical objective values are not certificates.

## Relevance to this project
Alternative to numerically unstable DFT evaluation for modest native constraints.

## Reproduction idea
Generate small at-most-k constraints and compare BDD values and gradients against brute force/finite differences, then benchmark GPU throughput vs direct dynamic programming; stop if BDD memory dominates.
