# SweepParity — semantic sweeping mechanisms

**Result:** The largest tested cause of the xor-chain yield gap is effort: Kissat funds a second sweep in productive probe episodes, and its budget units fund different amounts of work. Queue completion and depth growth are not required to match its yield. Increasing native effort only after a proved equivalence reduced conflicts by 71% against stock opt-in sweep, with five verified refutations and no added work on the two zero-yield controls. Batching first-model flip removals preserved search and cut fpga-routing overhead from 44.6% to 13.0%. Keep sweep opt-in; neither outcome establishes a general speedup.

## Plan (13:10, before experiments)

On `b15baf4` and Kissat 4.0.4, first verify the sweeping yield gap on dev-race xor-chain `37382b66` and the work cost on fpga-routing `10f58658`, selecting the latter for consistent S1 cost across four prior orders. Add brent-equations `18babbd2` as a larger zero-yield control. For each, re-scramble the seed-11 dump, preserving polarity, with seeds 1–5. Fixed horizon: 100,000 conflicts on xor-chain, 5,000 on controls (terminal results before these caps are labeled). Ablate reference sweep, depth growth, and repeat probing before trying native one-factor interventions. Trace all sweep calls and compare paired counts. Native interventions alter effort accounting/floor, scheduling, queue and depth policy, not the proof semantics. Evaluate xor-chain solves up to 2M conflicts and verify any UNSAT answer used as evidence against the exact renamed original input. Compare native work ticks, not elapsed time, on the Ryzen 9 9950X, one solver at a time unlocked. Stop when the table and interventions are measured or at 15:09; no production change.

## Premise and counter table

All 15 copies used in the paired baseline runs reproduced the chosen premise. The two solvers agree that the controls have zero sweep equivalences/units. At the 100,000-conflict cap, native finds 45–57% of Kissat's sweep equivalences. The cap is before refutation on all ten baseline xor-chain runs. All fpga-routing runs refute before 5,000 conflicts; the reported work is therefore **to refute**, not at equal conflicts. Brent is the fixed-conflict control; native stops at 5,000 and Kissat stops at 5,000–5,002 (its limit is not checked at every conflict).

| Input / seed | Native rounds / environments / equiv | Kissat rounds / environments / equiv | Native work, off → on (M ticks) |
|---|---:|---:|---:|
| xor-chain 1 | 8 / 651 / 1934 | 15 / 6067 / 3375 | 784.75 → 785.63 |
| xor-chain 2 | 8 / 601 / 1714 | 15 / 6056 / 3396 | 764.22 → 792.21 |
| xor-chain 3 | 8 / 559 / 1698 | 15 / 6374 / 3312 | 743.96 → 728.58 |
| xor-chain 4 | 8 / 628 / 1810 | 15 / 6131 / 4062 | 748.16 → 770.76 |
| xor-chain 5 | 8 / 541 / 1764 | 15 / 6155 / 3726 | 699.69 → 763.43 |
| fpga-routing 1 | 1 / 329 / 0 | 1 / 431 / 0 | 16.45 → 23.56 |
| fpga-routing 2 | 1 / 326 / 0 | 1 / 432 / 0 | 16.72 → 23.67 |
| fpga-routing 3 | 2 / 726 / 0 | 1 / 433 / 0 | 26.32 → 36.35 |
| fpga-routing 4 | 2 / 716 / 0 | 1 / 434 / 0 | 20.60 → 31.93 |
| fpga-routing 5 | 2 / 727 / 0 | 1 / 432 / 0 | 25.10 → 36.57 |
| brent-equations 1 | 2 / 269 / 0 | 1 / 280 / 0 | 194.67 → 208.77 |
| brent-equations 2 | 2 / 273 / 0 | 1 / 277 / 0 | 168.40 → 182.58 |
| brent-equations 3 | 2 / 266 / 0 | 1 / 271 / 0 | 178.04 → 192.06 |
| brent-equations 4 | 2 / 267 / 0 | 1 / 276 / 0 | 180.89 → 195.01 |
| brent-equations 5 | 2 / 268 / 0 | 1 / 275 / 0 | 183.84 → 197.79 |

