# Is the allocator a better lever than individual copies?

The load profiles in [the input experiment](2026-11-24-clause-loading.md) showed substantial `realloc`/copy time, while changing individual copies didn't meet the retention rule. Factoring also allocates many small vectors and trees. A system allocator can change placement, fragmentation, and reallocation without changing the solver. Compare two *already installed*, unmodified allocator runtimes to Fedora's default on exactly the same release executable. No global environment change, dependency or change to the solver default.

Pre-registered before running: **all 40 seed-1 SpeedCensus development instances**, 20 s complete solves, a single worker pinned to CPU 15, rotated arm order per instance in one `sat-bench run`; G3 and other single-worker diagnosis may be active. Arms: plain, identical plain twin, jemalloc 5.3.0, gperftools tcmalloc-minimal 2.18.1. Every command uses the same `/usr/bin/env` launcher for symmetry and the same pinned `c87b8cb` default CLI, changing only the child's `LD_PRELOAD`. Compare solved counts and SAT/UNSAT/combined PAR-2 on the labelled full cohort including timeouts. A candidate earns recommendation only if geometric-mean wall ratio on commonly solved cells is ≤0.98 versus *both* plain controls, aggregate PAR-2 no worse than the slower twin, solved count at least the lower twin, and each SAT/UNSAT common-solve time ratio ≤1.03 against each control. No broad or machine-independent claim. For a qualifying runtime, confirm non-time stdout identity on the separate three-family 5-copy fixed-horizon panel, check models/proofs on the generated suite, and check direct process memory on large inputs before recommending it. Ignore fork-harness RSS for that comparison. Otherwise publish the negative result, no wrapper or allocator dependency. No HEAP/allocator tuning.

## Complete-solve panel

| Arm | SAT /22 | UNSAT /18 (unchecked) | All /40 | SAT PAR-2 s | UNSAT PAR-2 s | All PAR-2 s | Common-solve geo vs base / twin |
|---|---:|---:|---:|---:|---:|---:|---:|
| glibc | 19 | 18 | 37 | 11.079 | 4.971 | 8.331 | 1.000 / 1.028 |
| glibc twin | 16 | 18 | 34 | 13.984 | 4.867 | 9.882 | 0.973 / 1.000 |
| jemalloc | 18 | 18 | 36 | 12.148 | 4.745 | 8.817 | 0.954 / 0.978 |
| tcmalloc-minimal | 18 | 18 | 36 | 11.984 | 4.965 | 8.826 | 0.988 / 1.016 |

Baseline twins flipped three SAT statuses (hamiltonian `bbfed897`, rbsat `2a1eb785`, sorting-networks `000a41cd`), all solved only by the *first* twin. PAR-2 and solved count cannot rank these runtimes reliably from this run; a promotion gate with the two-status twin tolerance would reject it. SAT/UNSAT common-solve time ratios relative to the first baseline: jemalloc 0.973/0.935, tcmalloc 0.955/1.023; relative to the second: 1.000/0.959 and 0.979/1.049. Jemalloc passed this exploratory filter by its prespecified lines and qualified for identity, proof and RSS checks; tcmalloc did not. The most consistent candidate benefit was on the 18 commonly solved UNSAT timing cells, not coverage. This panel was run under G3 load, not an idle speed claim.

`/usr/bin/env` SHA `24cbe922cfb0d4a7cacaadba1ae75658d407bf245c70842dee65a71d16f14b7b` is the launcher recorded by `sat-bench`, **not** the actual solver. All arms executed `/tmp/sat-hour-c87b8cb/solver` SHA `de55954cf0247d20b5de21ae62e16367ea6fa873d2a61162a2245e6e383bc912`. glibc 2.44-2.fc45; jemalloc library SHA `93026c1c06c77f91ce86ceda41ba40820138aa5b3f76381877bfd1e126f469fc`, tcmalloc-minimal `4555bc9c644440b6ba4be82988e55186f33e7e6787166f7a5f39b8f7574b8810`. `LD_DEBUG=libs` confirmed initialization of each library when invoking the solver. CPU 15 was pinned but the SMT sibling was not reserved.

```sh
D=/tmp/sat-hour-c87b8cb
taskset -c 15 "$D/bench" run \
  --solver "base=/usr/bin/env -u LD_PRELOAD $D/solver {input}" \
  --solver "jemalloc=/usr/bin/env LD_PRELOAD=/lib64/libjemalloc.so.2 $D/solver {input}" \
  --solver "base-twin=/usr/bin/env -u LD_PRELOAD $D/solver {input}" \
  --solver "tcmalloc=/usr/bin/env LD_PRELOAD=/lib64/libtcmalloc_minimal.so.4 $D/solver {input}" \
  --instances /tmp/SpeedCensus/copy1 --timeout 20 --jobs 1 --tag allocator-panel \
  --out runs/2026-11-24-allocators.jsonl
```

