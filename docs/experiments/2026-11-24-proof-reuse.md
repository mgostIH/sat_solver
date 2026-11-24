# 2026-11-24 — Exact proof reuse in a G3 s1008 time-budget sample

**Result:** Exact proof reuse avoided 11 independent checks among 35 exact-tick arm replays. Seven of 11 fully matched input groups contained duplicates, including four where all three proofs were identical. Twenty-five of 60 replays missed the exact-tick requirement, so the measured duplicate rate applies only to the matched stratum.

## Scope and method

The [preregistration](2026-11-24-proof-reuse-prereg.md) froze the first 20 inputs by lexical **input-byte SHA-256**, from 104 s1008 inputs for which clean `c87b8cb` G3 timing rows had all three candidate arms individually `unsat_unchecked` below 3 seconds. These are fast jointly solved inputs, not proof coverage of a gate and not representative of arbitrary SAT workloads. The [frozen sample](2026-11-24-proof-reuse-sample.tsv) includes the three original work-tick and wall-time values. The runner checked each actual input digest against its timing row before launching a solver.

The run was pinned to CPU 13 and generated binary DRAT sequentially, in `fpc`, `sweep`, `fpc-sweep` order, using hardcoded G3 plan flags and a 30 s solver cutoff. It verified the frozen solver binary SHA-256 `de55954cf0247d20b5de21ae62e16367ea6fa873d2a61162a2245e6e383bc912`, never executed timing-log templates, and kept temporary proofs for only one input at a time. An eligible proof required competition exit 20, exactly one UNSAT status and the timing row's exact work ticks. Tick mismatches were fingerprinted but neither credited nor independently checked under this rule.

For eligible new byte streams, `bench check-proof --timeout 600 --drat-trim ... INPUT PROOF` independently canonicalized the CNF. A positive receipt required exit zero, explicit `verified`, the bench JSON `verified: true`, matching source/proof SHA-256, and a canonical CNF digest. A subsequent stream could inherit that result only on the same input, with a full byte comparison to an independently verified representative. Length and proof hash filter potential comparisons but confer no verification; equal work ticks confer none either. `identical_to_checked` is not an independent check. A deadline guard kills both the wrapper and its separate-group checker if needed.

An exact-tick mismatch is **not a proof rejection**; it disqualifies the row from this timing-equivalence experiment only. The frozen solver adds `work_extra` to `work_ticks` (`stats.rs`); equivalence substitution's proof-only anchor traversal increments the same poll-work counter that flows into `work_extra` (`solver/substitute.rs`). Proof mode can therefore change ticks without establishing a search or proof error. This code path is a known source of proof-only charges, not an attribution of every observed delta. For real future gate coverage, use the same input and solver configuration, a confirmed UNSAT result and an independently verified proof; equal timing counters are not generally necessary.

## Measured results

All 20 groups were processed from 19:39:42 to 20:01:50 local (1,327.754 s elapsed). All input digests matched, and all 60 solver runs returned exit 20 and a unique `s UNSATISFIABLE` line. The 25 unscored rows all had positive tick deltas, ranging from +116 to +939,040. Groups 1, 2, 3, 5, 10, 11 and 17 had no exact-tick arms, and groups 6 and 9 had only `fpc` eligible; they have no eligible cross-arm comparison. There were no unfinished groups, rejected proofs, inconclusive checks, or solver/checker timeouts.

| Arm | Independently verified | Identical to checked | Tick mismatch (not scored) |
|---|---:|---:|---:|
| `fpc` | 13 | 0 | 7 |
| `sweep` | 7 | 4 | 9 |
| `fpc-sweep` | 4 | 7 | 9 |
| **Total** | **24** | **11** | **25** |

Of the 11 fully matched groups, four had three identical proofs, three had exactly one identical pair, and four had three distinct proofs. Across the 33 eligible pairs, `fpc`/`sweep` matched on 4/11, `fpc`/`fpc-sweep` on 5/11, and `sweep`/`fpc-sweep` on 6/11. Five of the 15 identical pairs had different inter-arm ticks. The reuse protocol independently checked 83,722,483 bytes and reused results for another 12,637,003 bytes. Raw proof generation totaled 216,581,734 bytes including tick mismatches.

| Measured phase | Total wall time |
|---|---:|
| Input SHA-256 | 0.024 s |
| Proof generation, all 60 arms | 36.928 s |
| Proof SHA-256 | 0.111 s |
| Candidate filtering and exact comparison | 0.0035 s |
| Independent `bench check-proof` invocations | 1,290.649 s |
| `drat-trim` alone (within those invocations; not additive) | 1,283.102 s |

**Counterfactual, not measured:** Charging every reused arm the observed cost of checking its verified representative estimates 584.949 s of avoided `bench check-proof` wall time, or 582.229 s for `drat-trim` alone. That would be 31.2% of the estimated 1,875.598 s wrapper total without reuse. Two duplicates (groups 12 and 15) account for 584.410 s of the estimate; the other nine together account for 0.539 s. Exact byte reuse was cheap and occasionally valuable in this sample, but the savings are concentrated and should not be extrapolated to the full gate.

## A matched case showing the mechanism

On sample input 12 (`15ed7bb7…`), all three arms reproduced the recorded ticks. Each proof was 6,353,500 bytes, but `fpc` had a different stream from the other two and received its own successful check (386.222 s including the bench wrapper). `sweep` independently verified in 427.319 s; `fpc-sweep` matched that stream byte for byte (comparison 1.614 ms) and was not sent to the checker. Conversely, sample input 13 had byte-identical `fpc` and `sweep` proofs even though their work ticks differed from each other and each arm reproduced its own timing row. Neither length nor inter-arm work-tick equality is a valid substitute for comparing the proof bytes.

## Artifacts

[Raw JSONL receipts](2026-11-24-proof-reuse-receipts.jsonl) include the run/tool digests, each input digest, generation status and ticks, proof lengths and digests, comparison evidence, canonical CNF digests for checked/reused streams, and timings. The [driver](2026-11-24-proof-reuse-driver.py) is standalone; no production solver change or project QA was needed. To replay the frozen sample, set the deadline argument to a future epoch within the desired campaign window; the driver also imposes a 25-minute cap:

```bash
stem=docs/experiments/2026-11-24-proof-reuse
# From the experiment worktree; set DEADLINE_EPOCH to the hard cutoff.
taskset -c 13 uv run --no-project "$stem-driver.py" "$stem-sample.tsv" \
  ../sat_solver/tools/bin/drat-trim "$DEADLINE_EPOCH" > "$stem-receipts.jsonl"
```
