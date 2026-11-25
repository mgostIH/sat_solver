# Three leaves first, then widen unresolved matches

**Decision:** enable the existing proof-producing three-leaf `auto` policy by default (`b25c884403`). It passed both promotion sets and all required proof replays. The two-stage five-leaf fallback remains a research prototype: it preserves the targeted wins but pays for two traversals without a broader benefit. This is a selective circuit win, not a claim of a uniform speedup.

## Registered experiment

Keep the production `--cut-sweep off` default as the control. Ask two different questions: does existing automatic width three improve mixed-CNF solving enough to enable it, and does *running three first* make a five-leaf fallback more useful? The scratch cascade walks the same width-three schedule and proves the same clauses as the scratch narrow arm. Then it overlays proved signed equivalences on a detached copy of the ordinary congruence representatives, retains the phase of each of 256-bit normalized simulation signatures, and ignores a candidate class only if every normalized member is already proved equal. A simulated constant must match a known root truth value. A candidate class may include a primary input. Remaining classes mark their full fan-in; only those gates are replayed at width five. Neither signatures nor the route add clauses. Both passes and routing share the original eight-million-tick cap; skip escalation when the remaining budget cannot cover it. Keep proof witnesses local and use the same exact proof-producing cut engine as [the prior wider-cut experiment](2026-11-25-targeted-cuts.md).

Frozen before looking at the new results: a one-conflict mechanism screen, a 60 s circuit prize lane with a separate 120 s checker, and two fresh 5 s development copies with proof writing, exact off twins, same-build `auto3`, and the cascade. Novel timing UNSAT gains are replayed against the original input with independent DRAT checking. A longer promotion gate requires no pooled coverage loss or >5% PAR-2 increase for either verdict type against either twin, two distinct repeated parent improvements, and a pooled signal exceeding twin drift. Circuit reuse separately requires at least 9/10 verified hard-UNSAT answers, 5/5 verified miter answers and 4/5 checked SAT models. The [archived protocol](2026-11-25-three-first-cuts-data.tar.xz) has the precise rules. These runs are development comparisons, not a held-out or a default-promotion result.

## What the cascade actually selected

525 root cells: 105 fixed case-orders, with scratch narrow, native narrow, global five, simulation-first cone256 and the new cascade. All 105 width-three snapshots agree in equality and unit counts with both narrow controls without proofs. The scratch and native widths charge a few different ticks per proof witness, so this is not a claim that their proof-limited runs are identical.

| Five orders of each parent | Sampled classes closed / total | Wide visits, simulation first → cascade | Cascade cut time / simulation-first cut time | Additional cascade equality / unit attempts after width 3 |
|---|---:|---:|---:|---:|
| `23286d57` (hard CEC) | 2,802 / 4,308 | 34,435 → 34,435 | 88 / 70 ms | 810 / 0 |
| `46241e4c` (hard CEC) | 2,587 / 5,387 | 50,835 → 50,835 | 120 / 101 ms | 1,944 / 0 |
| `dd7ee2bf` (SAT CEC) | 8,939 / 16,129 | 142,295 → 140,270 | 390 / 309 ms | 5,502 / 0 |
| `ddc0720f` (miter) | 3,807 / 4,201 | 14,753 → 14,732 | 37 / 37 ms | 497 / 150 |
| `8a244542` (termination analysis) | 5 / 3,795 | 24,955 → 24,935 | 328 / 273 ms | 3,075 / 0 |

The first two parents lost many candidate classes but **no wide gate visits**. Unresolved classes still cover their entire graph. The four prize parents narrowed 242,318 to 240,272 wide visits (under 1% savings vs simulation-first), after visiting 260,562 narrow nodes first. On five orders of `8fa68e4a` and all 25 dense-prime control orders the shared budget preflight skipped widening; that is not evidence the samples refuted the matches. The `8fa68e4a` root result retains the narrow deductions. Equality counters count installation attempts, not an independent basis: replay can rederive a consequence transitively or attempt to install a root-satisfied clause. Only exact matches are proposed for installation; the proof checker validates the complete resulting refutation.

## Checked circuit outcomes

60 s producer cap on five existing renamed orders per parent. The cascade retained all ten independently DRAT-checked hard CEC refutations, all five checked small-miter refutations, and all five original-model checks. All 20 match the historical outcomes of global five and the simulation-first width-five route on these same inputs. Total charged producer wall was 435.44 s summed across workers, versus 435.31 s for historical global five; the difference across batches is not a timing result. The independent checker took another 274.57 summed worker seconds. One extra wide replay can preserve the circuit wins; it gives no reason to pay for two traversals by default.