[Per-call table](SweepParity/rounds.tsv) puts engines' attempts beside each other by call ordinal, **not** by equal conflict count; retain both conflict columns. `-` means missing except `skip=-`, the literal trace marker of an executed round. `visited` includes stale candidates and can exceed `candidates` if a merge requeues a representative. The next native trigger can differ from the actual conflict because sweep is gated by root restarts; Kissat's due count is the exclusive lower bound from the probe clock. Native `live_retained` applies the current representative, assignment, elimination and live-clause tests. Do not equate it with Kissat's retained count (active flags before inter-pass substitution/compaction). Equivalences are found pairs, not a census of unique eliminated variables. Mini-SAT/UNSAT/unknown are query return codes, not instance verdicts.

**First divergence.** These are new orders derived from seed 11; the older SweepGap copies were different inputs. At conflict zero both offer one million ticks of their respective units. Native builds 132–156 environments from 8,697–8,709 candidates and finds 131–168 pairs; Kissat builds 236–281 environments from 8,713 and finds 116–237. Native therefore already has lower throughput but not a large initial *pair* deficit on every copy. At the cap the disparity is 541–651 versus 6,056–6,374 environments; native performs 20.8–21.8 mini queries/env versus Kissat 13.2–13.7. Native still has 7,840–7,986 retained tickets, of which 4,307–4,615 are live by the trace test. The queue is not simply blocked on stale tickets. Kissat completes its first cycle on all copies at 83,594–83,812 conflicts and executes one depth-3 round. Native does not complete one at all.

**Where the work comes from.** Native offers 10.56–12.30M native mini+setup ticks across eight rounds. Kissat offers 35.93–38.11M *its own* kitten ticks across 15 rounds and uses 34.54–36.15M. For seed 1 Kissat probes at 2,566, 7,911, 16,241, 27,807, 42,808, 61,351 and 83,747 conflicts. Its two sweeps at each of those conflicts take the same delta from the last **probe episode**. At 61,351 each gets 4,378,223; the two together consume >8.75M kitten ticks before search resumes. Native's rounds at 0, 265, 6,003, 14,343, 27,149, 42,003, 60,255, 86,200 instead reset search effort after every executed sweep. Native skipped no xor-chain calls; skip-based starvation is not the mechanism on these copies.

Before the only depth-3 sweep, Kissat had already found 3,100–3,880 depth-2 pairs. The depth-3 round contributed just 174–252 pairs.

The host effort meters also differ: at 100k conflicts Kissat reports 202.60–211.30M search ticks, versus native 86.40–107.51M (1.91–2.35× paired). Propagation counts are 42.46–44.25M and 34.97–42.18M respectively. A percentage multiplier on one engine's search ticks does not fund the same number of environments as the same multiplier on the other.

**Cost control.** The 1M budget pays only the native mini solve/setup, not extraction/indexing, flipping, partition refinement or rewriting. For the initial fpga seed-1 round the measured 7,105,667 total ticks include 1,000,002 mini+setup, 479,215 extraction, zero rewrite, and 5,626,450 residual (includes flipping and candidate refinement). A zero-yield native brent second round at 230 conflicts on seed 1 visits 17,399 tickets to build only 80 environments; the stale pops themselves do not consume mini budget. Reference starts later: only the preprocessing pass runs on all ten controls and brent's one later due call is delayed. Native's trace gives 38–55% extra total work over no sweeping on fpga, and 7–8% on brent.

## Reference ablation at the horizon

