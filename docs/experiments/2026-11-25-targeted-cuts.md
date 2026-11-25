# Selective high-width cut sweeping

## Registered comparison

Hypothesis: bit-parallel simulation can nominate cones that repay five-leaf enumeration, preserving the verified [global-width-five](2026-11-25-native-cuts.md) circuit gains without widening everywhere. Pure CNF, same extracted signed AND definitions and root placement. A signature is only a hint. Every installed deduction still uses exact tables and, when requested, local RUP witnesses. No held-out data or change to the solver default.

1. Mechanism: same five orders (6731–6735) of the four native cut prizes; census on old circuit panel and dense prime-testing no-yield controls. Fixed global widths 3/4/5/6; at fixed width five compare full fan-in cones from 64/256/512 fair patterns, 512 mixed biased patterns, and bounded paired frontiers from 512 fair patterns, stopping at shared subgraphs. Same first 64 patterns. Measure actually processed wide nodes, candidate classes, time and ticks, and exact units/equivalences at one-conflict horizon. At the same 512-bit routing, compare widths 4/5/6 if at least one route keeps the known mechanism. Do not use discovered merge counts alone to claim performance.
2. Checked prize: on the twenty fixed case-orders (23286d57, 46241e4c, dd7ee2bf, ddc0720f), compare the best full-cone router and the frontier router if viable against recorded native3/5 results; run the frozen new global5 positive control if its mechanism differs from the stored run. Prefer a router retaining at least 9/10 checked hard UNSAT answers, all five miter checks, and at least four SAT models. Among retained mechanisms pick lower charged root work / proof-producing elapsed time, not the most merges. 60 s producer cap plus 120 s independent original-CNF checker, 13 locked workers. If no route clears, diagnose misses rather than widening the deployment.
3. Broad check: candidate vs incumbent plain, exact plain twin, native auto3 and global5 with proofs written, all 292 dev-race parents on two fresh polarity-preserving orders, five seconds per cell/13 locked workers; use deterministic one-conflict telemetry to compare additional rejected routers without duplicating search. Report SAT/UNSAT/combined PAR-2 (timed UNSAT unchecked until checker replay), per-family changes, wrong verdicts, proof writing/verification and routing misses. Verify candidate-only UNSAT gains separately. Passing requires no material (>5%) PAR-2 regression or pooled coverage loss versus both incumbents, with circuit preservation. Short exploratory runs do not promote defaults. If routing cost or candidate recall is not useful, do not ship the research switches.

Frozen before the broad timing run: choose the fair 256-pattern full-cone router at width five. On the mechanism screen it kept the known width-five yield and had fewer route caps than 512; the checked run compared its own widths 4/5/6 (holding routing fixed), plus the 512-pattern frontier policy at width five. Add a cheaper structural control, `cap5`: widen everywhere only up to 32,768 extracted AND outputs; otherwise use width three. This power-of-two threshold covers the four known prize circuits and skips the dense prime-testing controls. Treat it as a tuned control, not a universal threshold. Run both `cone256` and `cap5` in the same broad invocation against the registered controls. The broad frozen build additionally resumes a partially released fanout list after a routing cap and leaves all inference unchanged.

## What simulation selected

One-conflict horizon: 105 case-orders × 12 arms, 1,260 runs. No solver decided a formula at this horizon and no process crashed. On the four prize circuits (20 orders), all full-cone routes produced the same counts as global width five: 31,036 equivalences and 630 units in total. Cone256 widened 242,318 of 260,562 visited nodes (93%). Frontier512 widened 234,616 (90%) and missed ten equivalences and six units at this horizon. Counts are descriptive, not proof that the deductions coincide.

The two smaller prime-testing controls (`3aa8748c`, `99c81a66`) completed every plan on all ten orders without a skip or fallback. None of these passes or even global width six found a new equivalence or unit. Wider sample sets sharply reduced work spent on false candidates:

