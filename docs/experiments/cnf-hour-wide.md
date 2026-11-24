# What does certified counting buy on a wider generic CNF workload?

Prospective 23:18 CET. Use the unmodified new native count/Hall router and `--modular` proof backend, default Rust host twice. No data-driven switch, no parameter tuning, no held-out or unnamed source inputs. Exact same 275 eligible registered development parent IDs from the Hall census, renamed copies 1008 and 1009. Two seconds of proof-writing per arm, no inline checker in the timed invocation, 13 workers under global lock; same proof option for all arms, all SAT models checked against exact bytes. Canonically validate each case/order with a newly gained UNSAT claim relative to either twin, and every direct structural refutation separately. Other primary UNSAT rows remain `unsat_unchecked`. Compare by family and SAT/UNSAT, including all censored cells at 2×deadline; separate solver-only and proof service. A comparable broad win requires net ≥3 against both twins, gains on both orders, ≥3% lower pooled PAR-2 vs both, no wrong or divergent answers, at most 2 twin discordances per order each within 1 s of cap. A near-limit perturbation isn't a structural solve. Losing this gate cannot negate the verified targeted wins, and it does prohibit calling this configuration faster overall. Do not repeat incumbent rows after seeing results. Run counting only, not a second new XOR experiment; earlier parity study remains separate.

Before reading any outcomes, discovered the first queue templates passed `-q` only to the standalone twins, not the native router's fallback. This is avoidable output-work bias. Quarantine those job names and do not score them. The registered comparison uses no `-q` on any Rust invocation; new output names `matched-1008/1009`. No eligibility, solver binary, limit, gate or case selection changes.

## Result: targeted gains, no broad win

**The gate failed.** The route produced 315 timed decisions versus 316
for each identical host arm. Selective replay leaves 314 route decisions
eligible for the gate (one additional fallback UNSAT claim is still
inconclusive), so net −2 against both. Raw pooled PAR-2 was 1.93255 s
for route versus 1.93105 / 1.93100 s; treating the inconclusive
disparity as censored gives route 1.93628 s. Neither the required net
+3 nor 3% pooled improvement held. The one distinct newly certified
structural case held across both orders, and the twins met the
near-cap discordance rule. The evidence supports opt-in targeted
proof service, not enabling this route by default.

All **1,650** matched timing rows are present: 275 unique parents,
two seeds, three arms. The scorer refused other output names and
checked the `dev-race.tsv` digest and identity/family/archive-hash
membership against the earlier 292-row census (same 17 exclusions).
For each order it verified the physical symlink resolution, actual
renamed SHA-256 and original-hash/seed/`flip=0` comment against the
registered case and all three timed records. All ran the registered
commands and pinned hashes, generated proofs with the same 2 s solve
limit, and had no timing-stage proof checking. The reference SAT/UNSAT
labels below partition the cohort; they do not certify verdicts.
No invalid model, rejected proof, conflicting status, or unlabeled
solver error was observed. This is not a claim that every timed
UNSAT proof was checked.

| Order | Arm | Verified SAT | UNSAT verified by replay | UNSAT unchecked | UNSAT replay inconclusive | Timeouts |
|---|---|---:|---:|---:|---:|---:|
| 1008 | Base | 62 | 1 | 94 | 0 | 118 |
| 1008 | Twin | 61 | 1 | 94 | 0 | 119 |
| 1008 | Route | 61 | 3 | 92 | 0 | 119 |
| 1009 | Base | 63 | 1 | 95 | 0 | 116 |
| 1009 | Twin | 63 | 2 | 95 | 0 | 115 |
| 1009 | Route | 62 | 3 | 93 | 1 | 116 |
| Pooled | Base | 125 | 2 | 189 | 0 | 234 |
| Pooled | Twin | 124 | 3 | 189 | 0 | 234 |
| Pooled | Route | 123 | 6 | 185 | 1 | 235 |