| Kissat arm | Equivalences by seed 1–5 | Meaning |
|---|---|---|
| Full | 3375 / 3396 / 3312 / 4062 / 3726 | 15 rounds, cycle completes on 5/5 |
| `--sweep=false` | 0 / 0 / 0 / 0 / 0 | Disable sweeping; retain the rest of probing and search |
| `--sweepmaxdepth=2` | 3470 / 3594 / 3617 / 4348 / 3984 | Depth cap alone; improves horizon yield 5/5 |
| Also freeze size caps at 256 / 1024 | 3420 / 3542 / 3582 / 4286 / 3936 | Disable all post-completion growth; still improves 5/5 |
| `--proberounds=1` | 2629 / 2634 / 2507 / 2482 / 2777 | 8 rounds, no completion; also removes unrelated repeated probing passes |
| `--sweepeffort=50` | 2364 / 2345 / 2436 / 2438 / 2622 | Still 15 rounds; 18.20–20.42M offered and no completion |
| `--sweepfliprounds=0` | 3579 / 3530 / 3100 / 3822 / 3531 | Remove bulk flip passes, not per-candidate flips; 12–18% more queries, mixed yield |
| `--mineffort=0` | 3368 / 3077 / 3304 / 3439 / 2922 | Remove reference floor for *all* passes using it; not a sweep-only result |
| `--preprocessweep=false` | 4202 / 3773 / 4259 / 3797 / 3625 | Avoid preprocessing sweep; later sweep stays on; mixed, not essential to horizon yield |
| `ref-norepeat` | 2345 / 2744 / 2456 / 2467 / 2116 | Suppress only the second sweep, not its other probing passes; 15 due, 8 run, 0 completions |
| `ref-noflip` | 3192 / 3262 / 3452 / 3087 / 3036 | Suppress all single-literal flips; 104–112k queries instead of 81–84k, still 5/5 completions |

The depth-only and size+depth rows share the full arm's first 14 sweep calls verbatim in search mechanics. By construction their treatment starts only with the depth-3 round; growth is clearly not how Kissat reaches first completion or the excess yield measured here. Halving effort, with the number of calls held constant on these copies, removes much more of the yield than freezing growth does. The repeated-probe cut and half effort are similar total-effort ablations, so are not additive explanations.

The sweep-only repeat cut removes 652–1,610 pairs with the rest of Kissat probing still running. The corroborating half-effort cut keeps 15 rounds and removes 876–1,624 pairs: additional **effort**, not the mere existence of a second round, is common to both results. Removing every flip helps separate environment throughput from query throughput: Kissat uses 25–35% more mini queries but still builds 5,871–6,306 environments and completes its first queue on every copy.

## Source cross-check

Line references are to the unpatched sources in `b15baf4` and `8af8e56f`:

| Mechanism | Native | Kissat |
|---|---|---|
| Dispatch | `solver.rs:715–720` prepass; `:1983–1985`, `:2209–2215` later, rooted through the restart path; `sweep.rs:682–687,726–734` clock counts executed sweeps, with delayed calls reusing the previous interval | `probe.c:16–24,26–42,70–89`: strict probe threshold, backs out to root; sweep inside the probe bundle, up to two passes when active variables fall; `kimits.c:39–46,130–131` scales even the initial search probe by clause count |
| Effort funding | `sweep.rs:307–310,709–720`: reset snapshot on every executed sweep; first and later use `max(floor, ∆search × permille/1000)` | `kimits.h:135–168`, `probe.c:85–86`: reset snapshot once per probe episode, not per sweep; `max(∆search, 10M) × 0.1`; default numeric floor equals native's 1M |
| Mini effort currency | `kitten.rs:40–45,111–144,150–160,251–280` charges setup vars + literals, watch and replacement visits, analysis literal scans, decisions and phase randomization; `sweep.rs:195–197` charges query overhead; `:483–491` flipping/refinement outside the allowance | `kitten.c:887,1113–1189,1775–1828`: one per new clause, 128-byte watch-list blocks plus one per propagation/flip, clause dereferences after binary/blocker handling; not per decision, analysis literal scan, or phase draw |
| Queue | `sweep.rs:735–763`: order is lowest occurrence count first despite `Reverse`, because `schedule` appends and `pop` uses the tail (`:38–83`); lazily skips invalid retained tickets | `sweep.c:771–815,1478–1610`: same low-occurrence priority for new work, requires both polarities with occurrence caps, reconstructs retained queue with active and eligibility checks |
| Completion/growth | `sweep.rs:352–355,780–782`: after exhaustion; +1 depth (cap 3), double variable/clause limits | `sweep.c:107–135,1554–1642`: same growth formula, exhausted active `sweep` flags; persistent schedule survives probe episodes and remapping |
| Flips | `sweep.rs:262–275,483–507,511–546`: first-model flip per variable and partition refinement after each success; later queries refine after SAT but don't normally flip | `sweep.c:623–693,1080–1136,1138–1220`: repeats bulk backbone/partition flips while a current SAT model exists and flips pair endpoints before solving |

