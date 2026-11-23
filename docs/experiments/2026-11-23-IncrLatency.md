# Incremental latency investigation

## Setup and interpretation

Baseline `3dfcb7c`, Ryzen 9 9950X, release builds, CaDiCaL rel-3.1.0; the two real-client traces and their provenance are described in `2026-11-23-IncrTraces.md`. One solver process at a time, unlocked, so other machine activity may affect wall time. Three repetitions alternate ours, CaDiCaL. `perf stat -e instructions:u` counts the replay process, including parsing and instrumentation. Our instrumented replay prints cumulative solver counters and timestamps around restoration, preprocessing, search and exit; it prints to a redirected file per call, so the short-query times include instrumentation overhead. The CaDiCaL replay uses the C++ API and `get_statistic_value`, reporting cumulative conflicts, decisions and **search** propagations (ours counts propagation in other passes as well); these counters are not exactly equivalent. Raw measurements are under `/tmp/IncrLatency` and are not a durable artifact.

Reproduction (apply the patch to a disposable copy, not a production build):

```sh
patch -p1 < docs/experiments/incrlatency-instrumentation.patch
cargo build --release -p sat-ipasir --bin ipasir-replay
c++ -O3 -I tools/src/cadical/src docs/experiments/incrlatency-reference.cpp \
  tools/src/cadical/build/libcadical.a -lpthread -o /tmp/IncrLatency/reference
for trace in bones essentials; do
  for rep in 1 2 3; do
    perf stat -x, -e instructions:u -o /tmp/IncrLatency/$trace.ours.$rep.perf \
      target/release/ipasir-replay docs/experiments/incrtraces-$trace.icnf \
      > /tmp/IncrLatency/$trace.ours.$rep.out 2> /tmp/IncrLatency/$trace.ours.$rep.err
    perf stat -x, -e instructions:u -o /tmp/IncrLatency/$trace.cadical.$rep.perf \
      /tmp/IncrLatency/reference docs/experiments/incrtraces-$trace.icnf \
      > /tmp/IncrLatency/$trace.cadical.$rep.out 2> /tmp/IncrLatency/$trace.cadical.$rep.err
  done
done
```

For the reference maintenance counters, copy `tools/src/cadical` to
`/tmp/IncrLatency/cadical`, apply `incrlatency-cadical.patch` there with
`patch -p1`, run `make -C /tmp/IncrLatency/cadical/build libcadical.a`,
then compile the reference replay above with `-DEXTRA_COUNTERS`,
`-I /tmp/IncrLatency/cadical/src` and the copied `build/libcadical.a`.
The additional stats are observations and do not change solver decisions.
For interventions, apply `incrlatency-interventions.patch` instead of the
measurement patch to a fresh copy, build the same Rust replay, and set one
of `RESET_PHASES=1`, `NO_SCHEDULED_INPROCESS=1`, `FIXED_FOCUSED=1`, or
`NO_REDUCE=1` for one run at a time; with none set it is the timed baseline.

## Backbone

Nearest-rank quantiles; ranges give the minimum and maximum over three repetitions. Solver difference ranges are not confidence intervals.

| Solver | p50 (ms) | p95 (ms) | max (s) | whole-process user instructions |
|---|---:|---:|---:|---:|
| Ours, instrumented | 0.03637–0.03822 | 12.939–13.231 | 1.594–1.610 | 49.913597–49.913602 billion |
| CaDiCaL | 0.01946–0.01999 | 2.880–3.179 | 1.083–1.149 | 50.296566–50.298952 billion |

Our p95 exceeds CaDiCaL by 9.760–10.352 ms in paired runs; repetition spreads are 0.292 ms and 0.299 ms respectively. Whole-trace instruction differences are 0.3830–0.3854 billion in CaDiCaL's direction; spreads are 0.000006 and 0.002386 billion. Instrumented medians are not suitable for claiming the uninstrumented fixed overhead.

The 23 slowest of our 458 calls are the p95 tail. For a descriptive, non-causal classification, compare each query's conflict count against CaDiCaL's: `more` means >120%, `similar` 80–120%, `less` <80%. These categories do not sum as causal contributions: search trajectories and cost per conflict differ, and time outside search overlaps them.

