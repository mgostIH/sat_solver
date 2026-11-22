# AESAT

## Citation
Luo et al., [Bridging LLMs and SAT Solving: Automated Evolution of High-Performance Heuristics](https://www.ijcai.org/proceedings/2026/257), IJCAI 2026. [Code](https://github.com/FSQH-dh/AESAT), HEAD `6c9fa385dc59ab3775388eea44ace878c2aefe88`.

## Problem
Optimize selected SAT solver heuristic functions with LLM-guided evolutionary search.

## Method
Generate a population of natural-language heuristic variants. For each, ask models for small neighbors and C implementations, run the solver on training instances, retain low PAR-2 variants, and track ancestry. Combine promising pairs by LLM crossover; rank by a weighted fitness including baseline-relative PAR-2, model-assessed novelty and randomness, preserve the best, periodically revise prompting tips from history. Case study evolves the UCB selection between VSIDS and CHB in Kissat-MAB.

## Claims
§5: AE-Kissat-MAB won the 2025 main and SAT tracks. Authors report one returned function per 30–40 h at roughly $0.50 and 46% of training-beating UCB functions also beat baseline on full datasets. UCB-sc2025 solves 341 vs 335 for baseline on their 2025 rerun (Table 1).

## Evidence & setup
§5: AMD EPYC 9654; 60 training instances sampled from SAT Competition 2024; 400 instances per 2022–2025 dataset, 5000 s timeout. Models GPT-4.5, Claude 3.7, DeepSeek-R1; population 20. Competition results differ from authors' rerun counts.

## Limitations / caveats
Our assessment: complex generated functions may be opaque or mislabeled mathematically; training overlap with 2024 evaluation requires genuinely held-out families. Cost claim is not necessarily total compute cost.

## Relevance to this project
Localized, audited heuristic search with proof/model gates is more feasible than full-repository evolution.

## Reproduction idea
Try a small fixed set of MAB schedules without LLM generation first, evaluate held-out families vs original MAB with identical budget; stop if gains are not robust.
