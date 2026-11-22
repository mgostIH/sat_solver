# NeuroCore

## Citation
Selsam and Bjørner, [Guiding High-Performance SAT Solvers with Unsat-Core Predictions](https://arxiv.org/abs/1903.04671), SAT 2019, revised arXiv v7. [Code](https://github.com/dselsam/neurocore-public), HEAD `b9f9040827544483049f31dada95ab8722955f8b`.

## Problem
Provide global but infrequent learned branching guidance without replacing complete CDCL.

## Method
Create supervised UNSAT core labels by solving decimated formulas and extracting proof-used clauses. A sparse clause×literal matrix drives four message-passing rounds with d=80 clause/literal embeddings and MLP updates; concatenate opposite literal embeddings, project to variable logits. Periodically query on original clauses and size-sorted learned clauses under a 10-million-cell cutoff; softmax logits at temperature 0.25, scale scores, replace EVSIDS and rebuild heap. Ordinary conflict bumps subsequently resume.

## Claims
§5: MiniSat solves 205 vs 187 and Glucose 206 vs 186 SATCOMP-2018 instances at 5000 s; scheduling set +20% Glucose. Revised §5 ablation: random refocusing matches NeuroCore on SATCOMP-2018, undermining attribution of that gain to learned signal.

## Evidence & setup
400 SATCOMP-2018 problems; 8 × 64-core machines and 20 remote GPUs, inference wall time added but network transfer excluded; training on 150,000 subproblems, 20 GPUs under an hour. Scheduling set includes training subproblems.

## Limitations / caveats
Our assessment: no learned advantage established over random refocus on broad competition set; network overhead omitted and training/test dependence in scheduling.

## Relevance to this project
Critical control design for any learned guidance: random and conventional refocusing baselines.

## Reproduction idea
On held-out instance families compare no refocus, seeded random and learned score with full latency and fixed CPU budget; continue ML only if it consistently beats random.
