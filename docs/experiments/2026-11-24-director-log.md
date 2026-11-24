# Director log, 2026-11-24

Continues `2026-11-23-director-log.md` ("Next, in order" in its closing entry).

## 10:44 Restart after reboot; plan of the day; screen S1 fixed before it runs

**State.** Main `8c7d812`, clean. The reboot cleared `/tmp`: binaries rebuilt and pinned under `/tmp/review-bins/*-8c7d812` (solver sha256 `fef59ed5…`, `sat-bench` `6b2f0c35…`). Decompressed instances are on the SSD in `.cache/sat-bench` and survived. New renamed copies of `dev-race`: `sat-scramble seed=N`, polarities kept, N = 11, 12, 13, 14, in `/tmp/sat-bench-scr/s{N}/<gbd-hash>.cnf`; seeds chosen at 10:42, after both candidates below were frozen in main.

**Where the remaining gap is.** Yesterday's copies 1 and 2 (20 s, `congruence` arm against kissat, same invocation): kissat 531 of 584 instance-copies, ours 500. SAT 257 against 234, UNSAT 274 against 266. By family, kissat minus ours, pooled: random-circuits +9 (of 10), subsumptiontest +4, unknown +3, then nine families at +2 (battleship, brent-equations, cellular-automata, edge-matching, multiplier-circuits, register-allocation, termination-analysis, xor-chain). Random-circuits is the largest single item; the rest is spread thinly, which points at general speed (time per conflict) and SAT-side search rather than one missing pass.

**Plan.**

1. Director, solver core: kissat's reduction rules as an opt-in switch, one rule at a time, cost measured at identical conflict counts where the search is unchanged and through the tick screen otherwise. The only general speed lead.
2. Agent `ExploreFix`: the open review findings on `Explore`, then a second review. No real session by the agent.
3. Agent `IncrPhase`: phases between incremental calls, measured on both traces with repetitions and verification; variants: current, reset, CaDiCaL 3.1.0's rule.
4. Agent `CircuitGap`: random-circuits, by moving kissat's numeric search parameters to ours until kissat fails like ours (it solves with all 23 feature switches off, so switches are exhausted), then bisecting.
5. Machine: screen S1 below, then candidates from 1.

**Screen S1, fixed before the run.** Question: do `--focused-phase-cycle` (`fpc`) and `--sweep` (`sweep`) solve more of `dev-race` within the same deterministic work than the default (`base`)?

- Binary `/tmp/review-bins/sat-solver-8c7d812`; every arm adds `--tick-limit 5300000000` (about 20 s at the `dev-quick` median); wall timeout 400 s is only a safety limit.
- Copies 11 to 14, one `sat-bench run` invocation per copy under the machine lock, 13 jobs.
- Forwarding rule per arm, to a wall-clock gate on fresh copies (seeds of 1000 and above): pooled net solved (arm minus base) at least +4 over the four copies, and net not negative on at least three of them; geometric-mean tick ratio on commonly solved instances at most 1.05 for SAT and for UNSAT separately (where fewer than 50 are commonly solved: pooled tick PAR-2 at most 1.05 times base).
- Reported regardless: wins and losses per copy, sign test on discordant pairs, families whose pooled count moves by three or more, any wall timeout.
- The `base` cells are deterministic and are reused for later arms of the same binary, and for any binary whose search is shown identical to it with its new switch off.

## 10:55 Kissat's reduction rules built as three opt-in switches; screen S2 fixed before it runs

Branch `reduce` at `af6eef8` (binary `/tmp/review-bins/sat-solver-reduce-af6eef8`, sha256 `1393fecb…`). Read against `tools/src/kissat/src/reduce.c`, `deduce.c`, `learn.c`, `tiers.c`:

- `--reduce-kissat-used`: five-bit use counter set to 31 when a clause is learnt or used in analysis, minus one per reduction; tier 1 kept only while the counter is nonzero (ours: forever), tier 2 kept for the two reductions after its last use, tier 3 always a candidate (ours: one reduction of protection after a use), learnt binaries never reduced.
- `--reduce-sqrt-interval`: first reduction after 1,000 conflicts, then 1,000·√(reductions) apart (ours: 2,000, then +300 per reduction). At 200,000 conflicts that is 45 reductions against our 30.
- `--reduce-fraction-growth`: removes 90 − 40/log10(reductions + 9) percent of the candidates (50% at the first, 67% at the 45th) instead of half.
- `--reduce-kissat`: all three. Not ported: kissat's tier limits recomputed from usage (`tier1relative`, `tier2relative`); ours keeps tiers 2 and 6.

