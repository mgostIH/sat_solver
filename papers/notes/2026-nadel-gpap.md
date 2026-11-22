# GPAP / Gpap-S

## Citation
Nadel, Shalmon and Strichman, [SAT Sampling at Scale via GPU-based Boolean Constraint Propagation](https://arxiv.org/abs/2610.28805), 2026. [Repository](https://github.com/yogevshalmon/gpap), observed HEAD `e61738731445a874e8b460c9009cd459849d1cde`; [OpenCL documentation](https://github.com/yogevshalmon/gpap/blob/main/docs/OPENCL.md).

## Problem
Propagate many partial assignments over one shared formula; use it to obtain valid samples, particularly for rare circuit targets.

## Method
Store occurrence lists once. Each job owns assignment bitmap, trail and one 32-bit packed counter/sum per nonbinary clause. For falsified literal l, atomically subtract `1 + (index(l)<<r)`: old count 2 yields the remaining literal via the modular sum; old count 1 signals conflict. Atomically set literal bits and enqueue newly implied literals; propagate to fixpoint or discard conflicting trajectory. Warp lanes cooperate on occurrence lists; binary clauses avoid per-clause words. Per-job bytes approximately 4m + 2n/8 + 4n (§4.2).

## Claims
§6: steady-state sampling is 2.2–18.7× faster than selected GPU samplers on their original targets, and 83.4–1571× CMSGen depending on set; end-to-end vs CMSGen is 31–494×, excluding output transfer. Barbarik accepts all 65 retained test instances. These are sampling results, not single-instance SAT/UNSAT speedups.

## Evidence & setup
§6: 11 ISCAS-85 and 30 sequential circuits, original and reachable rare targets, NVIDIA L4 24 GB and one Intel Xeon 2.2 GHz core for CMSGen; 60 s sampling budget, 1200 s initialization allowance for GPU gradient baselines. Gpap-S median of three seeds; gradient baselines one run. Barbarik used an RTX 4080 laptop GPU.

## Limitations / caveats
Our assessment: discarded conflicting paths do not prove UNSAT; packed layouts restrict variable count and maximum clause length. Backend docs: OpenCL offers batched assumption checks, probing and entailed-clause mining through C ABI; sampling and device-pointer trajectory APIs are refused. Explicitly cap OpenCL VRAM; validate on the actual device.

## Relevance to this project
Exact GPU probing behind a CPU rechecking boundary is appropriate for incremental workloads.

## Reproduction idea
Compare batched GPU assumptions against CPU watched-literal BCP, recheck all conflicts and mined clauses, sweep batch/VRAM and include upload costs; continue if end-to-end probing improves downstream solve time.
