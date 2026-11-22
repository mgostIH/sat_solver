# FourierSAT

## Citation
Kyrillidis, Shrivastava, Vardi and Zhang, [Solving Hybrid Boolean Constraints in Continuous Space via Multilinear Fourier Expansions](https://akyrillidis.github.io/pubs/Journals/fourierSAT.pdf), Artificial Intelligence 299 (2021), 103559; AAAI 2020 predecessor. This archive contains the extended journal paper.

## Problem
Find a model for mixed Boolean constraints without requiring an initial CNF conversion.

## Method
Use {-1,+1} with true = -1. Expand each constraint as its multilinear Walsh polynomial and sum positive-weighted expansions. Symmetric constraints depend only on cardinality, allowing coefficients indexed by degree; evaluate elementary symmetric polynomials using convolution. Minimize the sum in the hypercube via projected gradient, round to a vertex, check constraints exactly, and restart or reweight on failure. A global minimum of minus the sum of weights corresponds to satisfaction; a local minimum does not prove UNSAT.

## Claims
The authors present an incomplete optimization-based solver for hybrid systems and compare against existing SAT/MaxSAT methods; results are instance dependent.

## Evidence & setup
Journal version, experiments sections: hybrid Boolean families with different representations; direct comparison requires accounting for encoding. [unverified] Hardware and timeout not independently extracted.

## Limitations / caveats
Our assessment: exponential generic Walsh expansions become compact only for suitable structure; floating-point rounding requires exact model validation. No complete proof search.

## Relevance to this project
Foundation for direct sparse clause-product gradients and native cardinality experiments.

## Reproduction idea
Compare projected gradient against probSAT on planted and random 3-CNF with identical seeds/time; continue only if verified models per wall-second improve on a clearly identified family.