Unit tests for the retention rule and the interval; differential configuration `kissat-reduce` (all three, base 2 conflicts) plus a guard that it reduces and deletes on small formulas. With no switch the search is identical to main: same decisions, propagations and ticks at 30,000 conflicts on three copy-11 instances (random-circuits, xor-chain, multiplier).

**Screen S2.** Same protocol, copies, tick limit and forwarding rule as S1; `base` cells reused from S1. Arms: `kred` (all three); leave-one-out `kred-noused`, `kred-nosqrt`, `kred-nofrac`; add-one `used`, `sqrt`, `frac`. One invocation per copy under the lock, 13 jobs.

## 11:03 Explorer shelved; screens use `sat-bench run` with tick budgets on renamed copies

`ExploreFix` fixed the six findings of the second review (`Explore` at `05d3be1`, simulation: 2% false "promising" on both nulls, 94% detection of ±5). The third review (`ExploreReview3`) found eight new blockers: a kill between a solver's exit and the ledger append still loses the cell; reused incumbent cells are keyed by seed, not by copy content; the copy is reopened after its hash check; the command identity omits the executable path; replay reopens the ledger path instead of using the locked descriptor; resumed units are matched by display name; the simulation still bypasses the session driver's persistence; a wrong model is reported as an opaque "invalid cell".

Decision: stop. Three review rounds have each found six to eight blockers in a 1,500-line tool whose purpose is to save machine time, and this morning's screen S1 shows the simple design is cheap: three arms on four copies of `dev-race` in about 25 minutes, deterministic, with the incumbent's cells reusable because `sat-bench run` records the solver's sha256 and command and each instance's sha256 in every record. The weighted instance sampling, the only part the simple design lacks, would save perhaps half of that. Branch `Explore` stays unmerged with its notes; the third review is summarised here. A screen from now on is: renamed copies with seeds chosen after the candidates are frozen, one `sat-bench run` per copy under the lock with `--tick-limit` in every arm, and one analysis at the end (`scripts/screen-compare.py`, below), which refuses to pair cells whose solver sha256, command or instance sha256 differ from the declared incumbent.

## 11:14 Screen S1: `--focused-phase-cycle` forwarded to a gate, `--sweep` not

`uv run scripts/screen-compare.py --set benchmarks/sets/dev-race.tsv --base base runs/screen-S1-2026-11-24-s1*.jsonl` (raw JSONL in `runs/`, gitignored). Four copies × 292 instances, 5.3·10⁹ ticks; no wall timeout, no wrong answer.

| Arm | s11 | s12 | s13 | s14 | pooled net (+/−) | sign test p | SAT tick ratio (n) | UNSAT tick ratio (n) | families ±3 |
|---|---|---|---|---|---|---|---|---|---|
| base | 245 | 246 | 246 | 245 | | | | | |
| `fpc` | 249 (+4) | 246 (0) | 243 (−3) | 255 (+10) | **+11** (45/34) | 0.26 | **0.952** (427) | 1.020 (521) | multiplier +5, hamiltonian +4, or_randxor +4, coloring +3, unknown +3, clustered-random −3 |
| `sweep` | 243 (−2) | 249 (+3) | 246 (0) | 244 (−1) | 0 (39/39) | 1.00 | 1.308 (425) | 1.193 (518) | multiplier +7, xor-chain +4, cellular-automata +3, random-graph-xorsat +3, brent −3, clustered-random −3, random-modularity −3 |

`fpc` meets the forwarding rule (net +11 ≥ 4; not negative on three copies; tick ratios 0.952 and 1.020 ≤ 1.05). It agrees with yesterday's wall-clock screen on copies 3 and 4 (+5, SAT time 0.876). Its gains are spread over several SAT families, not only the multiplier instance whose mechanism was found yesterday.

