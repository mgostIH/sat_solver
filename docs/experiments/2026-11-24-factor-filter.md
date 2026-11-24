# Factor occurrence width and signature: preregistered paired screen

## Plan (before candidate runs)

**Question.** Does storing occurrence width, or additionally screening anchor matches with a conservative literal signature, improve capped default runs without changing the frozen solver’s observable behavior? The earlier [diagnosis](2026-11-24-factor-hour.md) motivates the change; its timings are not controls for this run.

**Panel.** Use the same two dev-race manifest IDs, `2dcc525ccb3eb88be9dcd4fbed1bab6c` (cryptography) and `5cf0eee780d34bf1fd2cb3bc97146e2d` (termination-analysis), each at s11, s12, s13, s14 and s1000. Reuse the verified CNF copies without opening held-out data. Verify each SHA-256 against the earlier byte-for-byte reproduction ledger. Verify supplied SHAs for all three fresh frozen binaries under `/tmp/sat-hour-c87b8cb/factor/` before invoking any solver. Run four arms (`base`, the same `base` executable as `twin`, `width`, and `signature`) in each of 30 input/repeat blocks, with all defaults and `--conflicts 1000`. Use one unlocked solver at a time, pinned by `taskset -c 14` under the concurrent race; log actual start/end times without claiming isolation. No build, proof rerun, or production changes in this screen.

**Order.** Three complete repeat rounds. Alternate original/reversed panel order (seed-major, family-interleaved). Within a block use one of the four Williams orders `B T S W`, `T W B S`, `W S T B`, `S B W T` (B=base, T=twin, W=width, S=signature), keyed by `(seed index + repeat index + 2 × family index) mod 4`. Every cell uses three different arm positions across repeats; each position is represented seven or eight times per arm overall and three or four times per arm per family. Compare each candidate against base from the same block. Keep the whole planned panel, without skipping slower cells, replacing measurements, or extending the horizon after reading effects. The safety timeout is 90 seconds per command, and the study is capped at 30 minutes from the SHA handoff.

**Measurement and matching.** Use `taskset -c 14 timeout -k 3s 90s perf stat -x, -o PERF -e cycles:u,instructions:u -- /usr/bin/time -o TIME -f 'wall=%e user=%U sys=%S rss_kib=%M' BINARY --conflicts 1000 CNF`. Record elapsed `monotonic_ns` immediately around each command; this is the primary high-resolution elapsed measure and includes small symmetric wrapper startup/teardown. Record GNU time's child wall (centisecond), child user/system CPU, and the direct solver child's peak RSS (KiB; does not include perf or Python); perf cycles/instructions are task-scoped and can include GNU time’s small startup/accounting cost. Record full stdout/stderr SHA-256, actual status/conflicts and counters, normalized stdout SHA-256, and SHA-256 of `v ` lines. Require byte-for-byte normalized stdout equality across every arm and repeat of each input, dropping only the five complete numeric time rows identified in the CLI and `stats.rs`: `parse_seconds`, `total_seconds`, `sweep_seconds`, `subsume_seconds`, `sweep_queries_per_second`. Require matching exit code, status, actual conflicts, deterministic work ticks, factor counters and witness bytes, as covered by that equality and recorded independently. SAT is checked by the CLI (model also printed); label any UNSAT without a checked proof `unsat_unchecked`. Timeout, missing counters, unequal output, or an incomplete block fails that candidate’s gate; no timing claim from bad measurements.

**Decision rule.** For each metric use per-block ratios (arm/base), then the median over the 30 ratios overall or over the 15 for a family. Retain an otherwise valid candidate only if overall median elapsed and cycle ratios are both ≤0.98, and each improvement `1 − median ratio` strictly exceeds its corresponding 90th percentile of `abs(twin/base − 1)` (nearest-rank, all 30 twin pairs; contemporaneous noise control). Also require median elapsed ≤1.03 and median peak RSS ≤1.10 in **each** family. If both candidates pass, prefer width unless the median paired signature/width elapsed ratio is ≤0.99. Instruction counts and CPU are explanatory only. An accepted screen is not promotion: the director owns workspace/proof checks and a broader dev panel. Record per-stage wall spans, process times when measured, overlaps and avoidable work.

## Frozen artifacts

Ryzen 9 9950X, Linux/perf 7.3.4, CPU 14 (SMT sibling 30 not reserved). The timed base is a fresh freeze, not the diagnosis executable. The width patch uses an eight-byte `(ClauseRef, u32 width)` occurrence record, not the more elaborate packed side-vector layout outlined in the diagnosis. The signature arm additionally filters definite non-members before the exact membership check. These are implementation screens, not a comparison of alternative schedules or factor budgets.

| Freeze under `/tmp/sat-hour-c87b8cb/factor` | SHA-256 |
| --- | --- |
| `base` (also `twin`) | `814dc59b1b97931407e069230fa7c2494c538d15fb59aed72ca4d771ab4e9303` |
| `width` | `bee8fd26c9fdea04d511d4d70d5041047f3e314d66540b1d972c4d7e1d1b70c7` |
| `signature` | `8e584100c3b073bc3e7ababc2b181e54b6e365705c5fbcfe6103fdcf15862e16` |

The driver, `docs/experiments/factor_filter.py`, was launched via `uv run --no-project python` with those three SHA arguments and `--budget-seconds 1740`, allowing time for reporting before the handoff deadline. `argv` in each run record is the complete per-process command; per-run stdout, stderr, perf and GNU time files remain in `/tmp/factor-hour/filter/runs`.

## Results