PAR-2 is the original solver wall, including proof generation and
fallback, or 4 s for censored cells. Raw claims PAR-2 counts unchecked
timed UNSAT claims symmetrically; it is **not a verified-only score**.
Adjudicated PAR-2 additionally censors the inconclusive selected
disparity. The replay time itself never replaces the primary time.

| Stratum | Case-orders | Raw PAR-2 base / twin / route (s) | Adjudicated route PAR-2 (s) |
|---|---:|---:|---:|
| 1008 combined | 275 | 1.93857 / 1.94376 / 1.94124 | 1.94124 |
| 1009 combined | 275 | 1.92353 / 1.91824 / 1.92386 | 1.93132 |
| Pooled SAT | 274 | 2.36152 / 2.37140 / 2.38376 | 2.38376 |
| Pooled UNSAT | 276 | 1.50370 / 1.49380 / 1.48462 | 1.49204 |
| Pooled combined | 550 | 1.93105 / 1.93100 / 1.93255 | 1.93628 |

### Where outcomes changed

Times below are from the timed proof-writing runs, in seconds;
`TO` is timeout. `U` here denotes a timed UNSAT claim, independently
adjudicated where selected. Full IDs and exact SHA-256s are in the
raw score and replay receipts.

| Order | Parent / family | Base | Twin | Route | Adjudication and route |
|---|---|---:|---:|---:|---|
| 1008 | `246afd75` register-allocation | U 1.979 | U 1.958 | TO | Both incumbent proofs verified; route dispatch 2, Python miss, then host |
| 1008 | `dea0f4c1` mutilated-chessboard | TO | TO | U 0.162 | Structural proof verified |
| 1008 | `dea7c225` prime-testing | SAT 1.811 | TO | TO | Only base model verified; direct host fallback |
| 1009 | `1f44da35` reg-n | TO | TO | U 1.951 | Size skip → host; original-CNF proof inconclusive at 20 s and 60 s |
| 1009 | `378a11a9` diagnosis | TO | U 1.729 | TO | Size skip → host; twin proof independently verified on longer checker pass |
| 1009 | `9962b2bc` parity-games | SAT 1.967 | SAT 1.993 | TO | Both incumbent models verified; direct host fallback |
| 1009 | `bd402997` miter | U 1.962 | U 1.919 | TO | Both incumbent proofs verified; direct host fallback |
| 1009 | `dea0f4c1` mutilated-chessboard | TO | TO | U 0.165 | Structural proof verified |

The twins disagreed on one decision per order, and their returning
cells were 1.811 and 1.729 s, both within the final second. Against
both incumbents the route had one certain gain and one certain loss
in 1008, then one certain gain and two certain losses in 1009.
The nonstructural `reg-n` claim is not credited. Additional
one-twin-only losses are the `prime-testing` and `diagnosis` rows.
Of all route-only gains, only one distinct parent is independently
verified, not two independent wins from the two scrambles.

The other two structural parents were solved in time by both hosts
on each order: `5e4c0a8e` (mutilated-chessboard) and `c98cb332`
(FPGA routing). The route's four checker-certified chessboard
case-orders moved that family's raw PAR-2 from 2.244 / 2.240 s to
0.146 s; FPGA moved 0.509 / 0.514 to 0.489 s without gaining a timed
decision. Register-allocation worsened from 3.258 / 3.254 to 3.609 s,
miter 1.911 / 1.914 to 2.172 s, and parity-games 0.629 / 0.632 to
0.838 s. The apparent reg-n change (3.468 / 3.444 to 3.209 s)
does not survive proof adjudication (route 3.466 s). The archived
score gives every other family, including unchanged counts.

The router sent 13/550 case-orders to Python (11 Hall, 2 count).
Six generated proofs and seven went back to the host. On
`246afd75` the pinned Python `--modular --scan` says `no-match` in
both orders, not a proof cap. Scans also gave `no-match` on the
other register-allocation and parity-games referral controls.
The wide sample contains 471 detector misses, 64 size skips, and
two parser-path misses, all falling back unchanged. The diagnosis
and reg-n disparate inputs exceeded 8 MiB, so the native prepass
was skipped there; their opposite-direction swings show why a
near-cap fallback flip is not evidence of structural reasoning.
For the miter/parity-game losses and prime-testing discordance
we did not isolate scheduler noise from added preflight work.