`sweep` gains as much as it loses: it fixes xor-chain and, unexpectedly, multiplier circuits (+7), but costs 19 to 31% more work on commonly solved instances. It is a default candidate only with a give-up rule that removes that cost where sweeping finds nothing.

## 11:14 Gate G1 for `--focused-phase-cycle` as default, fixed before it runs

Kissat ships the rule (constant-phase focused intervals, `tools/src/kissat/src/decide.c:178-187`), so this is a parity promotion: mechanism parity (the multiplier instance solved as kissat solves it, yesterday), proofs, and the non-inferiority gate.

- Binary `/tmp/review-bins/sat-solver-8c7d812` for all arms: `base`, `base-twin` (identical command), `fpc` (`--focused-phase-cycle`).
- `dev-race` at 20 s on copies 1000 to 1003; `dev-confirm` at 100 s on copies 1000 and 1001 (`sat-scramble seed=N`, polarities kept, seeds chosen at 11:10 after the candidate was frozen). One `sat-bench run` per copy under the lock, 13 jobs.
- Valid only if the twins differ in at most two statuses per copy, each within 2 s of the limit.
- Pass: (1) pooled solved count of `fpc` not lower than `base` on each set; per-copy counts reported, not a veto; (2) geometric-mean wall ratio on commonly solved instances ≤ 1.10 for SAT and for UNSAT separately where at least 50 are common, otherwise pooled PAR-2 per status ≤ 1.05 times `base`, with the twins' ratio next to it; (3) every UNSAT answer of `fpc` within 3 s on `dev-race` copy 1000 proof-checked (`--proof-check`), none rejected; (4) families moving by three or more and any UNSAT instance lost are named and looked at, not vetoes.
- Deviation from the AGENTS.md wording "with the same sign on every copy or zero": dropped for this gate. With four copies and a per-copy null spread of about 4.5, it rejects a true gain of 2.5 per copy about three times in four (each copy non-negative with probability about 0.71). AGENTS.md amended accordingly for later gates.

## 11:19 Where sweeping's cost sits; congruence back-off not needed

**Sweeping cost by instance size** (S1, `sweep` against `base`, 943 commonly solved cells, geometric-mean tick ratio): base under 10⁸ ticks ×1.64 (434 cells), 10⁸ to 5·10⁸ ×1.16 (274), 5·10⁸ to 2·10⁹ **×0.81** (150), above 2·10⁹ **×0.80** (85). The cost is the one-million-tick floor of a sweeping round on instances that need well under a million ticks in total (theorem-proving ×6.6, fpga-routing ×2.4; such runs last milliseconds), and the work on long runs falls by a fifth. Yet the solved count is unchanged (39 gained, 39 lost), so the long-run saving does not convert into instances at 20 s apart from the families named above. Our sweeping still finds a third to a half of kissat's equivalences on xor-chain (`2026-11-23-SweepGap.md`), so by the mechanism-first rule no conclusion about the technique follows; parity of what it finds comes before any default question. Not pursued today.

