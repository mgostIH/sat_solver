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

## 13:49 Elimination: kissat's candidates are incremental; measure the prize in kissat before porting (screen K1, fixed now)

Reading `tools/src/kissat/src/eliminate.c` and `inline.h` for the per-round difference `ElimParity` left open: a kissat variable is an elimination candidate only while flagged; the flag is set for every variable at the start and whenever an irredundant clause containing it is removed (`kissat_mark_removed_literal`, `clause.c:154`), cleared when the variable is tried (`eliminate.c:396`). Each call raises the bound (0, 1, 2, 4, 8, 16) and re-flags all variables (`try_to_eliminate_all_variables_again`) until the bound reaches 16; after that a call happens only if new variables were flagged since the last (`kissat_eliminating`, `eliminate.c:33-37`). Ours tries every variable with occurrences in every round and has no such gate, which fits S4's extra work on commonly solved SAT instances (tick ratio 1.155 after two copies).

S4 so far (two copies): −5, −1; random-circuits +4; SAT tick PAR-2 1.265. Porting the whole scheduling (flags, gate, bound, budget) is a day's work; first measure what kissat's own scheduling is worth.

**Screen K1, fixed now** (wall clock, kissat has no tick limit): copies 11 to 14, 20 s, 13 jobs, queue priority 2 (after G2). Arms: `kissat` (default); `kissat-noelim` (`--eliminate=0`); `kissat-ourelim` (`--eliminateinit=10000 --eliminateint=10000 --eliminateeffort=20 --eliminatebound=0`, the approximation of our values `CircuitGap` used). Decision: if `kissat-ourelim` loses six or more pooled against `kissat` (or the one-sided worse test gives p < 0.10), porting kissat's elimination scheduling is worth building; if not, elimination scheduling is not where our distance to kissat is, and S4's switch is dropped unless S4 itself passes.

## 13:59 Robust losses on subsumptiontest and termination-analysis: sweeping and phases, not decided

`FamilyGap` (merged, notes only; worktree removed). On the three robust losses, five copies each, conflicts to solve (T = censored at 120 s):

- subsumptiontest `74931e82`: default 748k to 820k (one T); with `--sweep` our runs are all censored near 240k because sweeping takes most of the time, and it finds **0 units and 0 equivalences** after about 1,700 environments, where kissat finds 302 sweep units. Kissat refuses candidates with a polarity that has no occurrences or more than the environment clause limit (`sweep.c:1478-1495`); ours takes every representative with any occurrence (`sweep.rs:735-747`). Passed to `SweepParity`.
- subsumptiontest `0c9da400`: our sweeping again finds nothing (kissat: 122 units); kissat without sweeping needs more conflicts but not ours (about 380k against our 480k to 530k).
- termination-analysis `efc0a77b`: `--focused-phase-cycle` solves two of five copies in 2,184 and 2,696 conflicts (kissat 6,549 and 10,489), the other three stay censored; `--eliminate-effort 100` helps three copies. Kissat without stable mode is much slower on it.

No single kissat switch is decisive on these three; the reference census was not completed in the time box. What is established: our sweeping, when on, produces nothing on the subsumption tests where kissat's produces hundreds of units, and the candidate rule differs.

## 14:10 Screen S4: kissat's elimination budget is not forwarded; it trades random-circuits for small instances

`elimkb` (`--eliminate-kissat-budget`) against S1's `base`, four copies: −5, −1, −1, +5, pooled −2 (35 gained, 37 lost, p = 0.91). Ticks on commonly solved: SAT 1.123, UNSAT 1.064 (rule: at most 1.05). Families: **random-circuits +7** (of 20 instance-copies), random-graph-xorsat +3; brent-equations, planning and random-modularity −3 each. Not forwarded.

Where the cost sits: on commonly solved instances that need more than 3·10⁸ ticks the ratio is 1.001 (242 cells); the excess is on small instances, where every round, at least a million resolution pairs over all variables, is large against the run. And on some instances more elimination makes the search itself worse: test-configuration `65138afd` copy 13 needs 297,280 conflicts instead of 74,330 (3,902 eliminated instead of 2,008), and on random-modularity copy 11 kissat too needs 591,113 conflicts with elimination and 176,093 without. Kissat bounds the per-round cost by retrying only variables whose clauses changed since the last call (see 13:49); ours retries all. Whether building that is worth it is K1's question. The G1 proof re-check: the four inconclusive `fpc` proofs verified with a 3,000 s checker limit, so `fpc`'s proof lane is 100 verified, 0 rejected.

## 14:20 Gate G2, `dev-race` part: all three arms pass; together they gain 19

`uv run scripts/screen-compare.py --set benchmarks/sets/dev-race.tsv --base base --twin base-twin --wall --gate runs/gate-G2-race-s100*.jsonl`. Twins valid (one status difference in total, on copy 1005, within 2 s of the limit; time ratios 0.981 and 1.005).

| Arm | 1004 | 1005 | 1006 | 1007 | pooled (+/−) | SAT geo / PAR-2 | UNSAT geo / PAR-2 | families ±3 |
|---|---|---|---|---|---|---|---|---|
| `kred` | +4 | +1 | +7 | 0 | **+12** (42/30) | 0.986 / 0.872 | 0.981 / 0.969 | hamiltonian +4, sorting-networks −3, termination-analysis −3 |
| `fpc` | −1 | +1 | −3 | +5 | +2 (38/36) | 0.995 / 1.011 | 1.022 / 0.975 | multiplier-circuits +6, planning −3 |
| `fpc-kred` | +5 | +3 | +8 | +3 | **+19** (52/33, p = 0.05) | 0.991 / 0.821 | 0.983 / 0.916 | multiplier-circuits +7, cardinality-constraints +3 |

The reduction rules repeat the screen (+17 in work units there, +12 in wall time here). `fpc` alone is near zero on these copies (it was +14 in G1 and +11 in S1), but with `kred` it adds the multiplier-circuits family again and the combination is positive on every copy. `dev-confirm` and the proof lane are running.

## 14:39 Ready for G2's verdict; what follows

Prepared while `dev-confirm` runs: branch `kreddef` (`4f74169`) carries both default flips (`--focused-phase-cycle` and the three reduction rules, with `--no-focused-phase-cycle` and `--no-reduce-kissat`, differential configurations `default-without-focused-phase-cycle` and `default-without-kissat-reduce`, README). Its default search equals the gate's `fpc-kred` arm and its `--no-…` pair equals `base` (same decisions, propagations and ticks at 30,000 conflicts on the xor-chain copy). Its IPASIR library verifies 200 of 200 queries on both application traces (backbone 156 SAT / 44 UNSAT, essentials 86 / 114). Workspace tests, clippy and fmt are queued at priority 1.

