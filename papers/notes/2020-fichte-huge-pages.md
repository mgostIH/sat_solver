# Fichte, Manthey, Stecklina and Schidler — Towards Faster Reasoners By Using Transparent Huge Pages (CP 2020)

**Citation.** Johannes K. Fichte, Norbert Manthey, Julian Stecklina, André Schidler, CP 2020, LNCS 12333, pp. 304–322, [doi:10.1007/978-3-030-58475-7_18](https://doi.org/10.1007/978-3-030-58475-7_18); [author manuscript](../2020-fichte-huge-pages.pdf).

**Problem.** Watched-literal propagation touches dispersed clauses and watch lists, placing pressure on address translation even when CPU caches are optimized.

**Method.** Patch glibc 2.23 to align allocations and advise Linux to use 2 MiB transparent huge pages (THP), activated per process; compare the same linked solvers with THP enabled versus disabled. Huge pages increase TLB coverage, not cache-line size.

**Claims.** Performance-counter samples attributed approximately 90% of TLB misses to unit propagation in MiniSat and Glucose 4.2.1 (Section 3.1). Table 2 reports aggregate runtime savings for common-solved SAT instances from 4.76% (Lingeling) to 18.70% (Glucose), and substantially fewer TLB load misses; this is an experiment-specific result, not a guaranteed solver speedup.

**Evidence & setup.** Section 5: RHEL 7.4, Linux 3.10, dual Xeon E5-2680v3, 64 GB RAM, at most five solver processes per node, 900 s and 8 GB per instance. Table 2 excludes instances not solved in both configurations; timeouts and full-suite outcomes must be considered separately.

**Limitations / caveats.** THP is a kernel allocation hint, not guaranteed huge-page backing; fragmentation, compaction cost, resident memory, OS defaults and CPU architecture matter. Modified glibc results do not imply the same effect for Rust allocators or this workstation. Preprint and published edition can differ.

**Relevance to this project.** Translation locality is distinct from cache-line locality; later consider an opt-in arena/OS policy experiment, not a default dependency on a patched system libc.

**Reproduction idea.** Compare identical binaries and benchmarks with controlled THP policies, recording actual huge-page backing, dTLB misses/page walks, RSS, page-fault and compaction behavior, total runtime and timeouts; repeat on cold and warmed systems.
