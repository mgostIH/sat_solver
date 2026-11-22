# Dal Palù, Dovier, Formisano and Pontelli — CUD@SAT (2015)

## Citation
Alessandro Dal Palù, Agostino Dovier, Andrea Formisano and Enrico Pontelli, “CUD@SAT: SAT Solving on GPUs,” Journal of Experimental & Theoretical Artificial Intelligence (2015), [doi:10.1080/0952813X.2014.954274](https://doi.org/10.1080/0952813X.2014.954274). The archived [PDF](../2015-dalpalu-cudasat.pdf) is an author draft dated 9 July 2014.

## Problem
Explore GPU data parallelism for unit propagation and task parallelism for DPLL search, including their interaction with learning, rather than claim a state-of-the-art competitive solver (§§1, 4–5).

## Method
- Mode 0 runs the authors' prototype on the CPU; mode 1 keeps search on the host and offloads parallel clause scans for each propagation step. The host iterates to the propagation fixpoint. GPU threads examine groups of clauses for satisfied, conflicting or unassigned status and reduce candidate results within blocks; the host merges block results. Formula data reside on device, assignments are transferred, and learned clauses are incrementally synchronized (§§4, 4.1).
- Mode 2 instead runs upper-tree search and propagation on the host, filters the residual formula, and delegates lower-tree DPLL to GPU threads. Blocks and threads fix different initial variables and each thread runs iterative DPLL with its own stack and sequential propagation. Mode 3 combines modes 1 and 2 but is not used in the main tests (§§4, 4.2).
- A separate device-resident version places propagation, tree control and learning on the GPU in distinct kernels, synchronized by the host; learning itself uses one block and one thread. Variants also explore local thread learning and watched literals (§§5.4–5.5).

## Claims
- **GPU literature row 19 verdict: confirmed with important workload and baseline qualification.** Section 5.1/Table 1 reports about 15× for mode 1 versus mode 0 on machine U: 232.42/15.82 = 14.69× at 4,096 replicated copies of `hole6`. This compares complete prototype runs using GPU clause-scan propagation versus the authors' sequential CPU scan, not a modern watched-literal propagator or a general SAT speedup. The other reported maximum-size ratios are 111.96/11.44 = 9.79× on F and 80.49/9.02 = 8.92× on A. The paper reports roughly 4× average on medium-size instances (§5.1).
- For a different workload, GPU search-tail mode 2 takes 29.36 s versus 1,116 s on CPU for `x1_24.shuffled07`, about 38× with tuned parameters (§5.2, Table 2). This is not the propagation speedup.
- The learning experiment on U reports 1.0–8.9× for CPU search/learning with GPU propagation versus CPU-only, and 1.3–9.4× for GPU-resident search/learning and propagation versus CPU-only (§§5.3–5.4, learning-results table on p. 15). The authors state these instances take under a second in state-of-the-art solvers (§5.3).

## Evidence & setup
Section 5 uses a preliminary prototype without host-level concurrency: U is AMD Opteron 270 2.01 GHz plus NVIDIA GeForce GTS 450 (192 cores); F is Xeon E55645 2.4 GHz plus Tesla C2075 (448 cores); A is Intel i7 3.4–3.7 GHz plus GeForce GTX 560 (336 cores). Table 1 replicates the same unsatisfiable 133-clause, 42-variable pigeonhole formula up to 4,096 times to increase scan work without changing propagation results. GPU timing includes initial host/device overhead (§5.1). Section 5.2 uses SATLIB and SAT competition cases and selects best search parameters for its displayed excerpts.

## Limitations / caveats
The propagation stress test deliberately duplicates clauses; it is not a representative independent-instance workload. Small formulas lose to GPU overhead (Table 1). The baseline is a simple linear scan, not an optimized CPU CDCL watched-list implementation; the authors explicitly do not claim to compete with modern solvers (§§1, 5.3). Their separate per-thread watched-literal mode 2 experiment yields negligible speedup versus its sequential version, with per-thread memory limits (§5.5); that is not a mode 1 watched-BCP comparison. Hardware, platform and search parameters differ across machines.

## Relevance to this project
[INFERENCE] The planned G1 kernel targets batched exact clause evaluation/propagation on an RX 9070 XT via HIP, not CUD@SAT's single-assignment CUDA scan or its GPU DPLL tail. Its transferable lesson is to amortize launch, synchronization and transfer costs while preserving exact clause, unit and conflict outcomes; the historical 15× does not predict G1 performance. Compare end-to-end wall-clock against CPU-only on the same CPU thread budget, including GPU orchestration and transfers.

## Reproduction idea
[INFERENCE] First reproduce the replicated-hole scan and timing crossover, distinguishing kernel-only from transfer-inclusive results. Then evaluate G1 on held-out real formulas and batched partial assignments against an optimized CPU-only exact propagation baseline with equal host thread budget. Check all outcomes against CPU propagation, measure useful completed assignments, memory and full wall-clock, and reject a GPU configuration that wins only on kernel time.