| Width-five policy | Nodes actually visited wide | Sum of cut-stage wall (includes routing) |
|---|---:|---:|
| Global, no simulation | 511,039 | 1.288 s |
| 64 fair patterns | 386,717 | 1.099 s |
| 256 fair patterns | 8,975 | 0.741 s |
| 512 fair patterns | 4,212 | 0.597 s |
| 512, mixed biased | 45 | 0.592 s |
| 512, paired frontiers | 2,883 | 0.591 s |

Higher pattern counts are not free. On the three larger prime-testing parents, 512 fair had eight preflight skips and seven routing-cap fallbacks; mixed biased skipped all fifteen. Cone256 did not skip or fall back on any of the 25 prime cells. On the 116,886-variable miter `8fa68e4a`, all 512 variants fell back on all five orders; cone256 widened nearly all the gates it reached and used up much of its mining budget. Its cut benefit there is not established. A skip means the fixed simulation charges cannot fit, not that simulation disproved a match.

One genuine selectivity success was `8a244542` (termination analysis): cone256 widened 24,955 of 342,865 visited gate-orders (7.3%) and retained the exact same counts as global width five (3,080 equivalences, no units). Summed cut time over its five orders was 0.282 s versus 0.711 s global. The other cone routers retained those counts, but 64 patterns widened nearly five times as much. Neither 512-biased signatures nor a priority-queue frontier returned enough incremental benefit to choose them for the whole-set screen.

Implementation: signed AND simulation uses deterministic SplitMix inputs, applies complement after evaluating the complete graph, and hashes every word of each signature. Every mode shares the first 64 fair patterns. Biased mode samples both low and high activation probabilities after the fair prefix. Frontier512 pairs each later output with one representative of its bucket, walking backward at most 256 nodes per pair and stopping at common subgraphs. Cut keys, witness derivation, and clauses emitted are exact and do not rely on the sample bits. A proof is emitted for each used child cut and by splitting/resolving the relevant input assignments. The compiler emitted a genuine `zmm` gate kernel for the native 512-pattern build (Ghidra: `vpxorq`, `vpternlogq`, `vmovdqu64` in `sampled::<8,false>`).

## Checked width and transfer

All rows hold the same 20 circuit case-orders. At widths 4/5/6 the fair 256-bit routing is held fixed. Times count solve and proof writing; independent DRAT checking runs under its own cap. All accepted SAT answers are model checked. The two hard UNSAT parents are `23286d57` and `46241e4c`; the fast miter and SAT CEC are `ddc0720f` and `dd7ee2bf`.

| Policy | Hard UNSAT verified / 10 | Miter verified / 5 | SAT verified / 5 | Overall PAR-2 (60 s) |
|---|---:|---:|---:|---:|
| Cone256, four leaves | 4 | 5 | 5 | 54.88 s |
| Cone256, five leaves | 10 | 5 | 5 | 21.78 s |
| Cone256, six leaves | 9 | 5 | 5 | 27.76 s |
| Frontier512, five leaves | 10 | 5 | 5 | 21.78 s |
| Global five leaves | 10 | 5 | 5 | 21.77 s |

Five wins on this panel, not universally. Six increased the number of wider witnesses but lost one order of `46241e4c` at the cutoff. Cone256 and global5 had indistinguishable producer times in this exploratory concurrent screen; cone256's summed cut stage was about 9% smaller, but those small root differences did not explain the solve times. The original width-three policy checked 8/20 on these same orders in the preceding study. The new global-five control agreed with the previous scratch binary's cut-node/unit/equivalence counts in all 105 root cells.

Both additional parents with ≥10 wide matches on at least three orders were checked (five orders each, same 60 s cap). Every arm decided all ten. On `8a244542`, summed producer time went from 50.93 s with narrow cuts to 31.65 s with cone256 (32.80 s global5); all five models verified. On `8fa68e4a`, all five UNSAT proofs verified, but cone256 was slower: 25.93 s summed against 21.65 s narrow (24.93 s global5). Better selection did not make the changed search better on both families.