Among 282 commonly decided detector misses (`dispatch=0`), route
minus mean of the two hosts was median 3.98 ms, p95 44.54 ms; the
twins' absolute paired difference was median 4.91 ms, p95 38.10 ms.
This excludes preflight size skips, Python referrals and censored cells
and is not an idle-worker estimate.

### Proof service and machine time

Replay selection was by matched timing rows: every `hall-mode=2`,
every additional route UNSAT claim relative to either twin, and each
incumbent UNSAT claim absent from route. Standalone `sat-bench` replayed
the actual returning arm's unchanged command/binary, binding the
instance path and hash, with a separate 10 s solve / 20 s checker
budget. All six direct structural proofs and four incumbent
disparity proofs verified in the first pass. Two checker timeouts
had an additional 60 s canonical-only allowance, regenerating proof
artifacts with the same command. Both SHA-256s were identical to the
first-pass proofs. The `diagnosis` twin proof verified at 44.684 s;
the route's `reg-n` proof remained inconclusive after 60.027 s.
Those are correctness follow-ups, not additional timed takes.

| Parent | Orders | Primary route solver (s) | Independent checker wall (s) |
|---|---:|---:|---:|
| `5e4c0a8e` board12 | 2 | 0.125–0.133 | 0.110–0.117 |
| `c98cb332` FPGA | 2 | 0.075–0.082 | 0.034–0.035 |
| `dea0f4c1` mutilated board | 2 | 0.162–0.165 | 0.181–0.182 |

Using original solver wall plus independent checker subprocess wall
costs 0.110–0.346 s per structural case-order (canonicalization and
harness overhead excluded from that sum). There is no pooled
proof-charged PAR-2: most baseline and candidate UNSAT claims were
intentionally not selected for checking.

Primary 13-worker jobs occupied **145.05 s** locked machine wall
(72.57 + 72.48 s), 1,704.56 s user and 81.39 s system. Summed solver
worker wall / user+system by arm was base 596.99 / 583.24 s,
twin 597.05 / 583.32 s, and route 595.87 / 582.27 s. Independent
replay jobs occupied 4.42 + 23.23 + 62.66 = 90.31 s locked wall.
Their summed solver and checker worker walls were 13.83 s and
182.10 s respectively; the latter includes the inconclusive checks.
Do not confuse summed workers, locked elapsed, and queue wait.

## Custody and reproduction

[Matched-only raw archive](cnf-hour-wide-data.tar.xz) SHA-256
`b36de3311e58700f9b8445b8ac0cacd5c362f6211caccf6235886a8bd95484c7`
contains both primary JSONLs, the 12 first-pass replay receipts
and two longer checks, exact shell job templates, elapsed and
diagnostic logs, frozen native router and its Python backend/modules,
and `score.json`. It contains neither CNFs nor proofs and no
quarantined rows. Primary SHA-256s:
`b84e9639c75597b78739027f9e0231708b382f6f303cf76a75ff74f79b5fc6f1`
(1008), `b72f80e90a36c11cedd23beb346d00e9e80a75c4516a945e2a16a0566f37bb73`
(1009). The verified checker, harness, host and router/backend digests
are pinned in `scripts/cnf-hour-wide-score.py`.

From the study checkout, reproduce the published score without solvers
or input materialization:

```bash
R=$(mktemp -d -p /dev/shm)
tar -xJf docs/experiments/cnf-hour-wide-data.tar.xz -C "$R"
uv run scripts/cnf-hour-wide-score.py score "$R" 1008 1009 \
    --retry-inconclusive > "$R/score-reproduced.json"
cmp "$R/score.json" "$R/score-reproduced.json"
```

Replaying rather than rescoring requires the originally pinned
executables, matched case directories and exact absolute paths from
the archive's `receipts/*.command`. Move existing `replay-*.jsonl`
receipts aside before replaying; the scorer refuses to overwrite them.