Native and reference use a similar priority rule, not guaranteed identical candidate **order**: formula preprocessing, internal IDs, occurrences and environment traversals differ. The queue intervention below changes eligibility and stale-entry pruning without swapping priority. The unit intervention approximates the budget currency without changing the native watch data structure, proof rules, or search effort meter.

The later polarity-only arm was motivated by `FamilyGap:docs/experiments/2026-11-24-FamilyGap.md`, “Sweeping and subsumption counters”: native sweeping found zero units/pairs on `74931e82` and `0c9da400` seed 1, while Kissat found 302 and 122 sweep units. This study tests the polarity gate only on its own xor-chain and controls, not as an explanation of those SAT instances.

## Native one-factor horizon interventions

`x` shows sweep pairs at 100k conflicts (five seeds in order). `f` and `b` show native total work divided by the no-sweep work on each matched copy, summarized by geometric mean. `f` ratios use terminal verified refutations unless marked; `b` is at 5k conflicts. Setup and work counters are not CPU or wall-time measurements.

| Arm | x sweep equivalences, seeds 1–5 | f work ratio | b work ratio | Isolated change |
|---|---|---:|---:|---|
| `base` | 0 / 0 / 0 / 0 / 0 | 1.000 | 1.000 | Sweep off |
| `on` | 1934 / 1714 / 1698 / 1810 / 1764 | 1.446 | 1.078 | Current opt-in |
| `repeat` | 3150 / 2763 / 2982 / 2856 / 2661 | 1.446 | 1.078 | After productive *search* sweep, resweep immediately with the same offer; secondary calls don't advance the scheduling clock |
| `units` | 2589 / 2612 / 2720 / 2627 / 2591 | 1.843 | 1.106 | Change only round/mini budget currency, preserve actual work ticks |
| `rate2` | 2589 / 2478 / 2303 / 2697 / 2374 | 1.446 | 1.078 | Raise search-derived funding from 100 to 200 permille without changing 1M floor or per-round clock |
| `queue` | 1934 / 1714 / 1698 / 1810 / 1764 | 1.451 | 1.088 | Prune stale/ineligible retained candidates and require both capped polarities |
| `eligibility` | 1934 / 1714 / 1698 / 1810 / 1764 | 1.451 | 1.088 | Polarity cap at round entry, applied on enqueue/pop; no queue compaction or order changes |
| `depth3` | 1751 / 2227 / 1952 / 1457 / 2037 | 1.353 | 1.043 | Start at depth 3; everything else the same |
| `complete` | 2433 / 2424 / 2251 / 2411 / 2767 | 12.211 | 8.471 | Offer 250M mini+setup ticks only at zero conflicts; stop that round on exhaustion or existing stops |
| `cadence` | 1901 / 1653 / 1816 / 1686 / 1802 | 1.366 (4/5) | 1.029 | Clause-scaled initial delay, count every due episode, trigger independently of restart eligibility; don't double calls |
| `flip` | 2030 / 1776 / 1792 / 1838 / 1683 | 1.529 | 1.090 | Attempt individual flips on later backbone or pair candidates when most recent query was SAT; not repeated bulk passes |
| `floor10` | 5185 / 4855 / 5144 / 5411 / 5158 | 4.402 | 1.641 | 10M floor every round |
| `yield` | 5946 / 6068 / 5926 / 5885 / 5874 | 1.446 | 1.078 | Use 10M floor only after at least one sweep equivalence has been proved |
| `min0` | 1189 / 1014 / 1042 / 1148 / 898 | 1.009 | 1.022 | Remove floor, still schedule and pay for building index |
| `warmup` | 811 / 727 / 692 / 838 / 751 | 1.260 | 1.071 | Skip only zero-conflict sweep, keep ordinary later native clock |
| `batchflip` | 1934 / 1714 / 1698 / 1810 / 1764 | 1.130 | 1.033 | Batch removals from the first-model candidate sets; no change to flip trials or mini budgets |
| `earned` | 767 / 662 / 657 / 694 / 644 | 1.000 | 1.038 | Don't sweep or force root maintenance unless search has earned a full 1M budget |

