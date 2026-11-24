# Incremental phase-state experiment

## Hypothesis and protocol

On incremental calls, stale phase information may worsen the backbone tail; resetting it may hurt the long-refutation essentials trace. Compare V0 (retain), V1 (clear saved/target/best), V2 (retain phases and restart rephase scheduling at each later call), V3 (retain only if the set of assumptions is unchanged). Start 2026-11-24 10:46 CET; baseline `8c7d812`, Ryzen 9 9950X; 2.5-hour deadline. The decision gate, fixed before measurement: candidate total user instructions and maximum query conflicts no worse than the V0 three-repetition spread on **both** traces, and lower p95 on at least one, with 200/200 independent checks per trace. Three alternating repetitions, one solver process at a time, unlocked; wall time is secondary and subject to shared-machine interference. Nearest-rank query quantiles. SAT/UNSAT sequence must agree across all variants; exploratory UNSAT statuses are unchecked until independent proof verification.

## CaDiCaL 3.1.0 source findings

- New variables start with saved phase `opts.phase` (default 1) and zero/unset target and best (`tools/src/cadical/src/internal.cpp:144-149`, `options.hpp:185`). Assignment updates saved phases, including root and assumptions, except lucky-phase search (`propagate.cpp:122-145`). Decision selection uses forced, then target if enabled, then saved (`decide.cpp:123-161`); `target=1` defaults to stable only (`options.hpp:263`).
- There is **no blanket phase-array reset at the incremental solve boundary**. Return calls `finalize`, `reset_solving`, report (`internal.cpp:1044-1047`); `finalize` handles proof reporting rather than a phase reset (`internal.cpp:1206-1259`), and `reset_solving` clears termination only (`internal.cpp:1077-1092`). The SAT trail can remain until the next API operation; transition from SAT/UNSAT/inconclusive resets assumptions and related API state, not phase arrays (`solver.cpp:44-71`, `external.cpp:130-133`, `assume.cpp:517-530`). With default `ilb=0` (`options.hpp:158`), adding an assumption at nonzero level backtracks (`assume.cpp:9-13`), as does `already_solved` at the next solve (`internal.cpp:1050-1057`); backtracking updates target and best before unassignment (`backtrack.cpp:49-94`). Target/best and their high-water marks thus carry across calls, subject to normal updates, not a wholesale reset. For `ilb=1/2`, assumptions are sorted for retained-prefix reuse, with 1 limited to assumptions and 2 allowing the entire trail when none are supplied (`assume.cpp:569-631`).
- Target and best snapshots are updated from conflict-free trail high-water marks at backtracking; after a rephase and a later conflict target high-water resets, and best high-water resets only after best rephase (`backtrack.cpp:37-77`, `phases.cpp:14-22`). Rephase overwrites saved phases according to a schedule, copies saved into target, and retains a deferred reset marker until a subsequent conflicting backtrack (`rephase.cpp:111-129,372-392`). At each solve that reaches search initialization (not already-solved early exits), `lim.rephase` is reset to cumulative conflicts + `rephaseint`, both focused/stable schedule counters and `last.stabilize.rephased` reset; global rephase statistics and phase arrays are not reset (`internal.cpp:976-1010,575-579`). Next interval uses global `stats.rephased + 1` (`rephase.cpp:377-380`). When walk or nonstable walk is disabled, the first focused rephase after the first solve uses original rather than flipping (`rephase.cpp:315-322`); with defaults `walk=1` and `walknonstable=1` it instead flips (`rephase.cpp:340-344`, `options.hpp:306,314`). Other defaults: `rephase=1`, `rephaseint=1000`, `stabilize=1`, `stabilizeonly=0` (`options.hpp:213-214,236-238`).

## Scratch implementation and limits

`incrphase-variants.patch` is research-only, against `8c7d812`; it instruments cumulative conflicts at IPASIR solve and selects `INCR_PHASE=0,1,2,3`. V1 clears saved to initial and target/best to unset, including their high-water marks, before calls after the first. V3 compares sorted, deduplicated assumption literal sets (independent of order/duplicates); on a changed set it uses V1. V2 retains the arrays/high-water marks and resets our rephase limit and schedule index on later calls, using the lifetime rephase count for subsequent spacing. **V2 is a boundary-rule surrogate, not full CaDiCaL parity**: our rephase cycles, focused/stable state handling, target copying and backtracking semantics differ, and our scratch resets on every later call even where CaDiCaL skips search initialization. Consequently V2 results do not measure CaDiCaL's complete algorithm.

On both provided streams, no adjacent assumption sets are identical: bones has 458 queries, essentials 251, with zero unchanged transitions in each. Therefore V3 follows the same reset decisions as V1 on these streams; it cannot establish the value of retaining phases on equal sets.