**Congruence back-off** (yesterday's item 7) is not needed: on the multiplier copy congruence runs one round (10,196 AND, 28,809 XOR, 251 ITE gates, 86 merges) and does not repeat.

## 11:20 Speed census: on instances both solve we are at kissat's cost; the gap is per family, not general speed

`SpeedCensus` (branch `SpeedCensus` at `8bac40a`, note `2026-11-24-SpeedCensus.md`): 40 `dev-race` instances that both solvers solved on copy 1 yesterday, one per family, run to completion under `perf stat`, one process at a time; 35 usable decompositions of the user-cycle ratio ours/kissat into conflicts × propagations per conflict × cycles per search propagation.

| Group | n | Cycles | Conflicts | Propagations/conflict | Cycles/propagation |
|---|---:|---:|---:|---:|---:|
| all | 35 | 1.033 | 0.966 | 0.981 | 1.091 |
| SAT | 21 | 1.040 | 0.970 | 1.032 | 1.038 |
| UNSAT | 14 | 1.024 | 0.958 | 0.908 | 1.176 |

On this panel our total cost is within a few percent of kissat's, and so is each factor. The individual instances spread widely (0.19 to 7.2), and the large ratios come from conflicts, not from cost per conflict: fpga-routing `4c89e870` 6.5 times kissat's conflicts, matrix-multiplication 3.3, random-graph-xorsat 2.5, parity-games 2.1, sorting-networks 2.0. So general speed is not where the 20-instance distance to kissat lies; it lies in search on particular families, as with multiplier, xor-chain and random-circuits. Consequence: the reduction-rule screen S2 is kept (cheap, already running), but the general-speed lead it came from is weaker than it looked; per-family mechanism hunting by ablating kissat continues (`FamilyGap`: fpga-routing, random-graph-xorsat, parity-games). Selection caveat: the panel is instances both solve, which is exactly where a cost gap would be smallest.

**Random-circuits (`CircuitGap`, branch at `b3009cf`).** With our values for every kissat option that has an equivalent (reduction, probing and elimination schedules, effort, and our missing techniques switched off), kissat still solves all five copies, at 306,000 to 405,000 conflicts against its default 195,000 to 231,000; ours: 668,000 to 769,000 on three copies, unsolved at 1,000,000 on two. Scratch kissat builds moving mode scheduling, minimisation's singleton rule and order, initial scores and stored glue towards ours do not make it fail either. Our parameter choices cost kissat about 1.65 times its conflicts; the agent is bisecting which group carries that.

## 11:26 The census's large per-instance gaps are order effects

`FamilyGap` (branch at `cc87778`) checked the three largest conflict gaps of the census on five renamed copies each before doing anything else: fpga-routing `4c89e870` needs twice kissat's conflicts on 1 of 5 copies, random-graph-xorsat `f4215829` on 1 of 5, parity-games `9962b2bc` on 2 of 5. None is a robust gap; all three dropped after four minutes, no ablation done. The census's per-instance spread is mostly variable-order noise, which agrees with its near-parity averages.

## 11:32 Random-circuits: our elimination effort is a fifth of kissat's; at kissat's value we solve all five copies

`CircuitGap`'s bisection (branch at `a5a8dae`): of our parameter values moved into kissat, the elimination group alone raises kissat's conflicts 1.375 times on the five copies, and restoring it in the combined set brings 1.649 back to 0.983. Our counters on copy 1 at 200,000 conflicts explain why: **two elimination rounds, 274 variables eliminated**, against kissat's five rounds and about 1,000. Our in-search rounds are skipped (`eliminate.rs:49-59`) while 2% (`eliminate_effort_permille = 20`) of the search ticks since the last round stay below twice the setup cost, which on this formula takes about 160,000 conflicts. Kissat's effort is 100 permille.

Reverse intervention in ours (branch `elim` at `ea408f1`: CLI flags `--eliminate-effort` and `--eliminate-int` for existing parameters, default search unchanged, checked on one instance at 30,000 conflicts), five copies, cap 1,000,000 conflicts, one process at a time:

| Setting | copy 1 | 2 | 3 | 4 | 5 | eliminated variables |
|---|---:|---:|---:|---:|---:|---|
| default (`CircuitGap` baseline) | 724,809 | 769,257 | >1,000,000 | 668,275 | >1,000,000 | 269 to 373 at 200k conflicts (2 rounds on copy 1) |
| `--eliminate-effort 100` | **470,654** | **512,226** | **698,066** | **558,415** | **480,026** | 311 to 531 at 200k; 967 to 1,053 by the end of the run (8 to 10 rounds) |
| `--eliminate-effort 100 --eliminate-int 500` | 768,202 | 730,975 | 764,269 | 567,558 | 745,352 | 768 to 882, 23 to 29 rounds |
| kissat default | 201,681 | 230,852 | 209,556 | 195,378 | 229,707 | 997 to 1,061, 5 rounds |

All SAT answers model-checked by our CLI. Kissat's effort closes about half of the distance in conflicts on all five copies; more frequent rounds with the same effort per round do not help. The remaining factor of 2.3 is still unexplained. Correction (12:22, from `ElimParity`'s replay at a fixed 200,000 conflicts): the eliminated-variable counts first written in the last column compared our end-of-run counts with kissat's at 200,000 conflicts; at equal horizons effort 100 reaches 311 to 531, not kissat's 970 to 1,056, so it does not reach kissat's elimination volume either.