`cadence` seed f3 is UNKNOWN at 5k conflicts and used 34.68M work ticks; the other four refuted. No comparison at equal work or inference about faster runtime follows from the ratios. Absolute per-copy values and proof verdict labels are in [cells.tsv](SweepParity/cells.tsv).

The standalone polarity gate does not account for the xor-chain gap: it excludes one initial candidate on x1 (8,697 → 8,696), but changes none of the xor yield/query/environment totals. It excludes 12 candidates at zero conflicts on f1 (3,114 → 3,102) and changes which environments get tried, still finding no units or equivalences. Brent's seed-1 initial candidate count is unchanged (71,720). The filter cost here is the work of an extra explicit scan, not the marginal cost if a dense index already holds counts. The FamilyGap hypothesis remains open on its own inputs.

`cadence` does not charge its scratch clause-count lookup to the work meter. `queue` and the polarity-only arm do charge their occurrence-count scans. Work totals do not estimate the cost of a future index or watch representation.

**Which treatments carry the gap?** The two single-factor arms toward Kissat's policy are `repeat` (46–84% of the horizon gap recovered on each seed) and `units` (36–63%). Repeating a productive round raises the native round count from 8 to 15 on every xor copy, but does not run at all after a zero-yield round, so it changes neither control's counters. Rephasing the clock alone (`cadence`) is not enough. Native's `units` charges one setup tick per clause, one per propagated literal plus one per 16 watch entries, and one per nonbinary watch dereference and newly learned clause; it omits native scan/decision/phase/assumption charges. It is a proxy: Rust hasn't got Kissat's blocking-watch representation and the proxy omits the reference's flip charges. For these copies, it buys 18.01–20.49M actual native mini+setup ticks against offers of 10.53–11.94M proxy ticks (about 1.7×), improving throughput but making the fpga overhead worse.

The repeat arm offers 19.73–23.02M in the original native units and builds 992–1,217 environments. It does not complete the queue on any xor copy by the cap. Both `repeat` and `yield` exactly match the `on` traces on all ten controls; `yield` spends 71M mini+setup ticks on each xor copy and, like `floor10`, exceeds reference pair yield without completing the queue.

The single-pass `rate2` control partly recovers the gap without changing the mini unit: eight rounds, 17.20–20.89M offered, and 2,303–2,697 pairs. It matches native `on` work on all ten controls because the 1M floor still dominates there. `repeat` has both more offered work and more pairs on all five xor copies; that comparison does not isolate the value of packaging exactly equal work in separate rounds.

`floor10` already spends 24.0–24.5M sweep work ticks at conflict zero for 808–1,045 pairs, versus 2.83–2.91M and 131–168 pairs in `yield`, whose first round matches `on`. At 100k, `yield` has 474–1,213 more pairs than `floor10` despite spending less (172–176M sweep work ticks versus 196–199M). Thus the placement of additional work matters even within the same native engine and 10M search-round floor; the earlier cost alone is not necessary for the result.

**What it isn't.** `queue` prunes stale entries yet gives exactly the same native environment, query and yield counts per copy. Extra scanning adds rather than saves native ticks. `complete` empties the first queue at zero conflicts on every xor copy (e.g. x1 uses 155.32M mini+setup and 419.68M total sweep ticks there), runs seven depth-3 rounds and still trails Kissat by roughly 900–1,650 pairs at the cap. `depth3` alone is mixed and roughly halves native environments despite using approximately the same nominal budgets. [INFERENCE] Completing the queue is primarily a downstream consequence of throughput and accumulated effort; front-loading that work into the original formula is not equivalent to traversing later, after host simplification/search has changed environments. `floor10` gets beyond Kissat's yield without deeper environments, further ruling out depth as a necessary explanation.

**Why the cheap rounds are expensive.** `batchflip` keeps all flips in their original order. A single successful flip witnesses two satisfying assignments with exactly that variable changed, excluding it from backbone and every equivalence class. During the initial flip pass all unflipped literals are still true in the first model and the initial partition has at most one non-singleton class, so bulk-removing flipped variables once preserves candidate order and queries. The scratch counts bitmap initialization and both retain scans. This cuts the fpga overhead from 44.6% to 13.0% and brent from 7.8% to 3.3% without raising mini allowance or giving up environments; it identifies repeated candidate refinement as a concrete cost in the baseline's excess beyond the 1M floor. In contrast, a hard earned-effort gate removes all fpga rounds but loses most xor yield by the horizon. `min0` reduces cost cheaply, also at the expense of xor yield, and still builds indexes.