[Raw records](2026-11-24-allocators.jsonl). Invocation 1,095.12 s elapsed, 1,085.44 s aggregate process CPU. Solver wall s by arm: glibc 273.28, twin 275.33, jemalloc 272.70, tcmalloc 273.08. Equal numbers of expensive timeouts can make a common-solve improvement hard to see in worker time.

### Broader replication, fixed before starting

The noisy single-worker twins are insufficient for a recommendation on their own. The invalid G3 confirmation released the machine lock. Use two complete dev-race copies (seeds 1000/1001, 292 inputs each; not the seed-1 selection), one invocation per copy, 20 s, 13 workers, arms plain/identical twin/jemalloc only. Pin the *whole invocation* to distinct physical CPUs 0–12, excluding the SMT siblings and the cores assigned to single-process work. Preserve all timeouts and compare equal resource allocations inside each invocation. This is a throughput replication, not a search-default gate. Require valid twins by the existing two-late-flips rule on both copies; pooled common-solve time ratio ≤0.98 against each twin, SAT and UNSAT both in the favorable direction, pooled PAR-2 ≤1.02× the better baseline and solved count within one of the lower twin or better. If the wider panel fails, no recommendation from the first panel alone. Do not add more allocators or change tuning.

### Identity and memory

All 18 fixed-work input pairs had identical non-time stdout including status, counters and any SAT model (10k conflicts on the three propagation families × five renamed copies; `--tick-limit 1` on three large load cases at seed 13). Direct GNU-time `ru_maxrss` is for the actual solver child, not `sat-bench`'s pre-exec image. Median jemalloc/glibc RSS ratios: FPGA 1.229, graph-xorsat 1.239, scheduling 0.955; on the additional large inputs, relational-dependencies 0.928 (85,880 vs 92,504 KiB), PHNF 1.243 (70,240 vs 56,488 KiB), sorting-networks 1.182 (91,848 vs 77,696 KiB). Memory can go **up about 24%**; no benefit is free or universal here. [Raw direct measurements](2026-11-24-allocator-rss.jsonl), `runs/2026-11-24-allocator-rss.jsonl`. Command `taskset -c 15 /usr/bin/time -q -f '%M %U %S' env [LD_PRELOAD=...] BIN [CAP] CNF`. A GNU-time diagnostic for SAT exit 10 initially tripped the timing parser after six completed rows (7.18 s); fixing it and resuming only the unfinished rows took 20.26 s.

Generated smoke suite (29 inputs, 20 s solver, 120 s canonical proof checker): jemalloc and pinned Kissat each produced 16 verified SAT models and 12 verified UNSAT proofs, with the same timeout on Tseitin v100. No wrong answers or disagreements. Included the separate blocker experiment in the same serial invocation: total 142.70 s elapsed, 142.04 s aggregate CPU; for jemalloc 33.34 solver-worker s plus 16.68 checker s. [Proof lane records](2026-11-24-hour-generated-proofs.jsonl), `runs/2026-11-24-hour-generated-proofs.jsonl`.

## Replication verdict: no allocator change

| Pooled, 2 × 292 at 20 s | SAT /298 | UNSAT /286 (unchecked) | All /584 | SAT PAR-2 s | UNSAT PAR-2 s | All PAR-2 s |
|---|---:|---:|---:|---:|---:|---:|
| glibc | 234 | 265 | 499 | 11.045 | 4.800 | 7.987 |
| glibc twin | 233 | 266 | 499 | 11.093 | 4.718 | 7.971 |
| jemalloc | 233 | 266 | 499 | 11.078 | 4.675 | 7.942 |

Per-copy totals glibc/twin/jemalloc: 253/252/252, then 246/247/247. Twins valid: one difference each, completed at 19.287 and 19.468 s. Jemalloc common-solve geometric time ratios relative to glibc/twin were **0.98184 / 0.98010**, favorable for both SAT (0.98226/0.98172) and UNSAT (0.98147/0.97869). Those unrounded ratios miss the preregistered ≤0.98 requirement. The generic non-inferiority result does not supersede that stricter allocator-specific criterion. No gain in pooled solved count; keep ordinary glibc, no new dependency or system-wide `LD_PRELOAD` setting.

Two queue jobs `scripts/queue.sh add 2 jemalloc-hour-s$seed taskset -c 0-12 "$D/bench" run ... --jobs 13 --timeout 20 --instances /tmp/sat-bench-scr/s$seed`, using the same three surviving arm templates shown above in the order base/twin/jemalloc. From launch of the first copy to the final record of the second: **11m49s**, 8,859.33 solver-worker s (~2.46 h), 1,752 runs. No checker time in these timing jobs. Exact commands per row: [raw replication archive](2026-11-24-jemalloc-wide.tar.xz), `runs/2026-11-24-jemalloc-s{1000,1001}.jsonl`.