Correctness: the final build passed 223 workspace tests. Twenty forward original-CNF DRAT checks exercise signed width-four, width-five, width-six, and a raw-six-to-reduced-five witness. Fixtures assert a wide match actually fired. The final budget test stops partway through a fanout list and requires every downstream gate once after resuming. Zero wrong verdicts or proof rejections in the checked circuit screens. One shell-driver edit occurred while `sat-bench` was running: after the full 100-cell prize log was written, the shell resumed at a changed source offset and exited 127. The scorer independently verified the complete paired grid and proof receipts; no jobs needed to be rerun. Later driver copies were frozen before starting them.

## Whole-set timing screen

All 292 `dev-race` parents, fresh polarity-preserving seeds `1575805284` and `3325003441`, five-second solver cap, 13 locked workers on the 9950X. Each arm includes reading the original formula, cut routing and proof writing. All SAT models were checked; timed UNSAT is explicitly `unsat_unchecked`. PAR-2 uses the full status-labelled cohort including joint timeouts.

| Policy | Checked SAT / 298 | UNSAT unchecked / 286 | Raw / 584 | SAT PAR-2 | UNSAT PAR-2 | Overall PAR-2 |
|---|---:|---:|---:|---:|---:|---:|
| Cuts off | 182 | 222 | 404 | 4.593 s | 2.814 s | 3.722 s |
| Identical off twin | 183 | 225 | 408 | 4.578 s | 2.760 s | 3.687 s |
| Current auto, width three | 183 | 224 | 407 | 4.575 s | 2.752 s | 3.682 s |
| Global width five | 185 | 225 | 410 | 4.528 s | 2.736 s | 3.650 s |
| Cone256, width five | 183 | 225 | 408 | 4.567 s | 2.735 s | 3.670 s |
| Size-capped width five | 183 | 224 | 407 | 4.567 s | 2.752 s | 3.678 s |

Cone256 met the exploratory non-loss/PAR-2 thresholds against both incumbent arms but bought no net answers against the twin (+4/−4). It gained one versus the cheaper size rule (+2/−1), and lost two versus global5 (+0/−2). The first copy's exact off twins differed by three solves; this alone exceeds the normal promotion gate's twin allowance. No family moved by three, no verdict disagreed with the expected status or another answer, and there were no failures/crashes in the timing records.

The router cut visits at wide width from 3.128M to 0.701M (**78% fewer**) while both policies dispatched in 140/584 cells. Summed cut-stage time including proof writing and detection fell from 4.04 to 2.78 s (**31% lower**); 0.257 s of that was routing itself. Six plans preflight-skipped, none hit the dynamic route cap. The size rule used 2.68 s of summed cut-stage time with comparable coverage and no sampling. Both effects on the whole solve are much smaller than natural changes between identical controls.

Eight timed UNSAT claims from the three width-five policies were new relative to both off controls: the two `8fa68e4a` orders and one `70da0b78` order, weighted by which arms answered them. All eight replay obligations passed original-CNF DRAT with matched input SHA-256; the extra size-rule replay on `70da0b78` also passed. All replay producers finished within five seconds; verification was separate. The certificates belong to the replays, not to the discarded timed proof streams. In particular, the two miter orders did not require wide cuts to finish: size-capped width three also checked them.

## Equal-pattern SIMD

Same final source, same fair 512 input patterns and width five, same seven inputs, five paired repeats, no proof, one worker pinned to CPU 15 after the queued timing runs. `-C target-cpu=x86-64-v3` keeps AVX2 available; `-C target-cpu=native` allows this CPU's AVX-512. The gate kernel in the native research build was confirmed with `zmm` instructions; this timing comparison changes whole-build codegen, not just a single instruction. Every pair agreed on deterministic work, cut results and routing counters.