For fpga seed 1, batching reduces the zero-conflict round from 7,105,667 to 1,950,122 work ticks while preserving all 329 environments, 3,138 calls, and 32,060 successful flips. Of the 5.63M residual above mini+setup and extraction, 5.16M disappears. With `min0` the same zero-conflict call performs no query, yet spends 134,943 ticks building the index/candidate queue. None of the horizon arms finds a sweep unit or pair on either low-yield control.

## Xor-chain refutations, cap 2M conflicts

Numbers in this table are original-input **proof-verified** refutations. Every seed is a different renamed copy. Ratios are geometric means of the five paired conflict ratios relative to native `on`. Work-to-refute accompanies each row in [cells.tsv](SweepParity/cells.tsv); these are proof-enabled runs, so do not splice their work ticks onto the no-proof xor horizon rows.

| Arm | Conflicts by seed 1–5 | Ratio |
|---|---|---:|
| `base` | 998,017 / 1,168,365 / 1,010,183 / 1,006,357 / 1,070,763 | 2.518 |
| `on` | 388,341 / 429,206 / 431,060 / 405,546 / 430,671 | 1.000 |
| `batchflip` | 388,341 / 429,206 / 431,060 / 405,546 / 430,671 | 1.000 |
| `repeat` | 238,802 / 275,066 / 248,367 / 276,347 / 286,387 | 0.635 |
| `units` | 379,986 / 312,986 / 313,952 / 312,952 / 336,522 | 0.793 |
| `rate2` | 267,979 / 267,642 / 322,299 / 287,559 / 291,774 | 0.688 |
| `yield` | 130,036 / 117,012 / 121,341 / 110,504 / 127,135 | 0.290 |
| `floor10` | 176,957 / 203,292 / 217,041 / 254,152 / 214,042 | 0.508 |
| `cadence` | 399,931 / 416,041 / 397,799 / 403,947 / 416,628 | 0.976 |
| `queue` | 388,341 / 429,206 / 431,060 / 405,546 / 430,671 | 1.000 |
| `eligibility` | 388,341 / 429,206 / 431,060 / 405,546 / 430,671 | 1.000 |
| `depth3` | 486,964 / 341,803 / 496,075 / 406,614 / 491,313 | 1.056 |
| `complete` | 600,070 / 447,434 / 572,694 / 528,807 / 449,719 | 1.239 |
| `flip` | 342,605 / 340,279 / 420,627 / 401,188 / 390,168 | 0.906 |
| `warmup` | 395,304 / 408,445 / 410,056 / 382,052 / 435,027 | 0.974 |
| `min0` | 311,776 / 432,098 / 436,638 / 348,281 / 398,968 | 0.918 |
| `earned` | 380,010 / 429,183 / 378,011 / 409,295 / 425,296 | 0.969 |

Compared with native `on`, `repeat`, `units`, and `yield` also reduce proof-enabled total work to 0.617×, 0.785×, and 0.274× respectively (five paired seeds). The forced completion arm goes the other way, to 1.471× work. A higher initial equivalence count is not in itself better search; it matters how and when the simplifier gets there.

The weak horizon yield of `min0` and `warmup` is not evidence that those arms ultimately refute later. Both exhibit mixed conflict outcomes, and `min0` reduces conflicts on three of five copies under these caps. This is why horizon yield and verified refutations are separate endpoints.

Selected reference ablations also have original-input proofs at the 2M cap. The ratio column here uses full Kissat as the paired baseline.

| Kissat arm | Conflicts by seed 1–5 | Ratio |
|---|---|---:|
| `ref` | 141,892 / 153,269 / 158,097 / 141,382 / 123,857 | 1.000 |
| `ref-depth2` | 123,275 / 124,474 / 123,298 / 110,587 / 110,443 | 0.826 |
| `ref-norepeat` | 212,109 / 183,014 / 205,678 / 191,184 / 202,130 | 1.387 |
| `ref-lowrate` | 239,135 / 218,665 / 236,259 / 207,160 / 184,353 | 1.509 |
| `ref-nosweep` | 688,379 / not run / not run / not run / not run | 4.852 (1/5) |

