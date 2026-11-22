# Accelerated Fourier SAT

## Citation
Christopher and Gretton, [Accelerated Fourier SAT: Fully Realising a GPU-based Pseudo-Boolean SAT Solver](https://arxiv.org/abs/2606.06641), 2026; archived full [manuscript](https://raw.githubusercontent.com/cjchristopher/accelerated-fourier-sat/main/papers/afsat_pb_solver.pdf). [Code](https://github.com/cjchristopher/accelerated-fourier-sat), HEAD `405b96d9aa55ec119124dce3ccdae569185a632e`.

## Problem
Support heterogeneous symmetric constraints in a practical, batched GPU continuous local search.

## Method
Parse CNF or hybrid PB; precompute degree-indexed Walsh coefficients, build conjugate-symmetric DFT matrices and defer integer coefficient division. JAX JIT compiles a batched objective and autodiff gradient. Independent projected gradient descents use line search and clamp to [-1,1]; gradient-mask fixed partial-assignment variables and stop at convergence or step limit. Check each decoded solution exactly.

## Claims
§3.5: inverse DFT cancellation yields exploding/vanishing gradients at length ≥48 in near-aligned cases, despite FP64. §4.2: throughput can decrease as batches grow; authors hypothesize cache effects. §4.1 claims lower memory and improved or equal performance vs FastFourierSAT on two replicated families.

## Evidence & setup
§4: Gadi V100 32 GB, four GPUs/node, 48-core Xeon, 192 GB RAM. Cardinality and parity-with-errors, 500 s plots; best of several runs after cache/compilation warmup (§4.1), so report cold separately.

## Limitations / caveats
Our assessment: length ~50 is a limit of this DFT route for affected inputs, not all possible cardinality methods. Incomplete; warm-best favors peak results over operational latency.

## Relevance to this project
Batch sizing, numerics and partial-assignment hooks directly constrain 8 GB implementation.

## Reproduction idea
Sweep batch size and length 8–64, compare FP32/FP64 gradients to high-precision CPU and record cold/warm wall time and memory; stop DFT path if error or cost grows before useful throughput.
