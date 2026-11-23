# External IPASIR traces

## Hypothesis and setup

Incremental applications expose costs per solve that independent CNFs and the
64-AND-gate synthetic stream miss. Baseline: `ea9cbca`. Ryzen 9 9950X,
Linux x86-64; release builds. The upstream IPASIR client pin is
`461a8f4611c41980037723d0e26856fb224ab188`; CaDiCaL is rel-3.1.0,
Kissat rel-4.0.4. These are incremental SAT applications, not concolic traces:
a concolic trace would also need realistic path predicates, input-derived
constraints, query order, branching correlations and realistic memory lifetimes.

## Commands and preliminary result

```sh
scripts/build-ipasir-apps.sh
cargo build --release -p sat-bench -p sat-ipasir --bin ipasir-replay --bin sat-bench
cc -O3 -c scripts/ipasir-reference.c -o /tmp/IncrTraces/reference.o
c++ /tmp/IncrTraces/reference.o tools/src/cadical/build/libcadical.a -lpthread -o /tmp/IncrTraces/cadical-replay
IPASIR_TRACE=/tmp/IncrTraces/genipabones timeout 180 tools/bin/ipasir-apps/genipabones-cadical tools/src/ipasir/app/genipabones/inputs/sat250.cnf
uv run scripts/verify-ipasir-trace.py /tmp/IncrTraces/genipabones.661136.0.icnf target/release/libsat_ipasir.so tools/bin/kissat target/release/sat-bench 9
```

| Application / input | Queries | Independently verified | Limit |
|---|---:|---:|---|
| genipabones / bundled sat250 | 9 | 7 SAT models, 2 UNSAT failed cores with Kissat proofs checked by `sat-bench check-proof` | Input's `cvip` line selects five candidates |

The trace SHA-256 is `ecb2df16e8532f6ed0e6b74c26f3c11879abc1300f4e5ab1390d7e2b93598fbb`.
The bundled sat250 essentials run timed out after 180 seconds; it emitted 120
queries, of which the last may not have returned. SHA-256
`6ca057687204b0b15af96f5a0f3a2efa95b24c52651fe95072f0ce4174b91b12`.

Full traces are committed next to this note as `incrtraces-bones.icnf` and
`incrtraces-essentials.icnf`. For the backbone workload, remove only the
`cvip` comment from the bundled sat250 input: this invokes the client's
documented default of testing all variables. The formula is unchanged.

```sh
awk '!/^cvip /' tools/src/ipasir/app/genipabones/inputs/sat250.cnf > /tmp/IncrTraces/allvars.cnf
IPASIR_TRACE=/tmp/IncrTraces/bones-all timeout 600 tools/bin/ipasir-apps/genipabones-cadical /tmp/IncrTraces/allvars.cnf
IPASIR_TRACE=/tmp/IncrTraces/essentials-full timeout 900 tools/bin/ipasir-apps/genipaessentials-cadical tools/src/ipasir/app/genipaessentials/inputs/sat250.cnf
```

| Trace | Queries | Clauses per query | Assumptions per query (min–max) | SHA-256 |
|---|---:|---:|---:|---|
| Backbone | 458 | 1065 | 1–1 | `637e3021bef743d591234e37dfc8e35da91de58214621ae47e43ea3993d6f26b` |
| Essentials | 251 | 1315 | 0–2 | `fab907c2f406c35f654e0fce498ef54baeeeebf36299c8f0ea0413de1017e476` |

The first 200 queries of each trace were checked independently. Backbone:
156 SAT models and 44 UNSAT failed cores; essentials: 86 SAT models and
114 UNSAT failed cores. SAT models were checked against every accumulated
clause and the current assumptions. Each failed core was added to the
accumulated formula as unit clauses, then Kissat was run from scratch and its
proof checked via `sat-bench check-proof`. Small totals and full-log hashes are
in `incrtraces-verification.jsonl`. The full checker logs were written under
`/tmp/IncrTraces` and are not required for replay.

```sh
uv run scripts/verify-ipasir-trace.py docs/experiments/incrtraces-bones.icnf target/release/libsat_ipasir.so tools/bin/kissat target/release/sat-bench
uv run scripts/verify-ipasir-trace.py docs/experiments/incrtraces-essentials.icnf target/release/libsat_ipasir.so tools/bin/kissat target/release/sat-bench
```

Capture is client-driven: a different backend may choose different subsequent
queries, so comparisons must replay the same recorded trace.