The known narrow miter result is genuinely faster, not a timeout-boundary flip. On `ddc0720f`, the historical production narrow arm's five checked runs took 34–44 ms versus 1.59–1.93 s for five checked off runs, with 1.3–2.6k versus 116–161k conflicts. The fresh proof-writing broad copies repeat the cut-stage mechanism and timing separation, at about 0.07–0.08 s versus 1.84–2.18 s; these new broad proofs were not independently checked. The five current cascade proofs on the historical orders all check.

Correctness of the scratch build: 224 workspace tests; the signed/constant cut proof and incremental assumption tests again with the cascade active; eight original-CNF forward DRAT fixtures asserting both an existing three-leaf class was skipped and a four- or five-leaf equality fired. The generated-dev sweep against Kissat found no wrong verdicts or disagreements. Both verified 16 models and 12 UNSAT proofs. The `tseitin-unsat-v100` cell was a 60 s cascade timeout; Kissat's proof on that cell was inconclusive at the 120 s checker limit.

## Mixed-CNF short screen

`dev-race`, 292 parents × two newly renamed orders (`3963836320`, `1263328145`), 13 locked workers, five seconds, with proof production. No wrong answers or crashes. Every SAT answer is checked; no timed UNSAT stream is checked in this lane.

| Policy | Verified SAT / 298 | UNSAT unchecked / 286 | Total / 584 | SAT PAR-2 | UNSAT PAR-2 | Combined PAR-2 |
|---|---:|---:|---:|---:|---:|---:|
| Off | 183 | 230 | 413 | 4.604 s | 2.642 s | 3.643 s |
| Identical off twin | 183 | 230 | 413 | 4.601 s | 2.637 s | 3.639 s |
| Auto3 | 185 | 229 | 414 | 4.577 s | 2.645 s | 3.631 s |
| Three-first cascade | 184 | 230 | 414 | 4.603 s | 2.626 s | 3.634 s |

The twins disagree on four cells (two in each order, net zero). Auto3 is +4/−3 versus off, +3/−2 versus the twin; the cascade is +3/−2 and +4/−3, and +2/−2 versus auto3. No family moves by three. Only auto3 has two repeated parent improvements versus both twins: the miter above and `8a244542`, whose two independently checked models finished at 4.03 and 4.63 s while both controls hit the cutoff. The cascade only repeats the miter improvement. Both cut policies lose the same `ce4345ce` multiplier order (off verified at 0.661 s, both cut arms hit 5 s). On four archived orders all comparable narrow and off cells timed out, so that is not an established family regression. The single candidate-only UNSAT claim, cascade on `70da0b78`, independently replayed and checked on the identical input digest (producer 1.762 s, checker 1.847 s); the timed claim is still unchecked.

Both policies dispatched on 140/584 cells. Auto3 recorded 97 no-yield cells, and the cascade 80. The cascade spent 2.91 summed seconds in cuts (1.94 s narrow, 0.18 s routing), against 2.07 s for auto3; it wrote 2.16M cut proof lines versus 0.98M. That cost and extra search perturbation do not buy additional pooled coverage. Advance only **production auto3** to the standard long gate: the short gain is 0.23% PAR-2 relative to the better identical control, beyond the 0.12% pooled twin difference, and has two repeated parents. Eligibility is not proof of broad speedup. The cascade stops here; its 20/20 checked circuit prize is useful but does not justify the extra automatic policy.

## Production auto3: registered long gate

The long gate uses the unmodified production binary, SHA-256 `99f8f7977528bae8f783fe003d0935332899bacf4261137d447feab42aa83dd7`; compared to the earlier production release commit `5797a994`, no crate source changed through `4d5b74c`. Timing lane is ordinary CLI solving without a proof file. It uses exact off twins, 13 locked workers, four newly renamed `dev-race` copies at 20 s, then two fresh `dev-confirm` copies at 100 s only after the short side passes. The formal proof lane independently reruns the under-3-second UNSAT answers against the original inputs; proof-writing was charged in the earlier mixed screen. See `gate-protocol.md` in the archive.

### `dev-race`, 20 s: pass

| Policy | Verified SAT / 596 | UNSAT unchecked / 572 | Total / 1,168 | SAT PAR-2 | UNSAT PAR-2 | Combined PAR-2 |
|---|---:|---:|---:|---:|---:|---:|
| Off | 469 | 541 | 1,010 | 11.049 s | 4.276 s | 7.732 s |
| Identical off twin | 469 | 541 | 1,010 | 11.062 s | 4.284 s | 7.743 s |
| Production auto3 | 473 | 541 | 1,014 | 10.862 s | 4.257 s | 7.627 s |