| Tail measure | Repetition range |
|---|---:|
| More conflicts | 10/23 calls, 2.356–2.377 s |
| Similar conflicts | 1/23 calls, 0.204–0.211 s |
| Fewer conflicts | 12/23 calls, 3.258–3.338 s |
| Start through preprocessing | 0.002197–0.002206 s / 5.840–5.919 s (0.037–0.038%) |
| Exit plus replay/measurement overhead after search | 0.000908–0.001210 s / 5.840–5.919 s (0.015–0.021%) |

Among tail calls where ours was slower, the sum of positive per-query time
differences was 2.219–2.248 s. Of that descriptive excess, 91.1–92.4% was
on calls with >120% as many conflicts and 7.6–8.9% was on all other calls.
This is not a causal decomposition: a higher conflict count and a slower
conflict can coexist, and faster queries are excluded rather than netted.

The slow tail is search, not entry/exit. That search includes scheduled inprocessing, reduction and other maintenance, so these timing intervals do not separate those mechanisms. Query 5 takes 1.594–1.610 s versus 0.153–0.157 s, with 58,887 versus 11,727 conflicts. Query 3 has 11,404 versus 11,106 conflicts, yet takes 0.204–0.211 s versus 0.136–0.140 s. Query 14 takes 0.0467–0.0503 s versus 0.000098–0.000101 s, with 1,670 versus zero conflicts. These examples are not interventions; they show both trajectory and per-conflict work are plausible contributors. Summed tail conflicts are 273,243 versus 426,269, so total conflicts alone cannot explain the time.

In those same calls, summed counters are 8,245 restarts, 15 probing rounds,
16 vivification rounds, 3 subsumption rounds, 6 elimination rounds, 3 restored
variables, 40 garbage collections, 37 reductions and 11 mode switches.
Restoration and earlier call setup together took 23.8 µs in repetition 1;
this interval includes more than restoration, so it is an upper bound for it.
The per-call counters include maintenance during search; they do not determine
its exclusive time or prove that any round caused the trajectory difference.
The 458 joined records, with three latency repetitions and per-query counter
deltas, are in `incrlatency-bones.tsv`. A separate CaDiCaL replay patched
only to expose additional statistics matched the baseline statuses and
conflicts on every query. Its per-query maintenance counters are in
`incrlatency-bones-cadical.tsv`: on these 23 tail IDs, CaDiCaL reports 14,786
restarts, 53 reductions, 46 vivifications, 14 eliminations, 49 probing rounds
and 43 stable phases. These reference counters are not directly interchangeable
with our pass definitions.

## Essentials

All 251 statuses agreed in each repetition. For our 30 slowest calls in each
run, the descriptive classification uses the same conflict thresholds as
above; the selected calls can differ between runs.

| Solver | p50 (s) | p95 (s) | max (s) | whole-process user instructions |
|---|---:|---:|---:|---:|
| Ours, instrumented | 1.120–1.381 | 4.516–5.941 | 7.373–10.137 | 3.128674 trillion (spread 0.00000008T) |
| CaDiCaL | 1.362–1.752 | 2.926–3.978 | 5.558–6.898 | 3.252803–3.252866 trillion |

Paired p95 differences are 1.590–2.151 s, while repetition spreads are
1.425 s (ours) and 1.052 s (CaDiCaL). CaDiCaL uses 0.124129–0.124193
trillion more user instructions; its repetition spread is 0.000063T. These
are whole replay counts, not per-query instruction counts.

| Tail measure | Repetition range |
|---|---:|
| More conflicts | 4–6/30 calls, 20.450–32.929 s |
| Similar conflicts | 7–8/30 calls, 38.586–51.605 s |
| Fewer conflicts | 17–18/30 calls, 79.352–100.649 s |
| Start through preprocessing | 0.01710–0.02294 s / 138.388–176.357 s |
| Exit plus replay/measurement overhead | 0.00520–0.00789 s / 138.388–176.357 s |