For replay, run `scripts/measure-ipasir-trace.sh TRACE OUTPUT_PREFIX` with
release binaries built as above. Each trace runs ours, CaDiCaL, ours, CaDiCaL
in one-solver-at-a-time order, with a 900-second per-process timeout. These
runs are unlocked and share the machine with a concurrently running gate of
up to 13 solver processes; their latency is contended and must be interpreted
using the observed repetition spread, not as an idle-machine ranking. The
script records status, whole-process time, per-query latencies, add/solve
totals, and diffs the status sequences. Agreement by itself is not proof of
correctness; only the independently checked sample above is validated.

| Trace | Backend | Whole trace s, runs 1 / 2 | p50 s, runs 1 / 2 | p95 s, runs 1 / 2 | max s, runs 1 / 2 | add s, runs 1 / 2 | solve s, runs 1 / 2 |
|---|---|---:|---:|---:|---:|---:|---:|
| Backbone | ours | 7.34 / 7.22 | 0.000031720 / 0.000031870 | 0.013644885 / 0.015364956 | 1.879229 / 2.305560 | 0.000279 / 0.000193 | 7.343488 / 7.220468 |
| Backbone | CaDiCaL | 6.19 / 6.43 | 0.000021932 / 0.000021140 | 0.003311307 / 0.003004095 | 1.127688 / 1.144722 | 0.000193 / 0.000202 | 6.193420 / 6.427807 |
| Essentials | ours | 588.68 / 493.74 | 1.303444 / 1.367686 | 8.834953 / 6.841826 | 14.281829 / 11.089658 | 0.000328 / 0.000213 | 588.673595 / 493.732589 |
| Essentials | CaDiCaL | 421.79 / 420.80 | 1.604905 / 1.573589 | 3.479156 / 3.619595 | 4.772015 / 6.007547 | 0.000216 / 0.000227 | 421.791361 / 420.792768 |

All eight processes exited successfully; each pair's 458 or 251 statuses
agreed, respectively. Per-query records are in the adjacent
`incrtraces-{bones,essentials}-{ours,cadical}-{1,2}.txt` files. Quantiles use
nearest rank. Wall time uses `/usr/bin/time` at 0.01 s resolution; measured
solve time can consequently be slightly greater than reported wall time.
For essentials, our whole-trace repetition spread is 94.94 s, exceeding the
72.94 s second-pair difference; do not rank whole-trace speed on this
contended experiment. The first-pair difference is 166.89 s. Our essentials
p95 and maximum exceed CaDiCaL's in both runs, whereas CaDiCaL's median is
higher; these are observations under contention, not causal attribution.
Backbone's corresponding whole-trace spreads are 0.12 s for ours and 0.24 s
for CaDiCaL, versus paired differences of 1.15 s and 0.79 s.

```sh
scripts/measure-ipasir-trace.sh /tmp/IncrTraces/bones-all.664663.0.icnf /tmp/IncrTraces/bones-measure2
scripts/measure-ipasir-trace.sh /tmp/IncrTraces/essentials-full.664671.0.icnf /tmp/IncrTraces/essentials-measure2
```

Profiling the first 180 seconds of essentials replay with
`timeout 180 perf record -o /tmp/IncrTraces/perf.data --max-size 512M -- target/release/ipasir-replay /tmp/IncrTraces/essentials-full.664671.0.icnf`
and `perf report -i /tmp/IncrTraces/perf.data --stdio --no-children` yielded
588,993 samples, 0 lost: `Solver::propagate` 92.20%, `Solver::search` 3.56%,
`Solver::remove_deleted_watches` 1.23% self cycles. This was a contended,
truncated profile, not a whole-trace profile or a comparison, and it does not
isolate fixed per-call costs.
No time comparison is inferred from these contended capture runs.

The shim writes one ICNF and one solve-timing file per solver handle. It
forwards callbacks, but ICNF does not represent their effects or model/value
queries. Assumptions are emitted at solve time, so arbitrary valid interleaved
clause additions remain replayable. Capture timings include neither client work
nor tracing overhead; replay's add timing includes one clock read pair per
`ipasir_add`, which is substantial for short clauses.

## Mechanism and limitations

`solve_with_assumptions` counts live learnt references at normal and
preprocess exits. It allocates a literal-indexed bitmap when remapping a failed
core, and skips the lucky phase when assumptions are present. These are code
observations, not measured attribution. This experiment does not establish the
cost of any mechanism or the effect of inprocessing without profiling and
controlled measurements.
