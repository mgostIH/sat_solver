# FastFourierSAT

## Citation
Cen, Zhang and Fong, [Massively Parallel Continuous Local Search for Hybrid SAT Solving on GPUs](https://arxiv.org/abs/2308.15020), AAAI 2025. [Code](https://github.com/seeder-research/FastFourierSAT), observed HEAD `dd1e894c56c0407190e0f01378ba7d7ed5cd3b12`.

## Problem
Parallelize expensive gradient calculations for mixed symmetric Boolean constraints and many candidate assignments.

## Method
Symmetric Walsh coefficients depend only on degree. Obtain the elementary symmetric polynomial vector from convolution of [x_i,1] factors; transform to frequency domain, multiply factor values in parallel, inverse transform, and dot with precomputed coefficients. Reverse autodiff through the evaluation trace supplies the gradient. Run batched projected gradient descent, reweight constraints and rephase/restart; special-case XOR. The authors derive O(k²) work and ideal O(log k) parallel depth per constraint.

## Claims
Abstract: GPU gradient computation exceeds CPU FourierSAT and GradSAT prototypes by 100+ times; it is not a Kissat speedup. Authors report competitive results on their selected hybrid benchmarks.

## Evidence & setup
§4 and appendix: A100 40 GB; native cardinality, parity-learning and optimization benchmarks. Cardinality path uses FP64 to control numerical errors, while XOR uses a distinct path. [unverified] Per-benchmark limits and CPU thread counts not extracted.

## Limitations / caveats
Our assessment: throughput and numerical requirements differ from general CNF CDCL; local search cannot certify UNSAT. GPU cost and encoding differences complicate cross-solver comparisons.

## Relevance to this project
A GPU-friendly evaluation baseline, not a substitute for complete CPU search.

## Reproduction idea
Sweep batch and constraint length on RDNA4; compare FP32/FP64 to exact small cardinality evaluation and CPU gradient. Continue only where verified gradients and end-to-end model rate justify device cost.