**Screen S3, fixed now:** arm `elim100` = `/tmp/review-bins/sat-solver-elim-ea408f1 --eliminate-effort 100 --tick-limit 5300000000`, copies 11 to 14, `base` cells from S1 (search identical without the flag), same forwarding rule as S1.

## 12:22 Elimination parity census: effort is not a general lever; instrument before changing policy

`ElimParity` (branch at `a28ab4c`, note `2026-11-24-ElimParity.md`): 69 families, one instance each, at 50,000 conflicts; then five copies of three chosen instances to solve.

- Effort 100 raises our eliminated-variable count in 27 of 37 comparable rows, but at a fixed 200,000 conflicts on random-circuits it reaches 311 to 531 against kissat's 970 to 1,056: the budget multiplier alone does not give kissat's elimination. The skip rule (a round is dropped while its budget is under twice the setup cost), the units of the budget (ticks for us, resolutions for kissat with a floor of 1,000,000), the conflict schedule and kissat's completion-driven bound are all different and none is isolated yet.
- On random-circuits effort 100 saves a median 32% of conflicts on the four copies both settings solve; on argumentation `8b31606e` it is worse on four of five copies (two unsolved at 2,000,000). Not a general setting, consistent with screen S3 so far (−4 after two copies).
- Kissat's gate extraction changes its elimination counts a lot on cellular-automata `bc71c439` (10,459 to 12,857 eliminated with it, 532 to 4,073 without) but the conflicts to refute go both ways over five copies (UNSAT unchecked). No prize shown for building definition-based elimination.

Decision: no effort change. Next for elimination is instrumentation of our rounds (due, skipped and why, budget offered and used, bound, candidates left) next to kissat's, then one intervention per difference on random-circuits and argumentation copies.

## 12:32 Three more robust losses confirmed on five copies

`FamilyGap` second round (branch at `666ff59`), premise on five renamed copies each, conflicts capped at 2,000,000 or 120 s: subsumptiontest `0c9da400` and `74931e82` and termination-analysis `efc0a77b` (all SAT) need at least twice kissat's conflicts on all five copies (censored runs counted at their bound). Edge-matching `ab0853db` and cellular-automata `bc71c439` do not; register-allocation `b09585f2` is undetermined (all our runs censored, the bound does not show a factor of two). First ablations: kissat without sweeping needs more conflicts on both subsumptiontest instances, but not ours' level on all three copies tested. Sent back to finish the ablation on the three robust instances, with our `--sweep`, `--eliminate-effort 100` and `--focused-phase-cycle` as rows.

## 12:35 Incremental: keep phases, restart the rephase cycle at every call (CaDiCaL's rule)

`IncrPhase` (branch at `abddbc8`, note `2026-11-24-IncrPhase.md`, scratch patch `incrphase-variants.patch`). CaDiCaL 3.1.0 does not reset phase arrays between solve calls; it restarts its rephase schedule one interval after the start of each solve. Four variants on both recorded application traces, three alternating repetitions each, instructions and conflicts deterministic (spread across repetitions below 10⁻⁶), statuses identical in all 24 replays:

| Variant | Backbone: instructions, conflicts, p95 query conflicts | Essentials: instructions, conflicts, max query instructions |
|---|---|---|
| V0 current | 49.92·10⁹, 276,121, 451 | 3.129·10¹², 4,707,929, 58.5·10⁹ |
| V1 reset saved, target, best | 44.89·10⁹, 253,661, 108 | 2.693·10¹², 4,235,296, 59.4·10⁹ |
| **V2 keep phases, restart rephase cycle** | 48.94·10⁹, 271,164, 290 | **2.411·10¹²**, **4,000,260**, **48.4·10⁹** |
| V3 reset only on changed assumptions | same as V1 (no trace repeats an assumption set) | same as V1 |

V2 is CaDiCaL's rule and the best on the long-refutation trace (−23% instructions); V1 is better on the backbone trace's p95 but worse at the essentials maximum. Both raise the backbone p99 (14,320 to 15,992 conflicts for V2). V2 verified on 200/200 queries of each trace by the agent.

