# Heterogeneous Synergy: Fusing SAT Solvers and GPU Simulation for CEC

## Citation
Yang Sun, Tianji Liu, Martin D. F. Wong and Evangeline F. Y. Young, ICCAD 2026, 8 pages, [doi:10.1145/3831252.3834152](https://doi.org/10.1145/3831252.3834152). `papers/2026-sun-heterogeneous-cec.pdf` (author's copy).

## Problem
The GPU cut-simulation engine of Liu and Young (2025) stalls on pairs without a compact common cut or with satisfiability don't-cares at the cut, and then hands the whole remaining miter to a sequential SAT checker.

## Method
One loop over the miter with three provers that simplify it for each other.

- GPU: level-wise cut generation and exhaustive local truth-table checks, as in the 2025 paper.
- CPU: 16 SAT solver threads. In *cooperative* mode they receive, level by level, exactly the pairs for which no usable common cut was found; in *competitive* mode (entered after a pass without a new equivalence) they receive all pairs while the GPU continues.
- *Iterative sieving*: the per-pair conflict limit starts at 1 and doubles only when undetermined pairs outnumber resolved ones, so cheap proofs across the whole miter come first.
- *Adaptive resynthesis*: after three passes without progress the AIG is rewritten (GPU resubstitution) and the flow restarts; a new structure gives new cuts.
- Soundness rule: a local simulation match proves equivalence; a local mismatch is never a refutation and goes to SAT.

## Claims
Geometric-mean speedups of 12.3 over ABC `&cec`, 47.8 over a commercial checker on 16 threads and 3.2 over the 2025 engine; all ten cases solved without an external checker.

## Evidence & setup
Ten enlarged EPFL/IWLS designs, Xeon Platinum 8369B with 16 solver threads and an A100 with 80 GB. Ablation against the 2025 engine: basic coupling 1.53, with resynthesis 2.29, with sieving 2.40, both 3.19; without the voter case 1.72 / 1.91 / 2.04 / 2.22. The baselines ABC and the 2025 engine are single-threaded on the SAT side.

## Limitations / caveats
- Resources are not matched: 16 CPU threads plus an 80 GB data-centre GPU against one ABC thread. By this project's rule the comparison supports no GPU claim.
- One outlier (voter) carries much of the mean, as the authors' own nine-case numbers show.
- AIG only, equivalent pairs only in the main table, no proofs.

## Relevance to this project
The division of labour is the transferable part: hash or simulate what has a small common cut, send only the rest to SAT, and raise the SAT effort per pair gradually. Our kitten-based sweep does the opposite of the first point today, since it spends more than nine in ten queries on finding candidates. The restructuring step has a CNF analogue only if gates survive (before elimination). No GPU component is suggested by this paper at our instance sizes [INFERENCE].

## Reproduction idea
With a cut pass in place: let sweeping skip variables already merged by cuts and schedule only members of simulation classes that cuts left unresolved; compare sweep ticks per proved equivalence against the current schedule on miter `8fa68e4a` and the three crafted-cec instances.
