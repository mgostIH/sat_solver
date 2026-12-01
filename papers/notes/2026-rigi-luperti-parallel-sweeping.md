# Parallel SAT Sweeping on CNFs

## Citation
Niccolò Rigi-Luperti, Armin Biere and Dominik Schreiber, FMCAD 2026, pp. 182–188, [doi:10.34727/2026/isbn.978-3-85448-093-8_24](https://doi.org/10.34727/2026/isbn.978-3-85448-093-8_24). `papers/2026-rigi-luperti-parallel-sweeping.pdf`. Artifact: Zenodo 21740976.

## Problem
Clausal SAT sweeping is too costly to run to completion inside one solver thread. All earlier parallel equivalence checking works on AIGs.

## Method
MallobSweep distributes Kissat's per-variable `sweep(v)` calls over solver processes.

- Randomised work stealing over the list of root variables; units and equivalences are aggregated and broadcast to all processes every 20 ms.
- Congruence closure runs once on every process before sweeping.
- Environments grow without Kissat's cap: after each completed iteration the depth rises by one and the variable and clause limits double. Individual Kitten calls are limited to 10^6 propagations.
- MallobSnS runs this beside MallobSat (Kissat workers without inprocessing) with clause exchange, half the cores each.

## Claims
Near-linear speedup of sweeping up to hundreds of cores (about 900 at 1,536 cores on hard HWMCC'12 miters); the coupled solver overtakes ABC `&fraig -y` on optimised miters after 10 to 200 s depending on core count.

## Evidence & setup
HWMCC'12 and '20 optimised miters (341 and 324, all unsatisfiable), 300 s for parallel runs. One-core sweeping alone solves 137 and 155; 1,536 cores 284 and 285. Kissat on one core solves 316 and 292, ABC 319 and 308, MallobSnS on 192 cores 327 and 319. On HWMCC'12 the end-to-end speedup over one-core Kissat is 12 at 768 cores. No proofs.

## Limitations / caveats
- Hundreds of cores against one-core baselines; not a comparison this project can use.
- Miters only. The authors report that non-miter competition instances needed an effort limit they have not designed yet.
- Two observations in the text matter more than the scaling: Kissat's default limit of depth 3 is exhausted within seconds, and most instances are solved only once environments reach depth 7 to 9 (up to 32,768 variables and 131,072 clauses per environment).

## Relevance to this project
Evidence from the reference authors that the remaining equivalences of optimised miters are out of reach of small breadth-first environments, and that their answer is brute force (deeper environments, more cores). A common cut is deep but narrow, so cut hashing is the cheap single-thread alternative for the part of those equivalences that has one. The census found Kissat's complete depth-2 pass proving 15 of 3,535 cut merges on a CEC instance ([note](../../docs/experiments/2026-11-25-cut-sweep-census.md)). Whether the HWMCC miters behave like our four `dev-race` miters is open.

## Reproduction idea
The paper's CNF miters are public (Zenodo 10823128 and 11202461). Run the census front-end on the HWMCC'20 optimised miters Kissat does not solve in 300 s; they are the natural `novel`-class test set for a cut pass.