Native/v3 median **paired routing-time ratio 1.037** (per-parent medians 1.032–1.046). The wider hardware target did not speed up the measured routing pipeline at equal samples. That timer includes ordering, signature generation, evaluation, hashing and cone selection, not only Boolean instructions. The earlier win from more patterns was in rejecting false candidate matches, not register-width scaling. No reason to make AVX-512 a requirement.

## Decision and work ledger

Keep the existing native width-three option and off default. Five leaves are worth using for selected circuit experiments; simulation can reject unproductive candidates, but its stage savings did not beat either global five or the cheap control decisively end-to-end. Don't ship more production switches or tune a new size cutoff on the same data. On future circuit workloads, measure repeated verified gains from the extra five-leaf consequences before paying for more elaborate routing. If shortlisting a router, prefer a fair 256-pattern full-cone pass over the paired frontier and unconditional 512-pattern passes tested here.

| Phase | Runs | Batch elapsed | Summed solver CPU | Summed independent checker wall |
|---|---:|---:|---:|---:|
| Root census | 1,260 | 135 s | 1,702 s | — |
| Checked width and frontier screen | 100 | 347 s | 2,529 s | 1,444 s |
| Matched transfer | 30 | 20 s | 187 s | 14 s |
| Broad off/auto/policy timing | 3,504 | 596 s | 7,501 s | — |
| Equal-pattern codegen | 70 | 21 s | 20 s | — |
| Broad certificate replay | 9 | 7 s | 34 s | 11 s |

About 12 minutes to the first verified binary, 18.4 minutes in the machine queue. The broad controls consumed most of the worker CPU. Root-only comparison let us avoid 60 s proof-producing solves for three unchosen routing modes; checkers for the hard circuit wins still took about 24 aggregate minutes, overlapping solver workers. Counts from the root screen alone did not predict the difference between width 4/5/6. Preserve end-to-end checked controls where the deductions actually change; don't duplicate expensive trajectories merely to count them again.

## Reproduction

Base `60783a7bae537254bceee71f06551b4928926224`. In an isolated checkout apply the archived `engine.patch` and `stats.patch` and place `routing.rs` in `crates/sat-cdcl/src/solver/congruence/cuts/`. Build `cargo build --release -p sat-cli` with `RUSTFLAGS='-C target-cpu=native'`. Root/prize/transfer used executable SHA-256 `f13b905ae04111b805d0cca317b525b271a1537db8a8fa4665def3aeaf653264`. Apply `broad.patch` on top for size control and resumable fallback; broad/replay/native SIMD executable `a402abf4e77a06f9ed50c6813ec0db5892afed6e7aceb46acfb8fde18ccf16c9`. Equal-pattern AVX2-class binary uses that same source with `-C target-cpu=x86-64-v3`. Each benchmark includes actual solver digests separately from the `env` wrapper.

Reuse the first five orders and the pinned tools in the [prior cut studies](2026-11-25-native-cuts.md). `prepare-mechanism.sh` builds the native prize, transfer and prime control inputs. `prepare.sh 1575805284 3325003441` verifies compressed dev-race source hashes and materializes the broad copies. In the study checkout, run `run.sh` as shown by the archived records and queue logs; `broad-driver.sh` is the frozen broad driver. `uv run --no-project python score.py score` accepts the root, prize, transfer or same-phase broad JSONLs; `mechanism.py` and `simd-score.py` generate the specialised receipts. `proof-width.sh` reconstructs the hand-built proof inputs and requires a real wide cut and a forward proof check. Keep outputs on tmpfs. The archive contains results and source patches, not the CNFs or large proofs.

[Raw records, source patches and proof receipts](2026-11-25-targeted-cuts-data.tar.xz), SHA-256 `841c3e89bc74901a6ef716225074742ed7b72fd44ecc73471beb9c6a6d171b1b`. The control preparation and all archive scorers were exercised from a clean extraction.
