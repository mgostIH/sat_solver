# ParaFROST

## Citation
Osama, Wijs and Biere, [Certified SAT solving with GPU accelerated inprocessing](https://doi.org/10.1007/s10703-023-00432-z), Formal Methods in System Design 62:79–118, 2024 (online 2023), extension of TACAS 2021 work. [Code](https://github.com/muhos/ParaFROST), observed HEAD `553817f693fba75fb459c754d5717c12bfeedf7f`.

## Problem
Accelerate CDCL formula simplification on GPU without sacrificing independently verifiable results.

## Method
Maintain compact device clause arrays and occurrence lists. Choose compatible elimination variables, generate non-tautological resolvents between positive/negative occurrences, accept bounded elimination only within growth/memory budget, and remove the pivot environment. Use semantic functional-dependency extraction to find gates and reduce resolvents; compact live clauses with a parallel garbage collector. Emit clausal DRAT proof additions/deletions in a sound order, and retain elimination information to reconstruct SAT models.

## Claims
Abstract: GPU variable elimination is roughly twice as fast as prior work; all generated proofs in their experiments verified. The paper reports improvement on numerous benchmarks, not universal gains.

## Evidence & setup
Paper experiments compare ParaFROST and sequential solvers with and without proof generation; GPU accelerated BVE and functional-dependency ablations. [unverified] Exact model, timeouts, thread counts and counts not independently extracted.

## Limitations / caveats
Our assessment: rewriting the clause database and concurrent proof ordering are much more intrusive than advisory GPU work. FP precision irrelevant; device memory, clause explosion and reconstruction are central.

## Relevance to this project
Later milestone once the CPU solver has stable proofs and reconstruction.

## Reproduction idea
Replay one bounded elimination round on small CNFs with sequential BVE as baseline, independently check DRAT and restored models; continue only if all certificates pass and end-to-end savings amortize transfers.
