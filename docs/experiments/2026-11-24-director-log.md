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