Machine queue after G2 (priority order): tests for `kreddef`; K1 (kissat's elimination scheduling prize); `SatOrder`'s premise and ablation jobs. If G2 passes and `kreddef` merges, the next screen needs a new `base` on copies 11 to 14 (the default changes), queued then.

## 14:49 Sweeping: `SweepParity` finds where the yield gap is; batched flips merged-ready; screen S5 fixed

`SweepParity` (merged, notes and research patches only; 205 refutations proof-checked). Per-round traces of both solvers on five xor-chain copies and two zero-yield controls (fpga-routing `10f58658`, brent-equations `18babbd2`), then one intervention at a time:

- The yield gap is effort, not queue completion or depth growth: kissat funds a second sweep in productive probing episodes; a repeat of a productive round recovers 46 to 84% of the gap at 100,000 conflicts. Candidate eligibility by polarity counts (`FamilyGap`'s lead) changes nothing on xor-chain.
- The cost on zero-yield instances was our partition refinement after every successful flip of the first model: refining once at the end gives the same classes (each flipped variable would become a dropped singleton) and cuts the fpga round from 7.1M to 1.95M work ticks.
- A floor of 10M ticks per round **only after an equivalence has been proved** refutes all five xor-chain copies in 110,504 to 130,036 conflicts (0.29 times stock sweeping, all proofs verified) and is identical to stock sweeping on the ten zero-yield cells. A global 10M floor costs 4.4 times the no-sweep work on fpga-routing.

Implemented on branch `sweepbatch` (`a820b22`): the one-pass flip filter (`drop_flipped`, with a test against sequential refinement on 500 random cases; reviewed, one finding fixed: the pass is charged at the first flip so the work limit sees it; same search on uninterrupted runs, verified at 20,000 conflicts on xor-chain and fpga copies, sweep work 12.5M to 7.6M and 11.4M to 3.6M ticks) and an opt-in `--sweep-yield-floor TICKS`. Xor-chain copy 11: `--sweep` 456,410 conflicts, 15.7 s; with `--sweep-yield-floor 10000000` 111,212 conflicts, 4.5 s.

**Screen S5, fixed now** (mechanism: the two `SweepParity` results above): binary `/tmp/review-bins/sat-solver-sweepbatch-a820b22` (sha256 `7ca459f7…`; without `--sweep` the search is main's), arms `sweepb` (`--sweep`) and `sweepy` (`--sweep --sweep-yield-floor 10000000`), `--tick-limit 5300000000`, copies 11 to 14, `base` from S1, forwarding rule of S1. Queue priority 2, after K1. If `sweepy` is forwarded, its gate runs against the new default (G2's outcome).

## 15:04 Elimination scheduling ported (unscreened, waits for K1)

While the machine ran G2, `elimbudget` got the rest of kissat's scheduling under the same switch (`fbdf642`): candidate marks (new variables, every variable of a deleted irredundant clause), candidates cleared when tried, bound 0, 1, 2, 4, 8, 16 one step per round with every variable retried, and at 16 a round only after new marks. Single-process checks: random-circuits copies 1 and 2 solve at 375,659 and 303,752 conflicts (8 and 7 rounds, about 1,080 variables eliminated); test-configuration `65138afd` copy 13 still needs 298,624 conflicts (default 74,330) and now eliminates 4,867 variables, more than kissat's 2,931 (kissat: 154,780 conflicts, 129,373 without elimination). So the port eliminates more than kissat on that instance, and some restriction of kissat's is still missing (candidates: its occurrence and clause-size limits, two inner rounds per call, flushing units). Not screened; K1 decides whether to continue.

## 15:17 Gate G2 verdict: kissat's reduction rules become the default; `--focused-phase-cycle` does not

`uv run scripts/screen-compare.py --set benchmarks/sets/dev-race.tsv --set benchmarks/sets/dev-confirm.tsv --base base --twin base-twin --wall --gate runs/gate-G2-*-s100*.jsonl`. Twins valid on both sets (one status difference on `dev-race` copy 1005 and one on `dev-confirm` copy 1003, each within 2 s of the limit).

| Arm | `dev-race` (4 copies) | `dev-confirm` (2 copies) | over both | `dev-confirm` time lines | gate |
|---|---|---|---|---|---|
| `kred` | +12 (42/30) | 0 (8/8), worse p = 0.60 | +12 | SAT PAR-2 0.900, UNSAT geo 1.022 | **pass** |
| `fpc` | +2 (38/36) | −2 (6/8), worse p = 0.40 | 0 | SAT PAR-2 1.016, UNSAT geo 1.000 | pass |
| `fpc-kred` | +19 (52/33) | −8 (6/14; copy 1003: 0/9), worse p = 0.058 | +11 | **SAT PAR-2 1.231** | **fail** |

Decision by the rule fixed at 13:25: both single arms pass, the combined arm fails, so only the one with the larger pooled `dev-race` gain is taken: **`--reduce-kissat` becomes the default**. `--focused-phase-cycle` stays opt-in: over two gates and two screens it is +14, +2 (wall) and +11, +5 (screens) on `dev-race` but −1 and −2 on `dev-confirm`, and it does not combine with the new reduction rules on `dev-confirm`. The nine `fpc-kred` losses on confirm copy 1003 are mostly instances that the single arms also lose there (random-graph-xorsat `19305642` is lost by all three arms; heule-nol `0d81711a`, miter `567964f0`, ensemble-computation `d6402b48` by `kred` too), so they look like order effects on one copy, but the rule is applied as written.

Proof lane (copy 1004, 3 s): `kred` 99 UNSAT proofs verified, 0 rejected, 4 inconclusive at the 120 s checker limit (re-check with 3,000 s running); `fpc-kred` 100 verified, 3 inconclusive. UNSAT instances lost by `kred` (named, to be looked at): `dev-race` none beyond the families listed at 14:20; `dev-confirm` miter `567964f0` (base 80.8 s), ensemble-computation `d6402b48` (35.7 s), offset by register-allocation `c9af5b23` gained.

Branch `kreddef` reset to the reduction-only default (`cb6a17a`, rebased on main): its default search equals the gate's `kred` arm (same decisions, propagations and ticks at 30,000 conflicts); workspace tests (100 unit, 34 differential), clippy and fmt pass (queue job `tests-kreddef`). Merge after the proof re-check and the IPASIR trace verification, both running.

**`SatOrder` (merged, notes only): negative.** On the 37 SAT instances whose status depends on the variable order for us, kissat is not more order-robust: 108 of 148 cells solved against our 105, conflict spread lower on only 15 of 34 instances (median 5.96 times against our 4.19). The premise failed, so no ablation was run and nothing is to be ported.

## 15:39 K1: kissat's elimination is worth about 16 instances to kissat, its scheduling over ours about 8: continue the port

Wall clock, 20 s, copies 11 to 14, kissat 4.0.4 (`runs/screen-K1-2026-11-24-s1*.jsonl`):

| Arm | s11 | s12 | s13 | s14 | pooled (+/−) | worse p | SAT / UNSAT PAR-2 |
|---|---|---|---|---|---|---|---|
| kissat | 265 | 268 | 266 | 263 | | | |
| `--eliminate=0` | −4 | −6 | −6 | 0 | **−16** (29/45) | 0.040 | 1.115 / 1.220 |
| our schedule values | −8 | −1 | −2 | +3 | **−8** (31/39) | 0.20 | 1.043 / 1.208 |

By the rule fixed at 13:49 (a loss of six or more pooled), porting kissat's elimination scheduling is worth building. Families losing with our values in kissat: battleship −4, termination-analysis −4, hardware-model-checking −3. The port on `elimbudget` (`fbdf642`) still eliminates more than kissat on test-configuration; `ElimParity` goes back to find the remaining difference before the port is screened.

## 15:46 kissat reduction rules merged as default; sweep flip filter merged

- The four G2 proofs that were inconclusive at 120 s are verified at 3,000 s (`runs/gate-G2-proofs-recheck.jsonl`): 103 of 103 kred proofs verified, none rejected. IPASIR traces with the kred-only library `libsat_ipasir-kreddef-cb6a17a.so`: bones 200/200, essentials 200/200 verified.
- Merged `kreddef` (`cb6a17a`, merge `3506460`): `--reduce-kissat` is the default, `--no-reduce-kissat` restores the old rule. Merged the reviewed part of `sweepbatch` (`55b2d1b`, merge `fe2b2f8`); the unreviewed `--sweep-yield-floor` commit waits for screen S5. Workspace tests queued at priority 1.
- New tick base for screens: `/tmp/review-bins/sat-solver-kreddef-cb6a17a` (sha256 961751a3…), copies 11 to 14, queued as B2 behind ElimParity's diagnosis jobs. S1's base cells remain the base for screens of branches cut before the merge (S5).
- K1 had another rule check: ElimParity was sent back (15:39) to find why the port eliminates 4,867 variables on test-configuration where kissat eliminates 2,931.

## 15:47 My "port over-eliminates" was an unequal-horizon comparison; S6 screens the port

ElimParity: on test-configuration 65138afd copy 13 at the same 120,000 conflicts the port has eliminated 2,928 variables and kissat 2,931 (50,000: 2,901 and 2,911). My 4,867 against 2,931 compared final counters at 298,624 and 154,780 conflicts, the error the rule on equal horizons exists for. With elimination counts at parity there is no missing restriction to find, so the port goes to screen S6 now (`/tmp/review-bins/sat-solver-elimbudget-fbdf642`, sha256 55a84a4b…, `--eliminate-kissat-budget`, 5.3e9 ticks, copies 11 to 14, against S1's base; forward rule: net ≥ +6 pooled with no copy below −3, and SAT and UNSAT tick ratios ≤ 1.10, as for S2). ElimParity finishes with an equal-horizon counter table (port, default, kissat; 50k and 120k conflicts; test-configuration and two K1 losers) and stops. It had queued ten single-instance five-process jobs; I asked for one 13-job invocation instead and wrote that into AGENTS.md.

## 15:53 ElimPort note merged: partial counter parity, and the port's elimination is expensive in ticks

Equal-horizon table (eliminated variables, default / port / kissat): test-configuration 65138afd s13 at 50k 1,933 / 2,901 / 2,911, at 120k – / 2,928 / 2,931; battleship 2dd79829 s11 at 50k 0 / 78 / 77, at 120k 0 / 156 / 78 (the port's bound-4 round at 88k conflicts; kissat has not got there); termination-analysis 5ba5f821 s13 at 50k 1,558 / 1,812 / 1,652, at 120k 1,796 / 1,868 / 2,030. Parity on counts is good at 50k and drifts later, because the bound schedules advance at different conflict counts. Kissat attributes 1,930 of its first 1,942 eliminations on test-configuration to gates, but `--extract=0` does not change the count there.

Cost lead (`[INFERENCE]` until measured in common units): the port spends 12.9% of its ticks in elimination at 50k on test-configuration against 2.0% for the default with two thirds of the eliminations; kissat reports 3.3% of CPU time. If S6 shows a SAT tick ratio above 1.10, the cost of our elimination per resolvent is the next thing to compare (cycles under `perf stat` on the same horizon), not the schedule. Five-copy solve comparison (`ElimParity-secondary`, one 13-slot job) is still queued; I fixed its job file, which pointed into the removed worktree.

## 16:00 S5: the yield floor adds nothing on dev-race; sweeping with the flip filter is +5 but costs SAT ticks

Ticks 5.3e9, copies 11 to 14, against S1's base (`runs/screen-S5-2026-11-24-s1*.jsonl`):

| Arm | s11 | s12 | s13 | s14 | pooled (+/−) | SAT / UNSAT tick geo | families ≥3 |
|---|---|---|---|---|---|---|---|
| `--sweep` (flip filter) | 0 | +3 | +3 | −1 | +5 (40/35) | 1.214 / 1.104 | multiplier +7, xor-chain +4, cellular-automata +3, random-graph-xorsat +3, brent −3, clustered-random −3 |
| `--sweep --sweep-yield-floor 1e7` | 0 | +3 | +3 | −3 | +3 (42/39) | 1.215 / 1.146 | multiplier +7, xor-chain +4, brent −3, clustered-random −3 |
| floor vs plain sweep | 0 | 0 | 0 | −2 | −2 (12/14) | 0.996 / 1.024 | random-modularity +3 |

Sweeping alone was 0 in S1 before the flip filter; now +5, not significant (p = 0.64). The yield floor is not forwarded: its xor-chain gain (456k to 111k conflicts on one copy) does not show at this budget, where plain sweeping already gains the same 4 xor-chain instance-copies. The commit stays on `sweepbatch` unmerged, recorded as a negative result. Sweeping stays opt-in: it costs 1.21 in SAT ticks. Multiplier-circuits +7 on every copy is the family signal; SweepUnits' result (environment size and per-query conflict cap) decides whether sweeping gets another screen.

## 16:10 S6: the elimination port is −1 in our solver; not forwarded, cost is the open question

`--eliminate-kissat-budget` (fbdf642) against S1's base, ticks 5.3e9, copies 11 to 14 (`runs/screen-S6-2026-11-24-s1*.jsonl`): −3, −1, −2, +5, pooled **−1** (44/45), SAT / UNSAT tick geo 1.147 / 1.083, PAR-2 1.099 / 1.099. Families: random-circuits +8 and battleship +4 (the families where kissat's schedule wins in K1 too), puzzle −5, clustered-random −3, edge-matching −3. Rule (+6 pooled) not met; not forwarded.

The same schedule is worth about 8 instances to kissat (K1) and nothing to us. Its counts match kissat's at equal horizons, so the difference is cost: the port charges 1.15 in SAT ticks across the board. ElimCost (spawned 15:54) measures elimination cycles per resolvent against kissat; if ours is several times kissat's, cheaper elimination comes before another schedule screen. The random-circuits and battleship gains are the mechanism to keep.

## 16:21 SweepUnits merged; S7 screens kissat-shaped sweep environments

SweepUnits (note `2026-11-24-SweepUnits.md`, merged): our sweeping visits every seed that gives kissat a unit on the two subsumptiontest instances, but builds environments of 85 to 2,048 clauses where kissat's productive ones have 6,728 to 17,431. On kissat's exact environments our mini-solver returns UNKNOWN at its 1,000-conflict query cap and refutes (DRUP verified) at about 6k conflicts. Kissat only accepts seeds whose positive and negative counts both fit the clause cap, lets the cap grow after empty rounds, and checks the cap between variable expansions. That policy plus no query cap gives units on all ten copies and 13.4% fewer conflicts (still at least 2× kissat). Kissat without sweeping needs 2.5 to 3.5× its default conflicts there (FamilyGap), so sweeping is a real part of that gap. Side effect worth more than the units: the kissat-shaped policy builds 3 to 9 environments where ours builds 744 to 1,059, and its extraction costs about 46M ticks at 120k conflicts against 2,186M; sweeping's tick cost (SAT 1.21 in S5) is what keeps it opt-in.

S7 (queued, priority 3 behind ElimParity's five-copy job): scratch branch `sweepenv` `b83899e` (the note's patch on main; three sweep unit tests that pin the old caps fail and are not updated yet) against main `7517263` with `--sweep`, base B2 (default, `runs/screen-B2-2026-11-24-s1*.jsonl`), ticks 5.3e9, copies 11 to 14. Arms: `sweep` (main), `sweepenv`, `sweepenv-nocap` (query cap off). Rules fixed now: an arm goes to a default gate if pooled net against base ≥ +6 and SAT and UNSAT tick geo ≤ 1.10; otherwise the policy replaces our sweeping (opt-in) if it beats `sweep` by ≥ +4 pooled with lower tick cost; otherwise it is recorded as negative.

## 16:23 Elimination port on five copies; FpcLong spawned

ElimParity's five-copy solve job (`/tmp/ElimPort/secondary.jsonl`, 110 s cap, wall seconds under shared load): random-circuits 303480ca: default 2 of 5 (50, 54 s), port 5 of 5 (10 to 40 s), kissat 5 of 5 (3.1 to 4.4 s). Test-configuration 65138afd (UNSAT, unchecked): default 1.4 to 3.0 s, port 1.6 to 8.4 s, kissat 1.9 to 13.3 s. The port is the elimination schedule random-circuits needs, and that family is still 3 to 10 times slower than kissat with it.

Gate G2 again, fpc on top of kred (the question now that kred is default): dev-race +7 (47/40, p = 0.52), dev-confirm −8 (4/12, worse p = 0.038; copy 1003 0/9). The confirm losses are satisfiable runs that kred solves in 13 to 88 s; hamiltonian-cycle ef64bc4d and school-timetabling bcd753d0 lose on both copies. FpcLong (spawned 16:23) checks the premise on five copies with kissat's constant-phase intervals ablated, and stops early if the losses are noise near the limit.

## 16:51 S7: kissat-shaped sweep environments +21 against the default, but fail the tick-time line; the cost is the 1M-tick floor on trivial runs

Ticks 5.3e9, copies 11 to 14, base B2 (default with kred). `runs/screen-S7-2026-11-24-s1*.jsonl`:

| Arm | s11 | s12 | s13 | s14 | pooled (+/−), p | SAT / UNSAT tick geo | SAT / UNSAT PAR-2 |
|---|---|---|---|---|---|---|---|
| `--sweep` (main) | −1 | +2 | +8 | +3 | +12 (40/28), 0.18 | 1.128 / 1.102 | 0.883 / 0.868 |
| `sweepenv` | −2 | +10 | +5 | +8 | **+21** (45/24), 0.015 | 1.189 / 1.113 | 0.799 / 0.931 |
| `sweepenv-nocap` | −3 | +10 | +5 | +8 | +20 (45/25), 0.022 | 1.187 / 1.107 | 0.804 / 0.929 |
| `sweepenv` vs `--sweep` | −1 | +8 | −3 | +5 | +9 (40/31), 0.34 | 1.040 / 1.013 | 0.901 / 1.076 |

Families: multiplier-circuits +6, xor-chain +4, hamiltonian +4. Against the rules fixed at 16:21: no arm goes to a default gate (tick geo 1.19 > 1.10), and `sweepenv` does not replace our sweeping (+9 but tick cost 1.04, not lower). Removing the query cap adds nothing at this budget.

Where the tick-time cost sits (geo ratio of `sweepenv` to base by base ticks, commonly solved): SAT 2.4 to 2.5 at 1e4 to 1e5 ticks, 1.86 at 1e6, 1.21 at 1e7, 1.10 at 1e8, **0.76 at 1e9**; UNSAT 2.1 to 2.3 below 1e6, about 1.0 to 1.1 above, 0.9 at 1e8. On 68fb9e86 (231 variables, solved after 1 conflict) the preprocessing sweep at conflict 0 spends 1.60M ticks against 0.30M for the whole default run: the budget floor `sweep_min_effort` = 1M ticks, the same floor as kissat's (kimits.h `mineffort` 10M reference × 100‰), applied before any search. In wall time this is milliseconds; in a tick screen's geometric mean it is a factor of 2 to 6 on 109 of 197 commonly solved runs under 2M ticks.

S8 (queued, priority 2, ahead of new diagnosis): `sweepenv` with `--sweep-min-effort 0` and `100000`, same copies and base. Rule fixed now: an arm with pooled net ≥ +6 against base and tick geo ≤ 1.10 for SAT and UNSAT goes to a review and a wall-clock gate as the new default with sweeping on. If both arms keep net ≥ +6 but miss the geo line only through runs under 1e6 ticks, the best arm gets a 20 s wall-clock screen on copies 11 to 14 before any gate. Otherwise sweeping stays opt-in and `sweepenv` is kept as the better opt-in after review.

## 17:01 sweepenv review: two resource blockers fixed; S8 amended before it started

SweepEnvReview (adversarial, static) found:
1. **Blocker:** a dense secondary expansion can copy most of the formula, because the clause cap is checked only between expansions (kissat has the same overshoot). Example: `(x ∨ h)`, `(¬x ∨ h)` and 2^20 clauses with `h`.
2. **Blocker:** flip work is not charged to the round budget. With two 100,000-literal clauses (positive and negative), the flip pass makes about 5e9 literal inspections. Kissat counts flip ticks in its kitten budget.
3. **Should-fix:** eligibility used the cap's five-doubling limit, so small configured caps froze.
4. **Notes:**
   - No soundness, proof or incrementality defect: tombstoned clauses cannot enter an environment, and root-false literals are stripped using proof-visible units.
   - Empty rounds halved our delay where kissat bumps it.

Fixes on `sweepenv` `14b3af3` (mine; solver-core):
- hard bounds per environment of four times the clause cap in clauses and 64 times it in literals, checked before a whole clause is admitted;
- a new `sweep_flip_ticks` stat, charged to the round budget through `sweep_charged()`;
- a shared `sweep_cap()` that keeps doubling up to the maximum (defaults unchanged);
- empty rounds bump the delay.

Four regression tests come from the reviewer's cases. The 22 sweep unit tests pass and clippy is clean; workspace tests are queued at priority 1. The second review round goes to the same reviewer.

S8 had not started, so I replaced its binary with `14b3af3` (sha256 d7192ea1…) and added the fixed policy at the default floor as a third arm (`sweepenv2`, `sweepenv2-floor0`, `sweepenv2-floor100k`). The rule fixed at 16:51 applies to each arm unchanged.

## 17:06 sweepenv review round 2: extraction now charged; S8 restarted as S8b on 55f938a

Second round (`14b3af3`):
- **One blocker:** seeds whose clauses exceed the literal bound were scanned in full and rejected for free. With two 100,000-literal clauses this is 1e10 inspections in one round.
- The memory and flip fixes hold.
- Tests to tighten: the empty-cycle test did not tell old from new, and the flip test depended on random phases.

Fixes on `55f938a`:
- a new stat `sweep_gather_ticks` charges per-environment extraction to the round budget;
- a too-wide clause is rejected as soon as it crosses the bound;
- empty environments skip the mini-solver;
- the empty-cycle test now asserts the delay bump;
- a new test checks eligibility after the sixth doubling;
- the flip test uses fixed phases;
- a new test covers rejected wide clauses.

24 sweep unit tests pass, and workspace tests are queued at priority 1. The first test job ran on a half-edited tree and failed to compile; it does not count.

The accounting changes alter search, so I killed S8 three minutes into copy 11, deleted its partial output, and requeued the same three arms as S8b on `/tmp/review-bins/sat-solver-sweepenv-55f938a` (sha256 6b17a60d…). The rule is unchanged. Third review round requested.

## 17:09 sweepenv review round 3: two should-fix items fixed; S8b switched to 6f4e236 before it started

Third round (`55f938a`), no blockers:
- One environment could still scan a whole index before the charge took effect. Fix: extraction now polls the round's remaining allowance.
- The early cutoff for wide clauses could end an extraction on a clause that is root-satisfied further on. Fix: such a clause is now passed over.
- The reviewer agrees index construction stays outside the round allowance, as in kissat (sweep.c:53–67, 140–146).

Fixes are on `6f4e236`, with a test for each, 26 sweep unit tests passing and clippy clean. S8b had not started, so its jobs now run `/tmp/review-bins/sat-solver-sweepenv-6f4e236` (sha256 ad8efde4…). The queued workspace tests will build the same head. A fourth round has been requested.

## 17:14 ElimCost merged: elimination cost per resolvent; low priority for the default

Cycles per committed resolvent at 50k conflicts (default / port / kissat): test-configuration 19,143 / 45,741 / 10,715; termination-analysis 5ba5f821 9,522 / 22,310 / 84,212 (kissat's forward subsumption is 84% of its elimination there); 546f8e06 13,956 / 24,452 / 10,271. Exact duplicate checks of resolvents (`eliminate.rs:250–282`, no kissat counterpart in `resolve.c:189–245`) take 38 to 39% of the port's elimination samples. A scratch fingerprint vector cut elimination cycles by 11 to 16% with identical search. Elimination ticks per cycle are 0.79 to 0.95 of propagation's, so tick screens do not penalise elimination.

Priority: the default spends about 2% of its ticks in elimination, so a 16% cut is worth about 0.3% overall. It matters only if the kissat schedule (S6: −1, random-circuits +8) comes back, where elimination is 8 to 13% of ticks. Parked on the work list with ElimCost's next step (reuse resolvent storage, mark the first antecedent once per outer loop, keep exact deduplication) and the observation that the port's third pass on test-configuration spends 294M cycles and emits nothing.

## 17:17 sweepenv merged (opt-in); ConcolicTrace spawned

Proof lane for `6f4e236` with `--sweep`: 12 small UNSAT instances verified, then 10 runs on xor-chain, random-graph-xorsat, hamiltonian and cellular-automata copies, all `unsat_proof_verified`. Those runs include proofs with 705 sweep units and 4,295 equivalences, and with 53 / 3,118 (`runs/sweepenv-proofs{,2}-6f4e236.jsonl`). Review round 4: correct, no blockers for an opt-in merge. Workspace tests passed on the same head (queue job `tests-sweepenv-55f938a`, which built `6f4e236`).

Merged as `e9f3954`; main's crates are identical to the branch head. `--sweep` stays off by default; S8b decides whether it goes to a default gate.

ConcolicTrace (spawned 17:15, 2 h minimum) builds the first incremental traces from a real concolic or symbolic-execution workload (research-directions item 2), without root.

## 17:40 S8b: no arm reaches +6; the reviewed sweepenv lost most of S7's gain. S9 asks which fix cost it

Ticks 5.3e9, copies 11 to 14, base B2, binary `sweepenv-6f4e236` (`runs/screen-S8-2026-11-24-s1*.jsonl`):

| Arm | s11 | s12 | s13 | s14 | pooled (+/−) | SAT / UNSAT tick geo | SAT / UNSAT PAR-2 |
|---|---|---|---|---|---|---|---|
| `--sweep` (floor 1M) | −3 | +1 | +5 | −1 | +2 (35/33) | 1.140 / 1.091 | 1.006 / 0.959 |
| floor 0 | +4 | 0 | +3 | −3 | +4 (35/31) | 1.027 / 0.999 | 0.978 / 0.943 |
| floor 100k | +2 | 0 | +6 | −4 | +4 (39/35) | 0.984 / 1.035 | 0.968 / 0.979 |

By the 16:51 rule: no arm has net ≥ +6, so no default gate. Sweeping stays opt-in with the merged policy. Removing the floor does what the mechanism said: the tick-time line drops to 1.03 / 1.00.

The pre-review `sweepenv` (`b83899e`) made +21 on the same copies and budget (S7); the reviewed one makes +2. Two review fixes change behaviour on ordinary instances: empty rounds now bump the sweep delay (kissat parity), and per-environment extraction is charged to the round budget (my choice; kissat charges only kitten ticks, sweep.c:53–67). S9 (queued now, `runs/screen-S9-2026-11-24-s1*.jsonl`) runs two scratch variants of main `8b00cdd` on branch `sweepablate`:
- V1 `ff68449` (sha256 001255d2…): empty rounds halve the delay again;
- V2 `33b48a8` (sha256 b50f5f64…): extraction is bounded by the remaining allowance but not charged.

Rule fixed now: a variant that recovers ≥ +10 pooled against base names the cost. The shippable fix is then designed around that mechanism and screened again; neither scratch variant is merged as it stands, because V2 reopens the reviewer's worst case.

## 17:42 ConcolicTrace merged: first symbolic-execution incremental traces

Two incremental SMT-LIB sessions from a symbolic unit-test generator (VectorCAST/ATG, SMT-LIB 2025 incremental release, QF_ABVFP; CC BY 4.0), bit-blasted by Bitwuzla 0.11.0. The SAT stream is captured from CaDiCaL's native API log and converted to `.icnf`; push/pop map to selector literals that are assumed at each solve and fixed as units at pop. `scripts/capture-vectorcast-traces.sh` regenerates both byte-for-byte without root.

| Trace | Calls (SAT/UNSAT) | variables, last | clauses, last | assumptions/call mean (max) | sum of solves, ours / CaDiCaL | p95 µs, ours / CaDiCaL |
|---|---|---|---|---|---|---|
| robotics | 105 / 0 | 1,642 | 4,590 | 27 (110) | 1.6–1.9 / 3.3–3.4 ms | 24–33 / 35–53 |
| automotive | 168 / 5 | 14,613 | 66,135 | 52 (134) | 27.1–27.5 / 30.8–32.4 ms | 401–408 / 366–448 |

All 273 models were checked, and all five UNSAT cores were verified with kissat proofs. These are microsecond queries: they measure per-call overhead, not search. Two short, mostly satisfiable streams rank no solver. They are regression workloads for incremental use and the first real-shaped latency baseline. Next on this line: larger sessions (other markets, or KLEE logs turned into a session) once incremental work is the focus.

## 17:53 FpcLong merged: our forced phases have kissat's opposite signs; S10 screens the parity fix

FpcLong ran five copies each of the five G2 losers, 300 s each:
- Our fpc solved 19/25 and the default 21/25; kissat solved 21/25 with its constant phases and 22/25 without them.
- The slowdown criterion held on 3 of 5 instances (school-timetabling, pythagorean-triples, random-graph-xorsat). The hamiltonian-cycle losses did not repeat on fresh copies.
- On the 17 pairs both arms solved, fpc needed 1.27 times the conflicts.
- At equal horizons the first divergence is the forced decision at the second mode switch: our forced sign is false/true where kissat's is true/false (`solver.rs:2046–2047` against kissat's `decide.c`). Kissat's first forced period is also about 1,000 conflicts where ours is 1,586 to 15,803.
- Swapping our signs to kissat's (scratch binary, sha256 5afae0a2…) rescued some runs on the five losers but lost others; pooled conflict ratio against the default was 1.33.

The sign difference is a port error, whatever its effect on five selected losers. S10 (queued after S9) screens it broadly. Arms: `fpc` (main `8b00cdd`) and `fpc-ksign` (`/tmp/review-bins/sat-solver-fpcksign-7517263`), against B2, copies 11 to 14, 5.3e9 ticks. Rules fixed now:
- the kissat signs replace ours in `--focused-phase-cycle` if `fpc-ksign` is not worse than `fpc` pooled (net ≥ 0), because they are parity;
- an fpc arm goes to a default gate only with net ≥ +6 against base and tick geo ≤ 1.10;
- the cadence difference (forced-period length) is the next parity item if the signs do not close the gap.

## 17:54 Correction before S10 starts: the sign difference is the initial-phase convention, not a port error

I checked the source myself. kissat `decide.c:178–187` forces `INITIAL_PHASE` in the second interval and `-INITIAL_PHASE` in the fourth. Our `solver.rs:2045–2047` does the same with `config.initial_phase`. The rule is the same; the default initial phase differs: kissat's `phase` option is 1 (true, options.h:87), ours is false (config.rs:283). On 2026-11-23 the multiplier 157c7496 was solved by our fpc with false signs, and not with `--initial-phase true` plus fpc. So `fpc-ksign` is a hybrid (true/false forced signs, false initial phase elsewhere), not parity, and the 17:53 entry's "port error" is wrong.

S10 rule amended before it runs: `fpc-ksign` replaces our signs only with net ≥ +4 against `fpc` pooled (a non-parity tweak needs a gain, as for screens). The default-gate line (≥ +6 against base, tick geo ≤ 1.10) is unchanged. The cadence difference (kissat's first forced period is about 1,000 conflicts, ours 1,586 to 15,803) is the parity item; it comes after S10.

## 18:00 S9: charging extraction to the mini budget cost the yield; S11 screens a separate extraction allowance

S9 against B2, copies 11 to 14 (`runs/screen-S9-2026-11-24-s1*.jsonl`):

| Variant | s11 | s12 | s13 | s14 | pooled (+/−), p | SAT / UNSAT tick geo |
|---|---|---|---|---|---|---|
| V1 (empty rounds halve the delay) | −2 | 0 | +5 | −1 | +2 (34/32) | 1.140 / 1.089 |
| V2 (extraction not charged) | +2 | +4 | +8 | −2 | **+12** (41/29), 0.19 | 1.148 / 1.094 |

By the 17:40 rule, V2 names the cost. Per-environment extraction is 20 to 35% of mini-solver work on four sweep-heavy instances at 100k conflicts (`--stats`), and taking it out of the mini budget costs about ten instance-copies. The delay rule (V1) is neutral.

Shippable form on branch `sweepgather` `a09d73f` (sha256 60682adf…; test rename `6b1e0ed`): the mini budget charges mini-solver, setup and flip work only, as kissat does (sweep.c:53–67). Extraction gets a separate per-round allowance of the same size, polled inside extraction, so the reviewer's worst cases stay bounded per round. The 26 sweep tests pass, and review round 5 is requested.

S11 (queued after S10): `sweepgather` at floor 1M and at floor 100k, against B2. Rule fixed now:
- an arm with net ≥ +6 and tick geo ≤ 1.10 for SAT and UNSAT gets a wall-clock default gate (after review, the proof lane and tests);
- otherwise `sweepgather` is merged as the opt-in implementation if net ≥ +6 at either floor, since it then beats main's `--sweep` (+2 in S8b);
- otherwise both stay as they are.

## 18:02 sweepgather review: correct, no blockers

Review round 5 on `a09d73f`: all four worst cases from rounds 1 to 4 stay bounded per round. Dense expansions keep the hard caps. Rejected wide clauses and satisfied occurrences consume the separate extraction allowance, overshooting by at most 4,096 ticks. Flips consume the mini budget. The index build stays outside both, charged to global work. One suggestion, now done (`81183bc`): a test that tells the split budget from the shared one. With a floor of 20 ticks, extraction plus setup use the whole budget, and a query still runs. 27 sweep tests pass; workspace tests are queued.

## 18:17 S10: kissat's forced signs +9 over ours, +10 over the default; to a gate

Ticks 5.3e9, copies 11 to 14, base B2 (`runs/screen-S10-2026-11-24-s1*.jsonl`):

| Arm | s11 | s12 | s13 | s14 | pooled (+/−), p | SAT / UNSAT tick geo | SAT / UNSAT PAR-2 |
|---|---|---|---|---|---|---|---|
| `fpc` (our signs) | −1 | 0 | +2 | 0 | +1 (34/33) | 0.936 / 1.013 | 0.867 / 1.070 |
| `fpc-ksign` | +9 | −3 | +2 | +2 | **+10** (38/28), 0.27 | 0.974 / 1.005 | 0.870 / 0.966 |
| `fpc-ksign` vs `fpc` | +10 | −3 | 0 | +2 | +9 (38/29), 0.33 | 1.046 / 0.993 | 0.998 / 0.901 |

With kred as the default, our signs are worth +1 (S1 had +11 on the old default). By the amended 17:54 rule:
- the kissat signs replace ours (+9 ≥ +4);
- `fpc-ksign` qualifies for a default gate (+10 ≥ +6, tick geo 0.97 / 1.01).

Families: multiplier-circuits +4 and equivalence-chain −3. Against our signs, crafted-cec +5.

Branch `fpcsign` `b8cf4c2` (sha256 e1f83fd3…):
- forced signs are true, then false (kissat `decide.c:178–187` with `phase=1`), independent of `initial_phase`;
- the unit test is updated, and the config doc says so;
- its `--focused-phase-cycle` search equals the screened scratch binary (same decisions and ticks at 40k conflicts on two instances).

Workspace tests are queued at priority 1, and review is requested. The gate (G3) is planned once S11 is in, so that sweeping can share it if it qualifies.

## 18:21 fpcsign merged

Review: correct, no blockers.
- Interval indexing matches kissat's switch count.
- Assumptions are assigned before `pick_branch_lit`, so forced phases never override them.
- The updated test fails on the old signs.

Workspace tests pass (`tests-fpcsign`). Merged as `6ed7fb7`; `--focused-phase-cycle` stays opt-in until gate G3.

## 18:27 Copies for gate G3

Seeds chosen at 18:26, after `--focused-phase-cycle` with kissat's signs was frozen (main `6ed7fb7`) and the sweeping candidate binary was frozen (`sweepgather` `a09d73f`; only the floor arm waits for S11):
- `dev-race` copies s1008 to s1011 in `/tmp/sat-bench-scr/s{N}`;
- `dev-confirm` copies 1004 and 1005 in `/tmp/sat-bench-scr/confirm-s{N}`.

They were made with `sat-scramble seed=N` from the decompressed originals (`.cache/sat-bench`, `/tmp/confirm-plain` for confirm). None have been run.

## 18:33 Wind-down (user instruction): finish running work, start nothing new

Still running: S11 copy 14 and ModeParity (its one premise job is queued). ModeParity has been told to finish its current plan without extra jobs. Gate G3 is not started; its copies and plan are ready. The queue holds nothing else.

## 18:35 S11: sweepgather merged as the opt-in sweeping; floor 100k qualifies for G3 (not started)

Ticks 5.3e9, copies 11 to 14, base B2 (`runs/screen-S11-2026-11-24-s1*.jsonl`):

| Arm | s11 | s12 | s13 | s14 | pooled (+/−), p | SAT / UNSAT tick geo | SAT / UNSAT PAR-2 |
|---|---|---|---|---|---|---|---|
| `--sweep` (floor 1M) | +4 | +2 | +8 | −2 | **+12** (41/29), 0.19 | 1.142 / 1.094 | 0.940 / 0.952 |
| `--sweep --sweep-min-effort 100000` | 0 | +6 | +3 | 0 | **+9** (41/32), 0.35 | 1.045 / 1.031 | 1.006 / 0.853 |

Families: multiplier-circuits +7 or +3, xor-chain +4, termination-analysis −3, edge-matching −3.

By the 18:00 rule:
- floor 1M misses the gate on the SAT tick line (1.14);
- floor 100k qualifies for a default gate (+9, 1.05 / 1.03);
- `sweepgather` is merged as the opt-in sweeping implementation (+12 ≥ +6). Review was clean, 9 proofs verified, and workspace tests passed on the branch. Merged as `4d4d9af`; workspace tests on merged main are queued.

**G3 is ready but not started** (wind-down). Arms:
- base and base twin;
- `--focused-phase-cycle` (kissat signs, S10 +10);
- `--sweep --sweep-min-effort 100000` (S11 +9);
- the combination, since both qualified, so the gate sees whether they add up (G2 showed they need not).

Copies `s1008` to `s1011` at 20 s and `confirm-s1004`/`1005` at 100 s run only for arms that pass the 20 s part. Proofs are checked with `--proof-timeout 600`. The binary is main at `4d4d9af` or later.

## 18:40 ModeParity: kissat's mode schedule is a real difference but no gain; not promoted

ModeParity (note `2026-11-24-ModeParity.md`; scratch code saved as `2026-11-24-ModeParity-scratch.patch`, branch `ModeParity` kept unmerged):
- Our tick budgets double each switch, so by 200k conflicts we switch 8 times where kissat switches 20 (both UNSAT traces).
- An opt-in kissat-style schedule reproduces kissat's window budgets on both SAT traces.
- At 120 s on 20 renamed copies of four instances, default and port each solve 12 and kissat 20. The port gains a multiplier copy and loses a termination-analysis copy. It uses 1.18× the conflicts on the ten UNSAT copies both solve (UNSAT unchecked).
- No broad screen started (wind-down). The schedule alone does not explain kissat's lead on these copies.

Main tests after the sweepgather merge: 25 test groups ok, clippy and fmt clean.

## BVE scratch reuse, search unchanged

`d674c7c` removes per-pair literal allocations from the default elimination pass. A review caught scratch retained into arena compaction; fixed before the final tests and measurements. On five renamed copies of each of the three ElimCost instances, 1,000-conflict runs took 6.0% less wall time at the median of 60 pairs, with identical non-time stats. On the separate 40-input complete-solve panel, all three arms solved the same 37 and candidate PAR-2 was between the baseline twins. Kept the local speedup; no evidence of a general coverage or wall-time gain. [Commands, verified proofs and raw measurements](2026-11-24-bve-storage.md).

## 90-minute throughput and experiment-cost campaign

Budget 18:52–20:22 local, Ryzen 9 9950X. Development data only. G3 used the pinned `c87b8cb` solver even after tooling commits landed on main. Do not sum wall times below: single-core experiments ran alongside the locked workers.

| Work | Measured elapsed | Decision / what the time bought |
|---|---:|---|
| G3 20 s, 4 copies / 5,840 runs | 38m46s | Combined sweep/focused +10 over base (43 gained / 33 lost). All three arms qualified; twins valid. |
| G3 100 s, first copy / 360 runs | 26m05s | **Invalid controls:** 93.41 s SAT vs 100 s timeout on the same bytes/binary. Stopped; no default change. [Gate and raw records](2026-11-24-G3-hour.md). |
| Direct G3 mechanism counters, 60 runs | 2m45s | Multiplier: 1,070 sweep units at 1.9% of total time; equivalence-chain: zero at 7.5%. [Same 10k horizon](2026-11-24-G3-mechanism.md). |
| Propagation and startup screens | 3m45s prefetch/PGO; 3m47s counters/scan; 1m04s + 2m15s watch XOR; 24s + 52s import/parse/arena | None met its registered transfer/retention criteria; no broad confirmation spent on these. [Prefetch/PGO](2026-11-24-propagation-hour.md), [counter experiment](2026-11-24-bcp-accounting.md), [CaDiCaL arithmetic](2026-11-24-cadical-watch.md), [loading](2026-11-24-clause-loading.md). |
| Factor diagnosis and two occurrence representations | 11m42s diagnosis; 10m31s paired panel | Profile confirmed expensive unproductive scans, but cheaper instructions didn't translate to lower wall time. Neither index shipped. [Diagnosis](2026-11-24-factor-hour.md), [120-run cost ledger](2026-11-24-factor-filter.md). |
| Binary-skeleton SAT witness screen; one-worker strategy-switch replay | 4.68s actual screen; 0.13s offline replay | Zero valid new SAT hints on 292 s1008 inputs. The best universal early switch was no switch; no additional solver runs. [Witness screen](2026-11-24-SkeletonPrize.md), [replay](2026-11-24-two-stage.md). |
| Checking proof work | 97.06s G2 closure; 22m08s G3 reuse sample | Restored exact coverage of 101/101 required G2 incumbent fast UNSATs. 24 independent checks (~21m31s) and 11 same-input byte-identical streams in the sample; two expensive duplicates account for almost all estimated savings. [Cost accounting](2026-11-24-experiment-cost.md), [proof study](2026-11-24-proof-reuse.md). |
| CaDiCaL satisfied blocker and Rust transfer | 3m52s reference driver; 16s Rust horizons + 2m17s 15 s panel + 13m43s mixed panel | Reference prize was real but did not predict the Rust winners. On 40 inputs the Rust option gained four SAT successes, lost one SAT and one unchecked UNSAT; on the three-family transfer sample it lost time. [Reference](2026-11-24-blocker.md), [Rust results](2026-11-24-retain-panel.md). |
| Shared generated proof QA: jemalloc / Rust blocker / Kissat | 2m23s (87 runs) | 16/12, 16/11 and 16/12 verified SAT/UNSAT results respectively, rest timeouts, no wrong results or disagreements. Solver time is distinct from verifier time. |

Permanent harness improvements: `scripts/experiment-cost.py` reports actual solver/checker occupancy, not timeout penalties; `sat-bench run --stat NAME` retains precise requested counts and pass timings without reruns. `screen-compare.py --gate` rejects inconsistent commands, mixed budgets or incomplete observed cohorts **before** emitting a candidate verdict. Twenty regressions plus positive and negative historical G2 replays took ~1.3 s on the final script, with no solver run. See [time ledger and recommendations](2026-11-24-experiment-cost.md).

Allocator experiment: 18m15s for the initial 40-input complete-solve panel, ~28s for the trajectory/RSS follow-up, then 11m49s locked for two complete 292-input replications. Jemalloc's common-solve timings were favorable, but not by the required 2% against both wider controls (ratios 0.98184 and 0.98010); all arms solved 499/584 and some inputs used ~24% more memory. No allocator change. [Numbers and exact templates](2026-11-24-allocator.md).

Kept one solver change, **off by default**: `7924e36929` adds `--retain-satisfied-watch`. A later true replacement can serve as a blocker only if its level is no higher than the falsified watch's level. The shipping code kept the direct switch-off move after a first implementation measured 3.7% slower off; the final off-path guard was 1.006× old plain (identical twin 0.999×) at the same trajectory. The shipping binary produced the same retained-on counters at all 15 fixed horizons and byte-identical checked proofs on two fixtures. The exact shipping panel at 13 workers on seed 1 did **not** reproduce the single-worker PAR-2 gain (36 vs 37, 8.03 vs 7.63 s); this is a research option, not a general acceleration. [Implementation, final proof sweep and order checks](2026-11-24-retain-watch.md).

Integrated main verification: 213 Rust tests in 25 groups passed (`cargo test --workspace --locked`, 18.03 s including incremental compilation); release CLI and benchmark build 11.09 s. The main release CLI with the flag retained 5,113 watches on `php-h7`; it returned 20 and its canonicalized DRAT proof was verified. Final Python gate regression suite: 20 passed in 0.96 s. No new mandatory dependencies, no changed search defaults.

Final blocker checks on two new variable orders took 2m15s for 240 more runs. Including seed 1, the three 13-worker panels solved 109/120 with retention vs 112/120 without (PAR-2 8.424 vs 6.992 s). **Leave the new option off for general use.** Highest-value next solver question: can the initial sweep identify its zero-yield cases cheaply without abandoning the units/equivalences on multiplier and xor-chain inputs? Price that discriminator on copies before a new promotion gate. No held-out sets were opened. All machine jobs in this campaign completed or were explicitly stopped.

## Search-mechanism campaign (20:28–20:56 CET)

User priority: discriminate smarter reasoning from faster execution of the same search. Three lanes ran concurrently on frozen `68f767f`; no production solver change, default promotion or held-out inspection. Kept the first negative transfer result and prospectively registered its follow-up on fresh matrices.

- **Exact reasoning — continue.** [Parity](2026-11-24-algebra-prize.md): 5 verified models and 15 canonical DRAT refutations over four real formulas × five orders. Host, Kissat and CaDiCaL timed out in all 60 comparisons at 20 s, and again at 5 s in the one-worker deferred-check lane. Toggling matrices in the same CryptoMiniSat changed 20 finishes to zero. [Counting](2026-11-24-count-evidence.md): 14/14 grouped-input PB refutations with 6–16 conflicts versus zero finishes and at least 59,438× the conflicts spent by the equivalent clausal OPB control. Four distinct sparse matching inputs from one lineage, ten renamings. All 14 also have constructive original-CNF DRAT independently checked; those are not RoundingSat's proof traces.
- **Mixed search — mechanism yes, generality no.** [First sampler](2026-11-24-noisy-parity-prize.md) 25/25 old encoded cases, including both encodings of one parent; 0/25 for uniform proposals and 1/10 informed on fresh generated matrices. [Fresh residual-vote test](2026-11-24-residual-vote.md): seven checked models on ten additional matrices, versus zero from both matched random proposals and shuffled votes, five from exact-fit sampling and six from CMS. Missed the ≥4/5 transfer rule at the larger size (3/5). No model of a relaxed problem was accepted as an answer to the full formula.
- **Sweep early-stop — reject.** [22 distinct dev instances in 21 families](2026-11-24-SweepEvidence.md) and deeper follow-up: a tested zero after two rounds can precede hundreds of later deductions. Its proposed saved suffix accounted for only 0.30% of whole-solver ticks on that panel, not a measured time gain.
- **Whole-set relevance.** [Live dispatcher](2026-11-24-structure-routing.md) on 292 dev-race formulas × two orders at 5 s: 413 versus 406/406, +4 and +3 on the two copies. All eight newly closed cells were direct, checked parity answers. PAR-2 dropped 2.85%/2.76%, short of the 3% screen; keep as research, not a default. The next higher-leverage target is coverage on a *different* lineage, especially certifiable cardinality obstructions, rather than more work making pure XOR faster.
- **What consumed the machine.** Queued wall: pure parity comparison 200 s, old noisy-parity and first transfer 202 s, new residual-vote ablations 100 s, full routing 300 s. Separate serial parity confirmation 303 s; serial RoundingSat matrix 560 s (almost entirely its 28 censored controls), sweep primary/replication drivers 99 s. These lanes overlapped; do not add them as elapsed session time. The pure census on 133 inputs took 7 s, and deferred checks on all ten direct routing proofs took 1 s. Reuse mechanism counters, probe receipts and model checks before paying for wider timeout controls.

## Typed-caller campaign (from 21:19 CET)

- [Memory](2026-11-24-typed-decision.md): froze 31 discovery/22 transfer SMT inputs before comparing interventions. Eight range facts took `csplit` 000046 from 1,089 SAT calls to one. Native one-worker wall 962 → 21 ms, versus 72 ms for Z3. The exact-selector [Rust control](typed-clausal.md) removed all decisions but the **clausal-evidence-charged** improvement was 4.405 → 3.589 s, not 46×. No new solves on transfer; after a longer detector-only replay, just one of 692 independent-scope inputs triggered and it saved no search. No generic default change.
- [Word width and Lean](2026-11-24-typed-width.md): three discovery GCD siblings spent 96–99% of their native time in SAT. Their effective 8-bit signed remainders had become 32-bit dividers. The proved width-preserving rewrite reduced CNF size >6× and native wall 6.0–9.3×. Lean proved three translated goals in 1.30–5.26 s after rewriting, none without it at a 10 s SAT limit. The SMT-to-Lean translator is trusted, Lean's `bv_decide` uses native LRAT checking, and no independent family was found in 1,203 screened inputs. Preserve widths at their source, not by guessing from CNF.
- Elapsed work overlapped. Cold acquisition dominated at 27.4 min. Native six-arm snapshot confirmation took 38 + 42 s; the final 63 distinct SAT, 35 clausal and 35 CPC checks spent 957 checker-worker seconds but serviced 941 requests. Retained [full receipts and verification limits](typed-check-evidence.md). Deliberate checker rejection/timeout tests initially triggered the desktop crash reporter; changed per-process failure handling/limits, not global settings. Rust search code and defaults are unchanged.

## Direct-CNF campaign (22:37 CET onward)

[Protocol, decisions and cost ledger](2026-11-24-cnf-hour.md). Used native DIMACS from the linked public benchmark. The opt-in native counter plus clausal proof service gained four distinct linked cases on each of three orders, but the larger 275-parent deployment comparison failed. Generic GF(3) exact-one extraction certified the synthetic 3-set mechanism without finding any new application-family dependency in the incidence census. For a caller accepting VeriPB, standard arithmetic evidence checked against the *same original CNF* was much cheaper than extended-resolution DRAT. Dense-solver's own custom Hall certificate was already fast. No CDCL default change; only the separately proof-checked `--binary-minimize` investigation flag was retained. See the [wide null result](cnf-hour-wide.md), [original-CNF proof-service comparison](cnf-hour-pb.md) and [mixed linked gate](cnf-hour-router.md).

Extension: [native capacity hints and signed-domain DRAT](cnf-plus-bridge.md) closed harder register-allocation inputs on signed permutations. [A mixed 3 s screen](cnf-plus-combined.md) passed for opt-in native counting + pure XOR (362 vs 350/349 on 550 case-orders); selective proof checking accepted every registered obligation, not every ordinary fallback proof. Keep the short-budget claim distinct from the long promotion gate. Scoped proof deletion, compact original-CNF PB evidence and solo reference costs are in the [campaign ledger](2026-11-24-cnf-hour.md#additional-30-minute-direction-enough-coverage-for-a-practical-router). Added an isolated build/launcher; default Rust solver unchanged.
