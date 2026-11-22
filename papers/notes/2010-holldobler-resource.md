# Hölldobler, Manthey and Saptawijaya — Improving Resource-Unaware SAT Solvers (LPAR 2010)

**Citation.** Steffen Hölldobler, Norbert Manthey, Ari Saptawijaya, LPAR 2010, LNCS 6397, pp. 519–534, [doi:10.1007/978-3-642-16242-8_37](https://doi.org/10.1007/978-3-642-16242-8_37). The exact full text was not accessible; the following is limited to the [institutional abstract](https://scholar.ui.ac.id/en/publications/improving-resource-unaware-sat-solvers/) and the distinct, independently archived two-author POS paper below.

**Problem.** Improve resource utilization in a CDCL solver without changing its search path.

**Method.** Sample CPU cycles, stall cycles, L2 hits and misses on industrial SAT Competition 2009 instances; apply cache-conscious implementation changes. The related POS paper analyzes compact clause representations, prefetching, and deferred watch-list compaction.

**Claims.** The LPAR abstract reports up to 83% combined speedup, 60% average speedup on its benchmark, and 20% average runtime improvement in MiniSAT 2.0. The source uses “speedup” without enough available detail to infer the exact ratio or aggregation; do not reinterpret it as a universal or verified runtime reduction.

**Evidence & setup.** LPAR's abstract specifies a subset of industrial SAT Competition 2009 and sample-based profiling; detailed LPAR setup and tables were inaccessible. The separately published POS study ([PDF](../2010-manthey-resource-usage.pdf), Sections 3–5) uses 40 baseline-solvable industrial instances, an AMD Opteron 285, HPCToolkit/PAPI, and reports a best combined configuration at 39.7% of baseline total cycles. Do not treat POS numbers as the LPAR experiment's tables.

**Limitations / caveats.** Exact LPAR article PDF not obtained; abstract-level account, selected old hardware and workload. The POS selection excludes instances the basic solver did not solve within 45 minutes, limiting generality. Some compression experiments improved no runtime despite reduced storage.

**Relevance to this project.** Co-locate clause headers and literals, compact watch lists in one pass, and reuse conflict-analysis buffers where profiling supports it; avoid assuming compression helps without measurement.

**Reproduction idea.** Isolate each implementation change while preserving propagation and watch order. Compare baseline and combined changes on the same inputs; report full benchmark coverage, cache misses, stalls, memory, elapsed time, and search counters.