The twins agree on every one of the 1,168 statuses. Auto3 is +5/−1 versus either twin, +1 on each copy; the standard comparator passes the time and coverage lines. On commonly solved cases the candidate/off geomean is 1.000 SAT and 0.971 UNSAT, versus twin/off 0.996 and 1.000. Without the verified historical miter `ddc0720f`, the common-UNSAT ratio is 0.995. The two CEC gain parents account for 129.0 summed PAR-2 seconds saved, versus 122.7 over the entire set. This is a circuit-specific improvement without an aggregate regression on this cohort, not a uniform speedup.

All five gains are checked models in crafted CEC. `3dfb0259` solves on all four candidate orders (10.60–18.32 s), neither off control on any; cuts try about 2,000 equivalences in 8–12 ms, and the candidate finds a model before the number of conflicts both controls reach at timeout. The fifth gain, `0876c518`, solves in 10.21 s on one order against both off controls timing out. The one loss is multiplier `ce4345ce`: its 62 equality attempts and ~0.94 ms spent in cuts are followed by >67k conflicts without a model on one order; both off twins find the same checked model status after 66,301 conflicts at 18.74–18.76 s. The same parent lost a different order in the 5 s screen. The other three 20 s orders time out for all arms. The losses are consistent with changed search rather than the direct cost of enumeration; this does not establish a multiplier-family veto.

### `dev-confirm`, 100 s: pass

| Policy | Verified SAT / 68 | UNSAT unchecked / 76 | Total / 144 | SAT PAR-2 | UNSAT PAR-2 | Combined PAR-2 |
|---|---:|---:|---:|---:|---:|---:|
| Off | 46 | 66 | 112 | 88.265 s | 61.699 s | 74.244 s |
| Identical off twin | 46 | 66 | 112 | 88.318 s | 61.655 s | 74.246 s |
| Production auto3 | 46 | 67 | 113 | 88.295 s | 60.136 s | 73.434 s |

The twins agree on all 144 statuses, and the second order has no candidate/control flip. The `screen-compare.py --wall --gate` combined result is **PASS**, +5 answers pooled. The 46 common SAT cells use the comparator's PAR-2 fallback (candidate/off 1.001, twin/off 1.002); common UNSAT geometric ratio is 1.004 (twin/off 1.000). Neither timing set has an incumbent UNSAT decision lost by the candidate.

On confirmation order `3512950288`, the crafted CEC `e6f6a122` reached an unchecked UNSAT answer in 74.54 s with auto3 while both controls reached 100 s. It tried 834 equivalences, and finished at 2.10M conflicts while both off controls exceeded 2.70M. The candidate's independent replay on the same input digest produced a verified DRAT proof after 74.98 s plus 116.22 s of checking. The proof belongs to the replay, not the timing cell.

### Cutover verification

All **424/424** required under-3-second `dev-race` UNSAT replays checked with `drat-trim` against the exact original input digests at a 600 s checker cap; none rejected or inconclusive. This independently verified the replay proofs, not the timed gate streams. The candidate-only 100 s CEC gain received the separate check above.

The reviewed cutover `b25c884403` changes only the recommended configuration and CLI ablations. On an original-CNF miter fixture, the unflagged CLI and explicit `auto` both dispatch one cut round; explicit `off`, `--baseline`, and `--no-congruence` dispatch none. Combining explicit `auto` with `--no-congruence` still fails argument validation. The actual default produced a verified miter DRAT proof. Its workspace passed 217 tests. A public Rust API smoke produced 50 merges and three checked incremental SAT models under changing assumptions and a later added clause. The generated-dev sweep matched the exact Kissat control inputs: 16 checked models and 12 checked refutations per solver, zero wrong answers, crashes or disagreements. The default timed out on the remaining Tseitin input; Kissat's check on it was independently inconclusive.

## Why gates often don't help

An AND output needs a ternary clause *and* two correctly signed binary clauses tying that output to both input variables. A ternary clause on its own does not define an output. Even a valid local definition is helpful to this pass only if small cuts prove a constant or identify two signals computing the same function of the same boundary (possibly with opposite polarity). It does not perform arbitrary arithmetic, counting, search under the rest of the constraints, or global circuit equivalence.