Depth 2 refutes earlier than full reference on 5/5; cutting repeat or effort refutes later on 5/5. Native `yield` uses 0.845× Kissat's conflicts (four wins, one loss), but this is **not** a cross-solver work or wall-time comparison.

## Ranked recommendation

1. **Batch first-model flip removals before changing sweep policy.** This is the smallest mechanism result: the sweep trajectory is unchanged in the tested cells, and a large repeated-scan cost is gone. [INFERENCE] In production, track successful flips in scratch reused within each round, then compact the original literal vector before constructing the partition; avoid the experimental bitmap allocation per environment. Validate ordered candidate lists against sequential refinement, including zero/single remaining candidates and a stopped flip pass. Keep sweep off by default pending the normal gates.
2. **Screen a bounded merit-based effort increase after a proved equivalence.** The 10M treatment is evidence for *where to spend* effort, not a calibrated default. It gets the strongest xor result while spending no additional work on the two zero-yield controls. [INFERENCE] Compare it against a single productive repeat using the same native meter and report both cumulative sweep work and terminal counts on other families, especially low but nonzero-yield cases that the two controls cannot exercise. Prefer a work cap and a yield density signal over retaining an elevated floor forever based on one pair.
3. **Consider the native `repeat` mechanism separately from the probe bundle.** Both the surgical reference cut and native add-one point in the same direction. For a production probe episode, share or explicitly cap the cumulative work across repeats; don't simply double every component of probing. Plain cadence, a different currency, a global floor, forced queue completion, and premature deepening should not be production priorities from this result.

4. **Retain a low-cost lane in any promotion trial.** The no-floor arm removes almost all fpga overhead and still refutes all five xor copies, with mixed conflict gains/losses; a hard 1M earned-effort gate removes fpga sweep entirely but loses early yield. Test these as cost controls, not presumed improvements.

**Scope.** The experiments establish outcomes here, not family-wide or wall-time regressions, equal CPU work between implementations, or a non-inferiority gate. We did not port the rest of Kissat's probing/simplification bundle, its blocked-watch kitten, or occurrence/dense storage. No results on held-out data and no production or incremental changes.

## Reproduction

Ryzen 9 9950X, Fedora, rustc 1.100.0, GCC 16.2.1. Ran one solver/checker at a time, unlocked. No wall-time performance claims. External 300 s solver and 180 s checker guards; the search caps, not elapsed time, are the experimental horizons. SHA-256s for pinned and experimental binaries and exact inputs: [binaries.sha256](SweepParity/binaries.sha256), [instances.sha256](SweepParity/instances.sha256). Persistent raw stdout+stderr, process codes `.exit`, checker output `.check` and checker codes `.check-exit` are in `/tmp/SweepParity/logs/`; the runner discards proofs only after verified checks or non-UNSAT solver exits.

From the project checkout, prepare the original-input copies:

```sh
root=/tmp/SweepParity
mkdir -p "$root"/{cnf,logs,proof}
for row in \
    x:37382b66a104f6387b5750bf51942996 \
    f:10f58658725d26a71262cd04f3088a1d \
    b:18babbd2835b8a37c6299f8b0301c7c9; do
    for seed in 1 2 3 4 5; do
        /tmp/review-bins/sat-scramble-8c7d812 \
            "/tmp/sat-bench-scr/s11/${row#*:}.cnf" seed="$seed" \
            > "$root/cnf/${row%:*}$seed.cnf"
    done
done
```

Premise commands were `/tmp/review-bins/sat-solver-8c7d812 [--sweep --sweep-trace] --conflicts H -n INPUT` and `tools/bin/kissat -s -n --conflicts=H INPUT`, sequentially for each seed and family; `H=100000` on `x`, `H=5000` otherwise. Traced and trace-off research binaries reproduced the pinned premise decisions, propagations, conflicts, native ticks/work ticks and reference search/kitten ticks for all 15 copies each. Both tracing modes on the reference research build also agreed in total reference `ticks` (not printed by the pinned binary). The native `batchflip` arm additionally matched the stock sweep traces on all 15 copies after excluding only `work=`.

