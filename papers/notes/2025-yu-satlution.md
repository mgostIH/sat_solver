# SATLUTION

## Citation
Yu, Liang, Ho and Ren, [Autonomous Code Evolution Meets NP-Completeness](https://arxiv.org/abs/2509.07367), 2025.

## Problem
Evolve complete solver repositories rather than isolated heuristic functions with LLM agents.

## Method
Seed five SAT Competition 2024 C/C++ codebases. Planning and coding agents propose/edit code, build and run 115 small tests, validate SAT models and DRAT proofs, then evaluate on the 2024 competition set. Discard failing challengers, use runtime/PAR-2 feedback to select champions and update static/dynamic rules and lineage. No portfolio or multi-threading in evolved solver.

## Claims
§2: on their 2025 evaluation, evolved solvers solve 347, 345, 344 vs 334 and 331 for the 2025 gold and silver entries; score rankings use the authors' evaluation hardware, not official competition participation. The gold solver AE-Kissat-MAB is itself LLM-evolved (AESAT §5), so calling both 2025 winners human-written is false.

## Evidence & setup
2024 benchmark used in evolution, 2025 benchmark held out as claimed; 5000 s competition timeout. §3 describes 800 CPU nodes for distributed evaluations and 70 evolution cycles. Authors provide human-written guardrails and evaluators.

## Limitations / caveats
Our assessment: test/proof checks are not a universal correctness proof, and repeated benchmarking risks overfitting. Costs and infrastructure exceed typical individual-project resources.

## Relevance to this project
Use independently checked models/proofs and untouched test sets before considering automated search over solver changes.

## Reproduction idea
Manually evaluate a few isolated heuristic patches under strict correctness gates and family-disjoint validation; stop if holdout gains do not exceed noise and CPU cost.
