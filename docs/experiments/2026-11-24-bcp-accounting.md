# CaDiCaL-style deferred propagation accounting

Extension to the hour experiment, ending by 20:22 local. `c87b8cb`, default CLI. CaDiCaL 3.1.0 `src/propagate.cpp:231–238,462–476` explicitly accumulates work in local variables and counts dequeued literals from the propagation cursor delta. Our `Solver::propagate_inner` updates four global statistics in the propagation loop; none is read inside it. This is a representation experiment, not an inference or heuristic change. Preserve exact cumulative work, conflict handling, every non-time output and proof bytes. Check limited lucky propagation separately: its search statistics are rolled back on every exit. No new flags.

Arm A: adopt deferred accounting; arm B: specialize the default linear replacement scan separately from the opt-in saved-position scan, dispatching outside the hot loop. Test A and B separately against a same-worktree unmodified executable and a twin. Use the same 3 propagation-heavy instances, 5 renamings, 4 alternating repeats at 10,000 conflicts as the prefetch/PGO screen. Cost CPU 15 sequentially; upload no profiles. Decision fixed before running: same cutoffs (median paired wall AND cycles ≤0.98, every family median ≤1.05, beat baseline twin spread, identical non-time output); if both pass select the lower pooled wall ratio, no unmeasured combination. Confirm a passing arm on 40 unchanged SpeedCensus seed-1 inputs vs baseline and twin, all 20 s including timeouts. Require complete-solve geometric time ratio ≤0.98 against each twin and no worse pooled PAR-2 to claim the effect on this broader panel. Keep only an arm with passing correctness gates and reproducible throughput evidence. If both fail, record that and discard the source changes.

## Decision: discard both variants

Ryzen 9 9950X, rustc 1.100.0 release. Same `perf stat` command, statuses and comparison rule as [the first screen](2026-11-24-propagation-hour.md), rotating `base,deferred,twin,cursor` instead. SHA-256 plain/twin `86b86cd024f2669a52331ba1f608a14158164c1f2d85f84f7f2522f9ca1dde56`, deferred `346e93ac9072d37a3b0fc33bd74ea1fabd9fe1c95f112a76ac943de9470649be`, cursor `10aabd7f9b7c89ff0e90f3fbdcbde142b0baa58c5868cf3fdfa3413052f7500b`. 240 runs: 48 model-verified SAT, 192 UNKNOWN. Non-time output matched across builds and repeats on all 15 input copies.

| Arm / base, within-pair medians | FPGA-routing wall | Graph-xorsat wall | Scheduling wall | Pooled wall | Pooled cycles | Pooled instructions |
|---|---:|---:|---:|---:|---:|---:|
| Deferred accounting | 1.019 | 1.037 | 1.036 | 1.036 | 1.040 | 1.019 |
| Specialized linear scan | 1.011 | 0.982 | 1.005 | 0.986 | 0.982 | 0.981 |
| Identical twin | 0.997 | 1.000 | 0.965 | 0.998 | 0.999 | 1.000 |

CaDiCaL's counter policy was slower here; the special case for linear scans improved the median but missed both 2% lines. There was substantial within-family noise on scheduling (twin 0.965); neither gets a complete-solve or proof lane. Implementation of deferred: compute dequeued count from `qhead` delta before conflict queue discard, keep long visits, replacement probes and saturating visited-watch counts local until return. Implementation of specialized: dispatch once at `propagate_inner` to a const-generic `SAVED` parameter, with clause widths and scan order unchanged.

Clean baseline compile + staging 12.46 s; incremental candidate builds 8.59 s and 8.85 s. Measurements 226.82 s elapsed / 225.17 s aggregate user+system CPU including driver. Solver-command wall s: plain 57.06, twin 55.77, deferred 58.14, specialized 55.75. These 15 inputs and load are not a coverage or generality claim. [Raw records](2026-11-24-bcp-accounting.jsonl); original `runs/2026-11-24-bcp-accounting.jsonl`.