Of the positive paired latency excess among these calls, 16.6–25.9% is on
queries with >120% of CaDiCaL's conflicts and 74.1–83.4% on the others. This
is an association, not a causal split: maintenance inside search overlaps
with both categories. For the first repetition, these calls contain 1,399,976
conflicts, 73,517 restarts, 25 probing and 25 vivification rounds, 9
elimination rounds, 44 collections, 40 reductions and one mode switch.
Query 85 used 73,197 versus 93,916 conflicts but took 9.748 versus 3.724 s;
the per-conflict cost is higher, without identifying which part of search
caused it. Fixed per-call work is negligible on the measured tail.

On the first repetition's 30 tail IDs, the instrumented CaDiCaL control has
1,912,745 search conflicts, 74,790 restarts, 43 reductions, 43 vivifications,
13 eliminations, 43 probing rounds and 106 stable phases. Its separate
counter-only replay matched baseline statuses and conflicts on all 251
queries. The joined per-query results and reference maintenance counters are
`incrlatency-essentials.tsv` and `incrlatency-essentials-cadical.tsv`.
Counter definitions and the time included in propagation differ by solver.

For those same first-run tail IDs, summed solver time divided by summed
conflicts is 126.0 µs for ours versus 37.4 µs for CaDiCaL (176.36 versus
71.53 seconds); this coarse ratio includes each solver's maintenance and is
not an isolated instruction or propagation cost. The earlier truncated,
contended profile reported 92.2% of samples in our propagation function
(`2026-11-23-IncrTraces.md`); it does not prove why propagation costs differ.

## Scratch interventions

`incrlatency-interventions.patch` is an experiment only, not solver code.
It times selected search maintenance and offers independent environment
switches. The following backbone results are **one replay per configuration**,
not repeated timing comparisons. Tail conflicts are summed on the baseline
run's 23 slowest query IDs, not each configuration's own tail. Every one of
these replays agreed with the baseline on all 458 statuses.

| Scratch arm | Tail conflicts | p50 / p95 (ms) | max (s) |
|---|---:|---:|---:|
| Baseline + pass timing | 273,243 | 0.0316 / 14.899 | 1.575 |
| Reset saved, target and best phases before every call after the first | 245,610 | 0.0323 / 3.338 | 1.024 |
| Disable later scheduled inprocessing from solver construction | 235,147 | 0.0282 / 4.605 | 1.493 |
| Always focused (disable mode switching) | 397,151 | 0.0303 / 17.602 | 2.491 |
| Disable learnt reductions | 248,840 | 0.0682 / 50.636 | 2.948 |

The phase-reset arm was subsequently compared with CaDiCaL in three
alternating, one-solver-at-a-time backbone repetitions. Both are instrumented
research replays; status sequences agree in all repetitions. Quantiles use
nearest rank.

| Scratch solver | p50 (ms) | p95 (ms) | max (s) | user instructions |
|---|---:|---:|---:|---:|
| Phase reset | 0.02955–0.03158 | 3.118–3.194 | 0.9721–0.9731 | 44.874400 billion (spread 0.0000012B) |
| CaDiCaL | 0.01834–0.01895 | 2.738–2.766 | 1.0162–1.0237 | 50.297257–50.299477 billion |

The paired p95 differences are 0.380–0.431 ms; repetition spreads are
0.0755 ms and 0.0280 ms respectively. The paired p95 ratios are 1.14–1.16,
within 1.5× in these scratch runs. The reference used 5.423–5.425 billion
more instructions, with a 0.002220 billion repetition spread. This is
evidence for pursuing phase reset, not an accepted implementation or an
independent soundness check.

```sh
for i in 1 2 3; do
  perf stat -x, -e instructions:u -o /tmp/IncrLatency/reset-bones.$i.perf \
    env RESET_PHASES=1 /tmp/IncrLatency/variant-target/release/ipasir-replay \
    docs/experiments/incrtraces-bones.icnf > /tmp/IncrLatency/reset-bones.$i.out \
    2> /tmp/IncrLatency/reset-bones.$i.err
  perf stat -x, -e instructions:u -o /tmp/IncrLatency/reset-cadical.$i.perf \
    /tmp/IncrLatency/reference docs/experiments/incrtraces-bones.icnf \
    > /tmp/IncrLatency/reset-cadical.$i.out 2> /tmp/IncrLatency/reset-cadical.$i.err
done
```

