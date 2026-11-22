# TurboSAT

## Citation
Dai, Yu, Krishnamani and Khailany, [TurboSAT: Gradient-Guided Boolean Satisfiability Accelerated on GPU-CPU Hybrid System](https://arxiv.org/abs/2511.07737), 2025.

## Problem
Explore promising SAT assignments on GPU and refine them using CPU CDCL.

## Method
Encode clauses as sparse C×2V binary matrix P and N assignments as 2V×N matrix A; R=PA counts satisfied literals. Optimize real weights binarized with a straight-through estimator, smooth-min clause counts and AdamW. At >99% clauses satisfied, choose k=max(20,0.01% V) lowest-gradient-magnitude variables as partial assignments and launch independent CPU CaDiCaL workers. An exhausted candidate does not establish global UNSAT.

## Claims
§I/V: selected SAT Competition instances show up to >200× end-to-end speedup vs CaDiCaL; the paper reports 258.08× on x9-11053, not a universal result.

## Evidence & setup
§V: DGX GB200 node, Blackwell GPU and Grace CPU, PyTorch 2.2, CaDiCaL 1.9.5, SAT 2024 satisfiable instances, 7200 s timeout; paper states up to two GPUs and 141 CPU threads, introduction describes one GPU instance and 100 threads.

## Limitations / caveats
Our assessment: much host parallelism and GPU acceleration vs a sequential baseline; no UNSAT guarantee from the proposed SAT-only path. Dense C×N temporaries can dominate memory.

## Relevance to this project
Natural asynchronous phase/model adviser if bounded and independently verified.

## Reproduction idea
Compare sparse clause gradients against CPU probSAT and random phase hints with one GPU, equal host cores and total time; continue only on families with net verified-model or solve-rate gains.