Implemented as production code on branch `rephasecall`: `solve_with_assumptions` restarts the cycle (`rephase_count = 0`, next rephase one interval ahead) at every call after the first; spacing uses a new lifetime counter. Single-call search is unchanged by construction. Backbone replay with it: 48.934·10⁹ instructions (the scratch V2, with its extra instrumentation, 48.936·10⁹), statuses identical to main on all 458 queries. Essentials replay and the independent verification of both traces are running; adversarial review requested. It goes into main without a switch if both pass: it is the reference's behaviour, it only acts between calls, and it lowers total work on both traces.

## 12:41 Screen S2: kissat's reduction rules together gain on every copy; forwarded to gate G2

`screen-compare.py` over S1's `base` and S2 (`runs/screen-S2-2026-11-24-s1*.jsonl`), four copies, 5.3·10⁹ ticks, no wrong answer, no wall timeout:

| Arm | s11 | s12 | s13 | s14 | pooled (+/−) | p | SAT ticks / PAR-2 | UNSAT ticks / PAR-2 |
|---|---|---|---|---|---|---|---|---|
| `kred` (all three) | +3 | +4 | +3 | +7 | **+17** (41/24) | 0.046 | 1.003 / 0.915 | **0.952 / 0.793** |
| without use counter | +1 | +2 | +7 | +3 | +13 | 0.17 | 0.998 / 0.956 | 0.985 / 0.835 |
| without √ interval | +5 | 0 | +1 | 0 | +6 | 0.56 | 1.020 / 1.005 | 0.967 / 0.835 |
| without growing fraction | +5 | +5 | +1 | +3 | +14 | 0.15 | 1.030 / 0.982 | 0.966 / 0.803 |
| use counter alone | 0 | +8 | +4 | +2 | +14 | 0.13 | 1.027 / 1.001 | 0.971 / 0.796 |
| √ interval alone | 0 | 0 | −1 | +4 | +3 | 0.80 | 0.988 / 1.016 | 0.987 / 0.872 |
| growing fraction alone | 0 | −2 | 0 | +1 | −1 | 1.00 | 0.999 / 1.094 | 1.004 / 0.935 |

Families moving by three or more for `kred`: battleship +6, hamiltonian +4, coloring +3, or_randxor +3, random-graph-xorsat +3; none negative. The use counter carries most of it, the √ interval adds to it in combination, the growing fraction is neutral. Since this is kissat's policy (parity class), the candidate is the whole policy, `--reduce-kissat`, not a selection tuned on these copies. It meets the forwarding rule on every line.

