# Parallel continuous local search study

## Citation
Christopher and Gretton, [A Study of Parallel Continuous Local Search](https://arxiv.org/abs/2606.06656), 2026, [full manuscript](https://raw.githubusercontent.com/cjchristopher/accelerated-fourier-sat/main/papers/parallel_cls_study.pdf). Same [repository](https://github.com/cjchristopher/accelerated-fourier-sat), HEAD `405b96d9aa55ec119124dce3ccdae569185a632e`.

## Problem
Understand how representation, redundant constraints and partial assignments affect batched continuous search.

## Method
Run AFSAT projected-gradient descents on native symmetric PB formulations. Compare exactly-one with and without redundant equivalent OR/cardinality decomposition; initialize a proportion of variables with known model values while masking gradients; measure completion time and endpoint-quality/iteration distributions for Costas arrays.

## Claims
§3.1: doubled EO gradient makes the example succeed about once per hundred runs versus near-instant success without redundancy. §3.2: CLS alone solves none of the tested hard random instances; fixing 15–20% from a known satisfying assignment permits completion. §3.3: additional steps often have diminishing value.

## Evidence & setup
§3: NVIDIA V100; 2007 competition hard random satisfiable 3-SAT, described as 450–650 variables (figure caption says 400–650); Costas and Ramsey families. Companion paper specifies 32 GB V100 and 48-core host. [unverified] Exact run counts/timeouts beyond figure details.

## Limitations / caveats
Our assessment: an oracle model prefix is not a normal CDCL trail; results do not establish practical prefix generation or global laws about redundancy.

## Relevance to this project
Tests the boundary between strong logical clauses and detrimental numerical objectives.

## Reproduction idea
Compare oracle prefixes, real CDCL prefixes and random same-length prefixes at equal GPU budget; continue only if operational prefixes beat random and baseline CPU search end-to-end.