For example, the four clauses encoding exactly-one of `a,b,c` imply `a = !b AND !c`, and symmetrically for `b` and `c`. These are three real definitions even if the encoder intended a cardinality constraint, but they are cyclic and do not provide two equivalent output cones. Accidental means unintended, not unsound.

In a one-conflict `always3` census of both broad copies, `--no-lucky`, at the actual root extraction point:

| Root outcome | Formula orders / 584 |
|---|---:|
| No recovered two-input AND output | 325 |
| Some, below auto threshold, no width-three yield | 101 |
| Some, below auto threshold, positive yield | 2 |
| Auto would admit, no width-three yield | 97 |
| Auto would admit, positive yield | 43 |
| Root became UNSAT before congruence (timed-only, unchecked) | 16 |

The auto rule (at least 128 recognized outputs and at least 20% of slots) excludes 101 zero-yield orders but admits 97 more. Its two missed orders both belong to `fd717a75`, with one and three attempted equivalences. This is a diagnostic counter, not a timing gain from changing the threshold. Every random and ordering-principle order had no extracted AND2. In clustered-random, six orders did recover two to seven outputs each, with zero cut yield. Five `random-circuits` parents yielded only 11 distinct output-orders across the ten cells. The name of a family does not certify the encoding is an AND-inverter graph.

The encoding can be the mismatch: `37382b66` (XOR chain) has no complete AND2 clause template even if signs are ignored, 168 XOR definitions in the one-order root extraction, and the earlier [small truth-table gate hashing](2026-11-25-cut-transfer.md) targets its four-input gate encoding. The multiplier `ce4345ce` has no raw AND2 template, but after root simplification the census finds 6,513 outputs and 18,183 XOR definitions on one order. Across the multiplier family 10/14 orders still yield no narrow cut deduction. On the other end, six dense prime-testing parents expose 1.075 million gate-output-orders with **zero** narrow deductions, charging 0.975 summed seconds of cut time. The five earlier prime parents likewise had no exact yield from widths up through six under the tested cap.

On two of those dense primes, the prior 512-pattern probe nominated only 966 outputs on ten orders, out of 763,443 narrow gate visits on the same inputs. `global5` tried 511,039 wide gate visits and found no unit or equality. For the chosen extracted DAG, differing simulation signatures really do supply assignments distinguishing functions; they do not exclude equivalences under constraints not represented in that DAG. Gate abundance is a bad proxy for repeated local functions.

On the actual five-second proof-writing screen, all 12 prime-testing cells returned checked models under both off controls and auto3, with identical per-cell conflict counts. Auto3 spent 0.91 summed seconds in the cut pass without reducing measured search.

### How often do patterns arise by chance?

This null retains the exact unsigned variable–clause incidence, clause widths, and each variable's positive and negative counts. Only signs are permuted among that variable's occurrences, three independent seeds. Count raw exact AND2 definitions before solver preprocessing; this is not a solve or a model of all random CNFs. Count an input edge as internal if its variable is also an output of a recovered definition (not a depth estimate).

| Parent | Unsigned closed templates | Original signed definitions | Sign-shuffled range | Original internal edges → mean shuffled |
|---|---:|---:|---:|---:|
| Random `29b9cdc4` | 0 | 0 | 0 | 0 → 0 |
| Clustered random `8d6d41e7` | 0 | 0 | 0 | 0 → 0 |
| Ordering principle `40d26f31` | 0 | 0 | 0 | 0 → 0 |
| Prime `3aa8748c` | 87,838 | 87,838 | 7,958–8,376 | 156,140 → 1,473 |
| Miter `ddc0720f` | 4,507 | 4,507 | 387–423 | 7,381 → 70 |
| Hard CEC `46241e4c` | 10,170 | 10,170 | 897–909 | 15,561 → 136 |

So the intuition is right *conditional on unsigned shape*: thousands of local definitions can survive random signs in a circuit-shaped incidence graph, but the resulting definitions are much less connected. Where no two supporting binaries exist, random signs cannot create any. In the original prime graph the definitions are abundant and connected yet no tested cut narrows the search. Neither raw template count nor density distinguishes that case from useful miters.

## Work ledger and reproduction

The scratch workspace and build took 14 s; two fresh short-screen orders took 30 s to materialize, and four race-gate orders took 40 s. The incidence null took 11.04 s elapsed (10.98 CPU s), at 255 MiB peak RSS. The table separates locked batch elapsed, summed solver CPU (including parsing and proof writing where enabled), and summed independent checker wall; the last two can overlap across workers.