## Reproduction and measurement

From the `8c7d812` checkout, apply `patch -p1 < docs/experiments/incrphase-variants.patch`, then `nice -n 10 cargo build --release -j 4 -p sat-ipasir --bin ipasir-replay --lib`. The resulting replay SHA-256 is `9f7dbdaff9b723843bc989a502de3a1eae9ba1e09ebce418880ac5b297e9d700`; the IPASIR shared library is `aa99302897e3dc237e9274d49a503d82933912d655b576ff495a98dd747b1898`. Trace hashes: bones `637e3021bef743d591234e37dfc8e35da91de58214621ae47e43ea3993d6f26b`, essentials `fab907c2f406c35f654e0fce498ef54baeeeebf36299c8f0ea0413de1017e476`. `perf stat -x, -e instructions:u -o /tmp/IncrPhase/perf-check.txt true` succeeded (169,980 instructions).

```sh
mkdir -p /tmp/IncrPhase
for trace in bones essentials; do
  for rep in 1 2 3; do
    for v in 0 1 2 3; do
      perf stat -x, -e instructions:u -o /tmp/IncrPhase/full.$trace.$rep.$v.perf \
        env INCR_PHASE=$v target/release/ipasir-replay docs/experiments/incrtraces-$trace.icnf \
        > /tmp/IncrPhase/full.$trace.$rep.$v.out 2> /tmp/IncrPhase/full.$trace.$rep.$v.err
    done
  done
done
```

Whole-process perf counts include parsing, reporting and instrumentation. The scratch replay additionally opens a Linux x86-64 hardware instructions event, user-only, and reads it around each IPASIR solve, reporting that delta as column 4. Per-query counts include timer/counter overhead and the conflict-counter print, but not trace parsing and clause additions. The simultaneous perf events can multiplex; the perf output records its running percentage. The conflict totals and per-query deltas come from cumulative `COUNTERS` lines. In every column below, query quantiles are computed within a replay and the range is over three replays, not a confidence interval. Latency is milliseconds and is sensitive to concurrent users. Raw logs: `/tmp/IncrPhase/full.*`.

### Backbone (458 queries)

The complete status sequences match in all 12 runs; these statuses are not by themselves an independent soundness check.

All 12 whole-process perf events reported 100.00% running time.

| Arm | Total instructions (billions, range) | Total conflicts | Query conflicts p50 / p95 / p99 / max |
|---|---:|---:|---:|
| V0 | 49.922701–49.922705 | 276,121 | 0 / 451 / 14,320 / 58,887 |
| V1 | 44.892485–44.892493 | 253,661 | 0 / 108 / 25,753 / 52,435 |
| V2 | 48.936292–48.936295 | 271,164 | 0 / 290 / 15,992 / 52,753 |
| V3 | 44.892378–44.892389 | 253,661 | 0 / 108 / 25,753 / 52,435 |

| Arm | Query instructions p50 / p95 / p99 / max (millions; three-run ranges) | Query latency p50 / p95 / p99 / max (ms; three-run ranges) |
|---|---|---|
| V0 | 0.396339 / 106.285865–106.285872 / 2,990.333634–2,990.333895 / 12,959.152519–12,959.152891 | 0.0321–0.0351 / 13.394–14.005 / 374.25–385.17 / 1,756.19–1,805.52 |
| V1 | 0.442002 / 29.007847–29.007850 / 5,274.938039–5,274.938399 / 8,982.681246–8,982.681890 | 0.0317–0.0438 / 3.548–4.532 / 638.80–681.47 / 1,092.73–1,150.06 |
| V2 | 0.445273 / 63.465108–63.465118 / 4,292.086567–4,292.087182 / 9,197.456418–9,197.456630 | 0.0328–0.0451 / 7.920–9.895 / 569.11–599.06 / 1,252.26–1,299.30 |
| V3 | 0.442127 / 29.007985–29.007988 / 5,274.931227–5,274.932037 / 8,982.614869–8,982.615409 | 0.0335–0.0339 / 3.722–3.866 / 657.86–717.09 / 1,102.36–1,256.64 |

The per-query instructions can move in both directions despite a lower whole-trace total. In repetition 1, V2 versus V0 decreases bones query 5 from 12.959B to 9.197B instructions but increases query 8 from 0.657B to 4.718B; on essentials it decreases query 79 from 52.706B to 24.007B but increases query 111 from 0.073B to 39.732B. [INFERENCE] Rephase scheduling changes trajectories rather than uniformly reducing per-conflict cost; these paired counters alone do not isolate which internal decisions caused the changes.

### Essentials (251 queries)