**Gate G2, fixed now.** Candidate: `reduce` after review fixes (`153820f`, second review pending), rebased on main after G1 is decided, so the incumbent is whatever main is then (with or without `--focused-phase-cycle`). Arms from one binary: `base`, `base-twin`, `kred` (`--reduce-kissat`). `dev-race` at 20 s on new copies 1004 to 1007, `dev-confirm` at 100 s on new copies 1002 and 1003 (seeds fixed now, after the candidate's code was frozen; the review fixes change only boundary rounding, rewrites and tests). Same validity and pass criteria as G1, plus the proof lane: every UNSAT answer of `kred` within 3 s on copy 1004 proof-checked, since this change deletes clauses.

## 12:43 Reduction rules: two review rounds closed; one finding overruled

`ReduceReview` round 1 found no soundness defect and five issues; all fixed on `reduce` (`153820f`, `85fbf99`): the use counter now survives vivification and substitution rewrites (kissat rewrites in place), the removed count truncates `size × (percent / 100)` in kissat's order (pinned by a test at reduction 91 with 90 candidates: 62, not 63), the deadline addition saturates, and the tests now go through `learn()` and `reduce_db`: tier 1 survives 31 reductions after its use, tier 2 two, tier 3 none, a locked reason survives and ages (the test fails if locking is removed). Round 2 confirmed the fixes.

Overruled: the reviewer holds that widening the use counter to five bits must not lower the stored LBD ceiling (from 2²⁶ − 1 to 2²³ − 1). It changes behaviour only for clauses with more than 8,388,607 distinct decision levels (the reviewer's reproducer needs an 8.4-million-literal clause and `vivify_lbd` set just below it) and for `--tier2` values above that ceiling, which validation now rejects. Neither occurs in any run we make; keeping the old ceiling would need a second metadata word per clause. Documented at `clause_db.rs` `LBD_MAX`.

## 12:53 Screen S3: kissat's elimination effort is not a general gain; gate G1 on `dev-race` passes

**S3** (`elim100`, four copies): −7, +3, −3, +4, pooled −3 (30 gained, 33 lost, p = 0.80); SAT tick PAR-2 1.143, UNSAT 0.961; no family beyond random-graph-xorsat +3. Not forwarded. With `ElimParity`'s argumentation result, effort alone stays a random-circuits finding; the per-round instrumentation decides what to change.

**G1, `dev-race` part (20 s, copies 1000 to 1003, 13 jobs under the lock):** twins identical on every copy (0 status differences; time ratios 0.996 and 0.993), so the run is valid.

| Copy | base | fpc | gained / lost |
|---|---:|---:|---|
| 1000 | 247 | 256 | 14 / 5 |
| 1001 | 250 | 248 | 9 / 11 |
| 1002 | 249 | 251 | 13 / 11 |
| 1003 | 246 | 251 | 13 / 8 |
| pooled | 992 | **1,006** | 49 / 35 (p = 0.16) |

Commonly solved: SAT wall ratio 0.985 (421 instances), UNSAT 1.036 (536), both within 1.10; PAR-2 SAT 0.842, UNSAT 1.025. Families: multiplier-circuits +7, ensemble-computation +3. UNSAT instances `base` solves and `fpc` does not (to be looked at, not vetoes): termination-analysis `5ba5f821` (base 19.6 s), set-covering `75cc1f02` (19.7 s), register-allocation `b09585f2` (16.0 s), or_randxor `e6d24729` (14.4 s), cellular-automata `bc71c439` (8.3 s). Four of the five were near the limit for `base`. The `dev-confirm` part and the proof lane are running.

## 13:08 Elimination: 79 of 97 due rounds are skipped; kissat's budget units solve random-circuits at near kissat's conflicts. Screen S4 fixed

`ElimParity` follow-up (branch at `af9b936`; research tracing neutral at 50,000 conflicts on two instances). Per-round traces at 200,000 conflicts on ten copies (random-circuits `303480ca`, argumentation `8b31606e`): our default skips **79 of 97** due rounds because the tick budget is below twice the setup cost; kissat runs 4 to 6 calls with at least 1,000,000 resolution pairs each and eliminates about 1,050 variables (ours 269 to 373). One intervention at a time, conflicts to solve (cap 2,000,000), SAT model-checked:

| Intervention | random-circuits, 5 copies | argumentation, 5 copies |
|---|---|---|
| never skip (budget unchanged) | mixed; seed 2 solved | 0.107 to 7.48× default |
| **kissat budget: resolution pairs, 0.1 × max(Δ search ticks, 10⁷)** | **all five solved, 0.25 to 0.53× default (geomean 0.345), 236k to 397k conflicts** | three better, one worse, one unsolved at 2M |
| kissat conflict schedule | no gain | mixed |
| kissat bound growth (doubling after every call, as 4.0.4 actually does: `eliminate.c` shadows `last_round_eliminated` and releases the schedule before computing `remain`) | near default | near default |

Kissat solves these copies in 154k to 237k conflicts, so the budget unit and floor account for most of the random-circuits distance. A second difference found on the way: our pass stops at the first derived unit (`eliminate.rs:313-316` on main), kissat flushes the unit and continues (`eliminate.c:490-495`); not yet tested separately.

Production version as an opt-in switch, branch `elimbudget` at `5e30906` (`--eliminate-kissat-budget`; binary `/tmp/review-bins/sat-solver-elimbudget-5e30906`, sha256 `793f74fc…`): the round's limit becomes a count of attempted resolution pairs, checked between candidates, no tick limit and no skip. Without the switch the search is unchanged (identical decisions, propagations and ticks at 30,000 conflicts on the xor-chain copy). With it, random-circuits copy 1 solves at 383,526 conflicts (default 724,809), 8 rounds, 1,070 variables eliminated.

**Screen S4, fixed now:** arm `elimkb` = that binary with `--eliminate-kissat-budget --tick-limit 5300000000`, copies 11 to 14, `base` from S1, same forwarding rule as S1. It runs after the G1 confirmation part.

## 13:25 Gate G1 fails its `dev-confirm` line by one instance; `--focused-phase-cycle` goes into gate G2 under an amended rule

**G1, `dev-confirm` part (100 s, copies 1000 and 1001):** twins identical (0 status differences, time ratios 1.004 and 1.002). `fpc` 54 against 56, then 53 against 52: **pooled −1** (8 gained, 9 lost, sign test p = 1.0). SAT: 36 commonly solved, PAR-2 ratio 0.958; UNSAT: wall ratio 1.039 on 63. Families: pythagorean-triples +3, school-timetabling −3. Lost on copy 1000, all SAT: school-timetabling `bcd753d0` (base 23.5 s), maxsat-optimum `d065d395` (53.2 s), multiplier-circuits `e9b4369f` (87.2 s).

Against the rule it started with, **G1 fails**: line (1) requires the pooled count not to be lower on each set, and `dev-confirm` is lower by one. Not promoted; branch `fpcdef` stays unmerged. The rest passed: `dev-race` +14, every time line within tolerance.

The failing line has no tolerance. On 144 instance-copies a change that only perturbs the search flips about 17 instances, so a candidate with no effect fails it about half the time. This is the same mistake as yesterday's PAR-2 line: a "not lower" criterion without a margin. **Amendment, for G2 and later gates** (written into AGENTS.md now): a set fails its solved-count line if the candidate is significantly worse there (one-sided sign test on that set's discordant pairs, p < 0.10); in addition, the net over both sets together must not be negative. Under it a null change fails each set about one time in ten.

**Gate G2, fixed now** (replaces the G2 plan of 12:41). One binary, `reduce` rebased on main (`bf5e608`, `/tmp/review-bins/sat-solver-reduce-bf5e608`, sha256 `6525e3e0…`; main's search unchanged with no switch). Arms: `base`, `base-twin`, `kred` (`--reduce-kissat`), `fpc` (`--focused-phase-cycle`), `fpc-kred` (both). `dev-race` 20 s on copies 1004 to 1007; `dev-confirm` 100 s on copies 1002 and 1003; one invocation per copy under the lock, 13 jobs. Validity as in G1 (twins). Each of `kred`, `fpc`, `fpc-kred` is judged against `base` by: (1) the amended solved-count rule on each set and over both; (2) the time lines of G1 (≤ 1.10 geometric mean on ≥ 50 commonly solved per status, else PAR-2 ≤ 1.05); (3) proofs: every UNSAT answer within 3 s on copy 1004 of `kred` and `fpc-kred` proof-checked, none rejected (G1's proof lane covers `fpc`); (4) families moving by three or more and lost UNSAT instances named. Decision: each switch whose arm passes becomes default; if both pass, the combined arm must pass too, otherwise only the one with the larger pooled `dev-race` gain is taken.

## 13:33 Process changes after the user's question about wasted time

What cost time today: G1 judged by a solved-count line without a margin (about 1.2 machine-hours for an uninformative verdict, `fpc` re-gated inside G2); three `flock` loops racing for the machine in arbitrary order (S3: 13 minutes of compute over 80 minutes; the G1 verdict about two hours late); a parameter-value screen (S3) without a mechanism; counters compared at different horizons; waiting while runs went; agents stopping early.

Changes, all in the repository: `scripts/queue.sh` (one priority queue for the machine; gates 1, screens 2, diagnosis 3; one job per copy); `scripts/screen-compare.py --gate` encodes the gate's lines and prints PASS/FAIL per line, the twin check and the twins' value next to each time line (checked on G1: same numbers as the hand analysis; G1 would pass under the amended rule); AGENTS.md: queue instead of `flock` loops, screens cite a mechanism, counters compared at equal horizons, time boxes are a minimum effort, and the director's work list. G1's proof lane: 96 UNSAT proofs verified, none rejected, 4 inconclusive at the 120 s checker limit (re-check with 3,000 s running).

**Director work list (no machine time needed):**
1. Elimination: a pass that continues after a derived unit, as kissat does (`eliminate.c:490-495`), behind the `elimbudget` switch.
2. Read the S4 losses: more elimination also costs kissat conflicts on random-modularity copy 11 (591,113 with elimination, 176,093 with `--eliminate=0`), so part of S4's SAT cost may be the technique's, not ours.
3. Review the agent notes as they land (`FamilyGap`, `SweepParity`, `SatOrder`) in full.