| Phase | Cells | Batch elapsed | Solver CPU | Checker worker wall |
|---|---:|---:|---:|---:|
| Root mechanism screen | 525 | 57 s | 697 s | — |
| Generated-dev correctness | 58 | 168 s | 129 s | 147 s |
| Incidence-to-solver census, two copies | 584 | 36 s | 281 s | — |
| Five-second mixed screen, two copies | 2,336 | 400 s | 5,017 s | — |
| Checked circuit prize | 20 | 86 s | 433 s | 275 s |
| Mixed-screen certificate replay | 1 | 4 s | 1.8 s | 1.8 s |
| Production 20 s gate, four copies | 3,504 | 1,404 s | 17,451 s | — |
| Production 100 s gate, two copies | 432 | 1,770 s | 22,361 s | — |
| Late CEC certificate (one unlocked worker) | 1 | 191 s | 74.7 s | 116.2 s |
| Fast UNSAT certificate lane, four copies | 424 | 1,914 s | 228 s | 8,544 s |
| Promoted default generated verification | 29 | 60 s | 72 s | 15 s |

The actual production cut pass spent 3.152 summed seconds on the 20 s cohort and 0.130 on the 100 s cohort; it ran on 280/1,168 and 42/144 orders, with 195 and 20 zero-yield dispatches. Among dispatched cells, median/p95 were 1.71/60.20 ms and 1.02/17.75 ms. These are cut-stage timers, not the preceding gate-collection cost; end-to-end timings include both. Complicating admission to shave this already bounded cost is less promising than identifying which newly proved equalities change the difficult search.

The short root comparison was enough to measure fan-in overlap and reject the cascade from the expensive promotion gate. The two off arms spent two thirds of the 20 s gate's worker CPU; that duplication controls timing noise, not cut correctness. At the other extreme one inconclusive generated proof consumed 120 of 147 checker-worker seconds. Keep that time separate: do not tune on whether an independent checker hit its cap. Use sparse checked replays for a screen and the wider mandated proof lane only for a policy that has passed timing.

Proof checking has a different bottleneck from solving. On the first fast-proof copy, four of 106 certificates took 452–465 s each, 88% of the checker-worker wall in that copy. They were two register encodings (`303ba611`, `1f44da35`) and two cryptography CBMC instances (`437a986d`, `bd4d39eb`). None dispatched cuts; all had the same conflicts with either policy. An 18.5 s serial diagnostic regenerated both streams for each input and they were byte-identical. A future proof receipt cache can reuse a previously checked result when the canonical input, full proof bytes, checker binary and checker flags match exactly. This is not a reason to skip obligations based on family, identical conflict counts, or mere absence of dispatch. For fresh orders, schedule expensive independent certificate checks by estimated checker cost rather than timing-lane order if the queue policy permits it; the known checker tail otherwise strands worker slots.

[Scratch source, protocol, raw receipts and race data](2026-11-25-three-first-cuts-data.tar.xz), SHA-256 `c745515233e6cb2f63a6c29b16a9075a4487ca6fb2b46d26e3f89deaf4426437`. Scratch solver SHA-256 `47f9229f1de2320f13a256f37d38f431207350eddc5ea26a32c2f3f1329f38d0`. In a separate worktree at `4d5b74c`, apply the archived `engine.patch`, install its `routing.rs` in `crates/sat-cdcl/src/solver/congruence/cuts/`, and build `RUSTFLAGS='-C target-cpu=native' cargo build --release -p sat-cli`. The pinned binaries and input hashes are in the `*.sha256` receipts; the harness hashes the environment launcher for experimental arms, so `binaries.sha256` records the actual solver separately.

[Confirmation, required certificates and cutover receipts](2026-11-25-three-first-confirm-data.tar.xz), SHA-256 `15df0ed3208136ee8d01429354321d82f88e2a6e386083814968a1a8b51871ee`. The 100 s and fast-proof ledger summaries reproduced from a clean extraction using `gate-summary.py` from the first archive.

Recreate short copies with `prepare.sh` and `seeds.txt`, and the known circuit inputs with `prepare-mechanism.sh` and the [previous transfer archive](2026-11-25-cut-transfer.md). `prepare-gate.sh` regenerates hashed production copies; `gate.sh timed` and `gate.sh proof` run one copy under the queue. `proof.sh` reconstructs the forward fixtures. Score the JSONLs without running new solvers using `score.py root|broad|prize|census|obligations|replay` and `gate-summary.py`; all seven analyses reproduced their receipts from a clean extraction.