All status sequences match in all 12 runs; all 12 `perf` events reported 100.00% running time. The raw UNSAT statuses remain unchecked outside the independently verified prefix.

| Arm | Total instructions (trillions, range) | Total conflicts | Query conflicts p50 / p95 / p99 / max |
|---|---:|---:|---:|
| V0 | 3.128755673–3.128755696 | 4,707,929 | 12,610 / 53,985 / 87,391 / 106,278 |
| V1 | 2.693493446–2.693493519 | 4,235,296 | 10,005 / 54,850 / 94,458 / 101,215 |
| V2 | 2.410676694–2.410676752 | 4,000,260 | 9,076 / 49,968 / 89,296 / 104,513 |
| V3 | 2.693494364–2.693494398 | 4,235,296 | 10,005 / 54,850 / 94,458 / 101,215 |

| Arm | Query instructions p50 / p95 / p99 / max (billions; three-run ranges) | Query latency p50 / p95 / p99 / max (ms; three-run ranges) |
|---|---|---|
| V0 | 9.605682 / 33.742675–33.742677 / 52.705779–52.705782 / 58.458049–58.458053 | 1,403–1,556 / 6,565–7,302 / 8,373–9,983 / 9,136–13,274 |
| V1 | 6.802588 / 39.068516–39.068517 / 49.584941–49.584943 / 59.424624–59.424625 | 985–1,117 / 6,339–6,596 / 8,828–10,096 / 9,755–10,643 |
| V2 | 5.695256 / 30.540583–30.540586 / 41.750538–41.750540 / 48.378368–48.378369 | 851–1,031 / 5,179–5,815 / 7,436–7,746 / 7,745–7,936 |
| V3 | 6.802588 / 39.068528–39.068530 / 49.584556–49.584558 / 59.424608–59.424611 | 984–1,033 / 6,120–6,822 / 8,997–9,724 / 10,993–12,582 |

Both V1 and V2 meet the performance portion of the stated gate: on both traces their total instruction count and max query conflicts are below V0's three-repetition ranges, and bones p95 conflicts and instructions are lower. V2 has lower total instructions and query p95 instructions than V1 on essentials; V1 is better on those two measures for bones. Neither wins every column, notably bones p99 grows in both. V3 follows V1's conflict trajectories on these traces. [INFERENCE] Prefer testing V2 first because it retains CaDiCaL-like phase state and has a smaller observed essentials p95/max-instruction penalty; this is not a claim of general superiority.

## Independent validation

We selected V2 for validation because it gives the lowest essentials total instructions and p95 instructions while meeting the performance gate on both traces. The requested verifier checks the **first** 200 queries, not a random sample: SAT models satisfy all accumulated clauses and assumptions, and UNSAT failed cores are re-solved by Kissat with proof checked by `sat-bench check-proof` (which canonicalizes the parsed CNF before `drat-trim`). `kissat` SHA-256 `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c`; `drat-trim` `b85e025e00784cce12619c02c003191ec0586c782fca9c302e2fe50fb9cd2ac4`; `/tmp/review-bins/sat-bench-8c7d812` `6b2f0c3579d766c2add4d37c4533dd3fd8283ee890dadefdceb77846bd2d3e67`. Commands (from this worktree; the existing `tools/bin` contained both tools):

```sh
for trace in bones essentials; do
  INCR_PHASE=2 uv run scripts/verify-ipasir-trace.py \
    docs/experiments/incrtraces-$trace.icnf target/release/libsat_ipasir.so \
    tools/bin/kissat /tmp/review-bins/sat-bench-8c7d812 200 \
    > /tmp/IncrPhase/verify.$trace.out 2> /tmp/IncrPhase/verify.$trace.err
done
```

Backbone: `verified=200 sat=156 unsat=44` (12:23 CET). Essentials: `verified=200 sat=86 unsat=114` (12:33 CET). V2 therefore meets the full stated trace-level stop criterion, including the requested independent prefix checks.

## Interpretation and recommendation

Recommend retaining saved/target/best arrays across calls and investigating the V2 rephase-boundary policy rather than blanket clearing: reset the rephase schedule index and next limit at the appropriate search-entry boundary, while retaining lifetime count for interval spacing. This is a **scratch research recommendation**, not a production promotion: V2 does not implement all of CaDiCaL's mode-specific behavior or search-entry exceptions, its p99 backbone work is higher, and these two variable orders are not a renamed-copy non-inferiority gate. No production solver change is included. Before promotion the director needs to implement the intended precise rule, review its state transitions, run ordinary correctness gates and the repository's renamed-copy performance gate. We did not test equal consecutive assumption sets, varied seeds or renamed traces, or independent proofs for every UNSAT query.
