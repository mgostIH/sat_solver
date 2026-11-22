# GpuShareSat

## Citation
Prévot, Soos and Meel, [Leveraging GPUs for Effective Clause Sharing in Parallel SAT Solving](https://www.cs.toronto.edu/~meel/Papers/sat21-psm.pdf), SAT 2021. The related [arXiv manuscript](https://arxiv.org/abs/2012.03119) credits Prévot alone.

## Problem
Select learned clauses useful to particular workers in a parallel CDCL portfolio.

## Method
CPU workers export clauses and recent parent-of-conflict partial assignments. Store each variable's true/set masks for 32 assignments. For each literal update `oneUndef=(allFalse & !set) | (oneUndef & false)` and `allFalse &= false`; the union detects conflict or unit. First screen aggregates of related assignments, then exact members for positive groups. Return triggering clauses to the owner, who attaches them with watch/backtrack rules consistent with its current trail. GPU clause activity and deletion limit memory.

## Claims
SAT 2021 paper §1 reports 11 more instances than glucose-syrup and 19 more than P-MCOMSPS-STR with a different backbone. The related earlier arXiv paper reports 272 vs 250 and 594 million clause tests/s; these are different evaluations.

## Evidence & setup
SAT 2020 main, 5000 s, i9-9960X 16-core, 64 GB, Quadro P6000 24 GB; GPU solver 31 workers plus manager vs 32 CPU workers. Related arXiv manuscript §5.

## Limitations / caveats
Our assessment: reported parent assignments may be stale when clauses arrive; maintain trail/watch invariants.

## Relevance to this project
Asynchronous read-only screening is viable after implementing a CPU portfolio.

## Reproduction idea
Replay recorded assignment/clause streams on CPU bitsets vs GPU; check every trigger and measure transfer and downstream solved count; stop if screening overhead exceeds saved sharing cost.