The pass timers in the baseline arm attribute 0.206 s to vivification,
0.0247 s to reduction, 0.0171 s to rephasing, 0.0051 s to elimination and
0.0015 s to probing on the same 23 calls, out of 5.743 s. These are nested
wall intervals, not an exhaustive CPU profile, and the timers alter the
build. Direct maintenance time is small; changing it can nevertheless
change the later conflict trajectory. For example, query 5 uses 58,887
conflicts at baseline, 28,582 with phase reset, 5,120 without scheduled
inprocessing, 66,439 always-focused and 9,608 without reductions. This is
evidence of strong heuristic interactions, not proof of an isolated cause.
The inprocessing and fixed-mode switches also alter the initial solve and
are not candidates for an incremental-only default.

On the 30 baseline-selected essentials tail IDs, one pass-timed baseline
replay spent 10.957 s in vivification, 0.146 s in reduction, 0.085 s in
rephasing, 0.049 s in elimination and 0.017 s in probing, of 137.982 s
total; the selected queries' conflict sum remained 1,399,976. Vivification
is about 7.9% of that run's tail time; mode-switching itself measured under
one microsecond. Search outside these timed passes dominates, but an
intervention can still change its trajectory.

On essentials, a single phase-reset replay agreed on all 251 statuses. On the
same 30 baseline-selected IDs, its conflict sum was 1,258,873 versus 1,399,976
for the pass-timed baseline; the instrumented p50 / p95 / maximum were
0.818 / 4.887 / 9.688 s versus 1.047 / 5.164 / 7.061 s. These runs were
not repeated or alternated and cannot establish the effect on latency; in
particular, the observed maximum went in the undesirable direction. The
other essentials interventions were not completed.

## State retained

Code inspection: saved, target and best phases, variable activity and VMTF queue, restart averages and limits, mode and mode tick budget, and learnt tiers are not wholesale reset at each solve. The exit backtracks to level zero, saving phases. Contrary to a common assumption, CaDiCaL 3.1.0's `ilb` option defaults to 0; its incremental lazy assumption-prefix trail reuse is opt-in (`src/options.hpp`, `src/assume.cpp`). Preserving our trail across calls would also require auditing clause additions, root preprocessing, and assumption handling; it was not implemented here.

## Conclusion and next steps

No production search or incremental code was changed. The remaining backbone
p95 gap is predominantly on query IDs where our trajectory has substantially
more conflicts; on the same-conflict and fewer-conflict cases, our search is
also costlier per conflict. Entry/exit work is negligible on the slow tail.
On essentials, most positive tail latency excess occurs on calls with similar
or fewer conflicts, and our aggregate time per conflict is substantially
higher. The precise propagation/maintenance mechanism remains unresolved;
these observational categories are not a causal accounting.

The phase-reset experiment is promising for backbone but is not a justified
default: its essentials maximum increased in the single exploratory replay,
essentials candidate comparisons were not repeated, and no independent
verification was run. The requested backbone p95 within 1.5× CaDiCaL was
observed in scratch, but is not established for an accepted change. We did
not separately intervene on saved
versus target versus best phases, scores/queue order, restart averages,
learnt-clause tiers, or trail reuse. We did not complete the remaining
essentials ablations. The original trace study's independent first-200-query
model/proof checks apply to the unchanged baseline; no fresh independent
checks were run on scratch interventions.

To continue from a clean baseline:

1. Apply the scratch intervention patch in a disposable worktree. Separate
   the three phase resets into individual switches and repeat the causal
   experiments, including the remaining essentials ablations, one solver at
   a time. Use alternating arms, at least three repetitions and instruction
   counts; retain per-query statuses, conflict counts, and p50/p95/max.
2. Profile matched essentials tail queries in both solvers, including
   instruction counts or profiles around propagation and vivification.
   Compare instruction cost and cache behavior before attributing the
   cost-per-conflict gap to a particular data structure.
3. Only if the candidate is non-inferior on both traces and its tail is
   repeatable, implement the smallest incrementality-only change. Check every
   status against CaDiCaL, run `scripts/verify-ipasir-trace.py` on the first
   200 queries of each trace, compare single-shot conflicts and decisions on
   five `dev-race` instances at 20,000 conflicts, and run the workspace
   correctness gates before promoting it.
