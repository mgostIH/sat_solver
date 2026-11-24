# Where the experiment time goes

## Scope and clocks

Session start 18:52 local; at 19:00 the user extended the budget from 60 to 90 minutes (20:22). The frozen [G3 plan](2026-11-24-director-log.md#1835-s11-sweepgather-merged-as-the-opt-in-sweeping-floor-100k-qualifies-for-g3-not-started) supplies the search arms and registered copy IDs. No held-out work. Priority: complete the four-copy race stage; take only eligible arms to 100 s when the full job fits. Never call an incomplete or invalid stage a promotion. Orthogonal throughput screens, offline validation and reference diagnosis can run while the gate holds 13 workers. No solver changes are built into the gate binary once pinned.

A solver worker-second is one second of subprocess elapsed time in a JSONL row; ten workers running for one second consume ten such seconds, not ten seconds of elapsed time. CPU seconds are solver user + system CPU. Proof-checker wall time is separate; it excludes canonicalizing the formula. Harness-side SAT validation, setup and teardown are uninstrumented. PAR-2 is a score, not time spent. `uv run scripts/experiment-cost.py FILE...` reports measured subtotals from disjoint observed `sat-bench run` logs; race replays and cached cells are not fresh work. The first-to-last completion span excludes startup and the interval to first completion. For the dedicated G3 invocation, use queue log creation through final JSONL write as a close outer span, not its CPU time. Do not sum overlapping lanes or call anonymous time gaps model/agent CPU.

## Historical control: target proof work by the actual timing result

G2 required checking the candidate UNSAT answers *observed below 3 s on s1004*. Its original proof lane instead ran both candidate arms on all 292 inputs, with 3 s as the new solve deadline. Joining by solver configuration and renamed-input SHA gives this retrospective accounting (actual worker seconds from the original proof invocation):

| G2 arm | Jobs run / required | Solver s, all / required cells | Checker s, all / required cells |
|---|---:|---:|---:|
| `kred` | 292 / 101 | 450.65 / 54.28 | 685.49 / 440.64 |
| `fpc-kred` | 292 / 102 | 448.61 / 59.38 | 567.67 / 444.08 |

Restricting that invocation to the 203 qualifying cells instead of all 584 would remove 381 jobs, **785.60 solver-worker s and 368.44 checker-worker s**. This is 53.6% of the recorded solver+checker occupancy, not a measured reduction in queue wall time; those other rows include useful independent proof evidence. Don't save work by shortening the checker or by assuming a timed-out proof run has covered an input. The 3 s *selection cutoff* is not a valid 3 s *proof-generation deadline*.

Specifically, one required cell of the **promoted** `kred` arm (`378a11a9`, 2.832 s without proofs) timed out on the proof run and was absent from the later recheck, which selected only checker-inconclusive rows. Repaired by running only this cell with the original executable SHA `6525e3e09bf518585bd88a3afc16a4297bc719f1143afead7221fc33b0491b66`, the original seed-1004 bytes, a 30 s solver limit and a 600 s checker limit. Result: `unsat_proof_verified`; solve 2.623 s, checker 93.741 s, invocation 97.06 s. The archived timing cohort of 101 fast `kred` answers now has 101 matching verified proofs. The discarded combination still has three required cells without positive evidence in these logs (one solver timeout and two checker-inconclusive); no claim they were verified. The earlier statement “103 of 103” counted emitted proofs, not coverage of required input hashes.

```sh
uv run scripts/experiment-cost.py runs/gate-G2-proofs-s1004.jsonl
# Select work from the *timing* JSONL for one frozen arm, not a new 3 s race:
jq -r --arg a kred 'select(.solver.name==$a and .verdict=="unsat_unchecked" and .wall_seconds<3) | .instance.path' \
  runs/gate-G2-race-s1004.jsonl
/tmp/sat-hour-c87b8cb/bench run \
  --solver 'kred=/tmp/review-bins/sat-solver-reduce-bf5e608 --reduce-kissat {input} {proof}' \
  --instances /tmp/sat-bench-scr/s1004/378a11a919176c44c31811e48589f6cc.cnf \
  --timeout 30 --proof-timeout 600 --jobs 1 --proof-check --tag G2-fast-kred-closure \
  --out runs/2026-11-24-G2-fast-kred-proof-closure.jsonl
```

[Checked closure record](2026-11-24-G2-fast-kred-proof-closure.jsonl); compared `runs/gate-G2-race-s1004.jsonl`, `runs/gate-G2-proofs-s1004.jsonl`, `runs/gate-G2-proofs-recheck.jsonl`. This procedure does not reuse a proof from a different binary, option set, or renaming.

## Reuse planned in this session

The gate binary is frozen at `c87b8cb` (`de55954cf0247d20b5de21ae62e16367ea6fa873d2a61162a2245e6e383bc912`). On the G3 wall gate the twin must run in *each* invocation; do not substitute a historical wall time. Meanwhile any independently qualifying trajectory-preserving throughput candidates (bulk import, factor occurrence filters) need the same secondary 40-input seed-1 panel. Before their outcomes: run them in one invocation with two shared, identical plain release controls of `c87b8cb`, 20 s, jobs 13, no proofs. If both qualify, also test the actual combined build. Separate three-arm runs would use 240 executions for two optimizations; one four-arm run needs 160, or 200 including the interaction. Share controls only at matching resource limits, formula bytes and solver revision. This does not reuse elapsed times across invocations. Keep proof work separate and check the final shipped binary.

Neither the bulk-import nor the two factor-index candidates met its local retention rule. No common 40-input confirmation was needed for them. The factor-filter panel alone used 631.45 s elapsed on one CPU thread (623.22 s child CPU): paying that again to narrow confidence intervals on a losing candidate is not justified. The allocator and blocker experiments have different hypotheses and controls.

## Which changes in organization actually buy time?

- **Reuse deterministic controls.** B2's four existing 5.3e9-tick copies cost 6,376.53 solver-worker s; the S11 candidate arms cost 6,576.50 + 6,468.42 s. Rerunning the same byte/command/tick-matched B2 cells alongside S11 would have spent about another 33% of a naïve three-arm bill on already-known results. This does *not* justify reusing wall-time twins for a gate.
- **Keep the data the solver already emitted.** `sat-bench run --stat conflicts --stat sweep_seconds --stat subsume_seconds` now stores selected diagnostics on the same output rows, without changing answer/model/proof verification. A missing diagnostic is null, not a zero-cost feature. The feature is opt-in, covers reference `name: value rate/unit` comments as well as the Rust solver, and preserves 64-bit integer counters exactly. The workspace's prior G3 executable had only persisted `work_ticks`; use the frozen binary for all its gate copies, not an upgraded runner halfway through.
- **Don't spend much on worker ordering.** The G3 short stage occupied 97.56% of the available 13×elapsed capacity with solver execution. A retrospective 13-worker list-scheduling simulation (no reruns, fixed observed per-cell durations) sorted blocks by *previous copy's* baseline duration; for G3 copies 1008–1011 it estimated 11.8, 11.4, 10.0, 7.4 s saved, about 40.5 s over 38m46s. Input-pair rotation was held fixed. This isn't a measured speedup; contention and duration change with order. On the G2 long-stage second copy the same simulation was 20.7 s **slower**. We did not change the registered G3 order. Selecting the right proof targets and avoiding redundant screens are larger opportunities.
- **Enforce twin validity before spending the next copy.** The real G3 long-stage invalidation prevented starting another ~25-minute copy. Online detection would have first had both offending results only 70.10 s before the final record; the main saving here came from the *inter-stage* stop, not millisecond preflight speed. See [the invalid run](2026-11-24-G3-hour.md#long-stage-invalid-stop-before-the-second-copy).
- **Generate per arm, check distinct proof bytes per input.** In a [20-input s1008 sample](2026-11-24-proof-reuse.md), generation took 36.93 s versus 1,290.65 s for independent canonical checks. 24 streams were checked; 11 others matched a checked stream byte for byte on the same input; 25 proof-on runs with different work ticks were not scored, **not rejected**. Pricing the 11 duplicates at their representatives' measured cost estimates 584.95 checker-wrapper seconds avoided; two duplicates account for 584.41 s. That's a counterfactual for this sample, not a gate-wide multiplier. Retain exact-byte comparison and the distinction from a fresh independent check.