**Retain neither candidate.** All 120 runs completed and all ten inputs passed the byte-for-byte normalization guard across the four arms and three repeats. Nevertheless both candidates were slower than base by the median paired elapsed and cycle ratios; neither achieved the minimum speed improvement, let alone exceeded the contemporaneous twin spread. The apparent signature-over-width benefit cannot rescue a comparison where both failed their own base gate.

Each arm returned 15 CLI-verified SAT answers on cryptography (repeated conflicts s11/s12/s13/s14/s1000 = 88/47/98/31/177; exit 10) and 15 `UNKNOWN` results at exactly 1,000 conflicts on termination-analysis (exit 0). Zero UNSAT claims, timeouts, match failures, or missing performance readings occurred. For each input, one normalized SHA spans all 12 runs; the same holds for the witness SHA on satisfiable inputs. Work ticks, factor ticks, factor variables, clauses/literals removed, and other non-time solver outputs are unchanged. This does not establish proof or broader workload parity.

Median within-block ratios, with 30 pairs overall and 15 per family:

| Comparison | Panel | Elapsed | User cycles | User instructions | Peak RSS | User + sys CPU |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Twin/base | all | 1.0247 | 1.0311 | 1.0000 | 1.0001 | 1.0229 |
| Twin/base | cryptography | 1.0225 | 1.0349 | 1.0000 | 1.0000 | 1.0207 |
| Twin/base | termination-analysis | 1.0268 | 1.0272 | 1.0000 | 1.0002 | 1.0251 |
| Width/base | all | 1.0162 | 1.0209 | 0.9937 | 1.0000 | 1.0148 |
| Width/base | cryptography | 1.0191 | 1.0199 | 0.9945 | 1.0001 | 1.0185 |
| Width/base | termination-analysis | 1.0134 | 1.0218 | 0.9931 | 1.0000 | 1.0112 |
| Signature/base | all | 1.0163 | 1.0173 | 0.9816 | 1.0001 | 1.0160 |
| Signature/base | cryptography | 1.0003 | 0.9929 | 0.9744 | 1.0001 | 0.9980 |
| Signature/base | termination-analysis | 1.0304 | 1.0184 | 0.9852 | 1.0001 | 1.0311 |
| Signature/width | all | 0.9807 | 0.9812 | 0.9875 | 1.0001 | 0.9819 |
| Signature/width | cryptography | 0.9781 | 0.9810 | 0.9799 | 1.0001 | 0.9807 |
| Signature/width | termination-analysis | 1.0052 | 0.9907 | 0.9921 | 1.0002 | 1.0046 |

The same-binary twin's absolute deviation P90 was **19.77% elapsed / 22.52% cycles**. Its signed P10–P90 ranged from −17.30% to +17.78% elapsed and −18.84% to +20.01% cycles. User instruction counts were much more stable (twin absolute P90 0.0030%). Width reduced median instructions by 0.63% and signature by 1.84% for the same observable work; neither established a latency improvement. Both passed the per-family RSS guard. Width passed the per-family elapsed guard; signature missed it on termination-analysis (1.0304). The signature/width median elapsed difference (−1.93%) does not trigger the simpler-arm preference rule because neither base gate passed. Do not promote on the instruction-count reductions or the local cross-candidate contrast.

[Raw JSONL](2026-11-24-factor-filter.jsonl) (230,655 bytes, SHA-256 `d9d5b6153ffc9efb57797d2af739dd20c526c84e29a98e92855268ae20370823`) holds the preflight input/binary hashes, each run's exact commands, status, work and output hashes, hardware readings, time, and the computed summary. These are ten renamed copies of two development formulas, not a broad or isolated performance panel.

## Time ledger

Preparation and preregistration ran from 19:08:30 to launch at 19:11:57.752 (~3m27s; before the panel, most before hash handoff), including wrapper calibration with a non-solver dummy process (~1.20 ms perf-enabled) and reading the solver's time-only output schema. Preflight verification of all three binary hashes and ten input hashes took 0.082 s. The serial measurement stage ran from 19:11:57.835 to 19:22:29.280. The concurrent race was not paused; one-minute host load snapshots near start/mid/end were 13.74 / 15.70 / 12.79. These snapshots are not a per-solver interference measurement.

| Arm | Runs | Sum monotonic wrapper wall (s) | Sum direct child wall (s) | Sum user (s) | Sum sys (s) | Sum child CPU (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Base | 30 | 156.97 | 156.36 | 153.24 | 1.92 | 155.16 |
| Base twin | 30 | 157.13 | 156.55 | 153.24 | 1.92 | 155.16 |
| Width | 30 | 158.80 | 158.17 | 154.93 | 1.96 | 156.89 |
| Signature | 30 | 157.91 | 157.35 | 154.02 | 1.99 | 156.01 |
| Total | 120 | 630.81 | 628.43 | 615.43 | 7.79 | 623.22 |

The measurement span was 631.45 s versus 630.81 s of summed wrapper measurements (0.63 s inter-command setup/logging). The child wall sum excludes about 2.38 s measured around wrappers; child times round to centiseconds. Offline comparison/summary took 0.090 s, rendering the timing and ratio table took 0.02 s, and copying the JSONL took under 0.01 s. The whole timed invocation took 631.66 s wall. Preparation of the artifact section and renderer, and a read-only attempt to recover occurrence type layout from the frozen binaries, overlapped the serial solver stage; not separately timed. Editing/reporting outside those stages was not instrumented.

Controls were measured afresh: reusing the diagnosis data would have saved commands but not given a valid control with the new freeze and load. The regenerated inputs, earlier SHA ledger, and counter schema were reused. No solver repeats beyond the preregistered panel, rebuilds, profiling runs, or proof checks were performed in this slice.