The patches are experiments, not changes to the production tree. Apply [native.patch](SweepParity/native.patch) to `b15baf4` in a disposable checkout; run `cargo build --release -p sat-cli` and copy `target/release/sat-solver` to `/tmp/SweepParity/sat-solver`. [native-v2.patch](SweepParity/native-v2.patch) is a full alternative patch for `batchflip` and `earned`; build separately and save as `sat-solver-v2`. Copy `tools/src/kissat` (4.0.4, `8af8e56f`) to `/tmp/SweepParity/kissat-src`. In that scratch source apply [kissat-v1.patch](SweepParity/kissat-v1.patch), run `./configure --statistics` and `make -C build -j3 kissat`, and retain as `kissat-trace-v1`. Build the same way with [kissat.patch](SweepParity/kissat.patch) instead for the reference `norepeat`/`noflip` controls (`$root/kissat-src/build/kissat`). The runner sets `SWEEP_PARITY_TRACE` to emit `sp` stderr lines; `SWEEP_PARITY_MODE` selects one scratch arm per invocation.

For the later polarity-only experiment apply [native-eligibility.patch](SweepParity/native-eligibility.patch) directly to `b15baf4` and build as `sat-solver-eligibility`. It snapshots signed counts before each round (including only clauses the native environment index exposes), checks them on new and popped candidates and leaves the native lazy queue in place. It does not maintain counts through same-round rewrites.

```sh
src=docs/experiments/SweepParity
REFERENCE_BIN=$root/kissat-trace-v1 bash "$src/run.sh" ref ref-notrace
REFERENCE_BIN=$root/kissat-trace-v1 FAMILIES=x bash "$src/run.sh" \
    ref-nosweep ref-depth2 ref-nogrowth ref-oneround ref-nobulkflip ref-nofloor ref-lowrate ref-nopre
bash "$src/run.sh" on on-notrace base floor10 min0 units queue depth3 complete cadence repeat flip yield warmup
NATIVE_BIN=$root/sat-solver-v2 bash "$src/run.sh" batchflip earned
FAMILIES=x bash "$src/run.sh" ref-norepeat ref-noflip
FAMILIES='f b' bash "$src/run.sh" ref-nopre ref-nofloor
PHASE=solve FAMILIES=x bash "$src/run.sh" on base units repeat yield floor10 cadence queue depth3 complete flip warmup min0
PHASE=solve FAMILIES=x NATIVE_BIN=$root/sat-solver-v2 bash "$src/run.sh" batchflip earned
NATIVE_BIN=$root/sat-solver-eligibility bash "$src/run.sh" eligibility
PHASE=solve FAMILIES=x NATIVE_BIN=$root/sat-solver-eligibility bash "$src/run.sh" eligibility
bash "$src/run.sh" rate2
PHASE=solve FAMILIES=x bash "$src/run.sh" rate2 ref ref-depth2 ref-norepeat ref-lowrate
PHASE=solve FAMILIES=x SEEDS=1 bash "$src/run.sh" ref-nosweep
uv run --no-project "$src/summarize.py" "$root/logs" --rounds > "$src/rounds.tsv"
uv run --no-project "$src/summarize.py" "$root/logs" > "$src/cells.tsv"
```

Each checked refutation used `/tmp/review-bins/sat-bench-8c7d812 check-proof --timeout 180 INPUT PROOF` from the original repo, against that exact renamed input, not the embedded mini formula or a transformed dump. The experimental changes do not add an inference rule: budget and scheduling only change which eligible candidates are tried; the flip variants filter only via satisfying witnesses, and proved consequences still use the original lifting, DRAT and root rewrite paths.

**Stop (14:40):** per-round table and all 17 native arms complete, including 85/85 verified xor-chain refutations (17 arms × five copies). The paired reference solve lane covers full, depth-2, repeat-cut and half-effort configurations on all five; the supplementary `ref-nosweep` solve lane stopped after its first checked cell. No other reference ablation is used as solve-verdict evidence; they are 100k-conflict counter runs. Across all committed cells, 205 UNSAT refutations were verified and no other UNSAT claims are used.
