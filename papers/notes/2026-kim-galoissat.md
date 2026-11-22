# GaloisSAT

## Citation
Kim et al., [GaloisSAT: Differentiable Boolean Satisfiability Solving via Finite Field Algebra](https://arxiv.org/abs/2603.28796), 2026.

## Problem
Use GPU assignment exploration to guide complete CPU CDCL search.

## Method
Tseitin-expand clauses to uniform length and maintain two logits per variable per batched candidate. Apply Gumbel noise and straight-through discrete forward/soft backward, optimizing summed clause satisfaction. For SAT, sample high-confidence partial assignments and dispatch to parallel CDCL workers. For UNSAT, branch on d uncertain variables and solve every one of 2^d cubes; only a complete covering establishes UNSAT. Validate models and preserve proof obligations.

## Claims
Abstract and §3: PAR-2 ratios 8.41× SAT and 1.29× UNSAT vs strongest single-threaded backbone. The authors also report approximately 2× for the 2025 vs 2006 winner on their comparison; this is not a historical general law.

## Evidence & setup
§3: SAT Competition 2024, pre-classified SAT/UNSAT, 100 CPU threads for SAT and 128 for UNSAT, 5000 s limit, baseline Kissat/CaDiCaL single-threaded; §3.3 uses two A100s. SAT: 179/179 vs Kissat 157/179; UNSAT: 178/214 vs 167/214.

## Limitations / caveats
Our assessment: pre-classification is unavailable in deployment; gains confound host parallelism, GPU and guidance. §2.1 says minimum-loss batch whereas §2.3.1 says maximum-loss batch: implementation choice is ambiguous.

## Relevance to this project
Illustrates bounded hints vs complete cube coverage; a single hybrid must handle unknown status.

## Reproduction idea
Compare GPU-guided cubes with random cubes and an unguided parallel CPU portfolio under equal wall time, CPU cores and one GPU; stop if gains vanish under equal resources.
