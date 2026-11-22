# 2026-11-22: factoring and elimination

**Verdict: negative; the flag is not on main.** The integrated `--factor --eliminate --factor-eliminate` lowered coverage against factoring alone (B −0.049 vs +0.028 on `dev-confirm` at 5.3 billion ticks) and halved probe solves inside the full opt-in bundle (4/16 vs 8/16). The code is kept under tag `exp/factor-eliminate` (`5050c65`). Raw records (gitignored, not in the repository) are in `runs/factor-elim/`. `dev-confirm` was used for this pilot (see the disclosure below), so it is no longer fresh for factoring/elimination variants.

## Diagnosis

The one-conflict preprocessing comparison uses branch base `4f5d3dc`, seed 0, the eight named attribution probes and three decompressed `dev-race` instances. Runs used `nice -n 19`, `--conflicts 1`, at most six processes. A temporary diagnostic printed the internal pivot, original variable count, number of removed clauses and number of resolvents at each elimination; fresh pivots are those whose indices exceed the original variable range. These measurements are deterministic work/counters, not wall time. The temporary instrumentation was removed after measurement.

| Instance | Fresh factored | Fresh eliminated in first BVE round | All eliminated, factor+BVE | All eliminated, BVE only | Initial → remaining irredundant literals, factor+BVE |
|---|---:|---:|---:|---:|---:|
| 2a1eb785 | 945 | 0 | 30 | 10 | 73,749 → 93,495 |
| 3b97191d | 942 | 249 | 17,642 | 16,755 | 463,912 → 430,554 |
| 65138afd | 48 | 12 | 1,946 | 1,934 | 105,852 → 129,060 |
| 9e1daf59 | 480 | 0 | 3,150 | 3,150 | 68,520 → 87,420 |
| a8f45f8b | 2,836 | 31 | 1,278 | 1,254 | 525,305 → 522,259 |
| d5efaaee | 11,680 | 64 | 120,077 | 120,057 | 1,842,686 → 2,932,941 |
| d6402b48 | 1,698 | 81 | 360 | 290 | 90,950 → 90,692 |
| f3bda5fc | 1,378 | 36 | 263 | 234 | 77,414 → 77,163 |
| 7083b70c (dev-race) | 182 | 0 | 0 | 0 | 6,968 → 6,968 |
| 8b31606e (dev-race) | 300 | 0 | 0 | 0 | 269,753 → 269,753 |
| c9f7ca54 (dev-race) | 0 | 0 | 16,071 | 16,071 | 496,138 → 441,887 |

Fresh-pivot elimination is real but not universal: 65138afd eliminates 12 of 48 fresh variables and regenerates 48 resolvents for their 48 removed clauses, while 9e1daf59 eliminates none. On 3b97191d, 249 fresh pivots delete 1,925 clauses and add 1,022 resolvents, so not every such elimination is a literal reversal of the original matrix. BVE can also inflate literal counts substantially without adding clauses; the first round on 65138afd increases literals by 23,208 and the first round on d5efaaee by 1,090,255. These observations identify mechanisms, not a causal decomposition of search regressions. Our occurrence product ordering, combined occurrence limit 2000, 100-literal resolvent cap, growing additional-clause bound, and once-only pre-search factoring differ from Kissat's probe/elimination schedule and bounds. A performance conclusion needs the paired pilot below.
Kissat's defaults also use occurrence limit 2,000 and resolvent size limit 100, but its schedule scores `pos*neg - pos - neg` plus branching relevancy, updates neighbours' scores on clause changes, and may reschedule them within a round; ours uses the initial `pos*neg` heap without neighbour updates. Kissat attempts up to two elimination rounds per pass, with a conflict interval of 500 and a 100-per-mille effort setting. Our default BVE interval starts at 10,000 conflicts, effort is 20 per mille, and its bound grows by one per completed invocation up to 16 regardless of completion. Kissat increases its bound only after a complete pass, doubling 0 → 1 → 2 → 4 → 8 → 16. These are source-level differences, not measured causal effects.
Comparing original-variable pivot sets in the first BVE pass, 65138afd and 9e1daf59 eliminate exactly the same original variables with and without prior factoring; on 65138afd the extra 12 eliminations are precisely the fresh variables. On 3b97191d, factoring changes the set by 661 original pivots added and 23 omitted, plus 249 fresh pivots; on 2a1eb785 it adds 28 and omits 8 original pivots. Thus neighbour/pivot-order interaction is instance-dependent and does not explain the initial pivot-set change on 65138afd or 9e1daf59. Later rounds and changed search remain unmeasured here.
With the first-pass zero clause-growth bound, all 12 fresh eliminations on 65138afd, all 31 on a8f45f8b, and all 64 on d5efaaee have equal removed and generated clause counts. On d6402b48, 80 of 81 do; on f3bda5fc, 31 of 36. Thus requiring an originally positive factor saving alone cannot rule out later BVE of a fresh variable after surrounding clauses have changed.




## Candidate

Opt-in `--factor --eliminate --factor-eliminate`: eliminate before initial factoring and factor again after an elimination round that removes at least one variable. The latter gate approximates Kissat's newly-marked-literal gate; it is not identical. Factoring requires `floor(log10(active)) <= elimination_rounds + 4`, uses 100M ticks initially and 50 per mille of search ticks since the last factoring pass afterward, and skips a later pass whose budget cannot cover the estimated setup. It requires strict clause saving greater than the current BVE additional-clause bound, and protects fresh factoring variables from BVE to avoid the measured fresh-pivot reversals, including reversals after neighbours have changed. This protection and our productive-round gate are intentional departures from Kissat. VSIDS fresh scores are already zero; focused VMTF demotion is not implemented. The configuration is experimental and not a default change.

RAT additions use the fresh literal as pivot before deleting the product clauses, and elimination emits RUP resolvents before deleting their parents. Elimination's extension stack remains responsible for model reconstruction. Fresh-variable protection and elimination-before-factor are policy restrictions, not new inference rules.
The binary was built from base `4f5d3dc` with the candidate solver changes in this branch; SHA-256 `e5acd2d3ae9b2b1b4359a39788050533b7f2726736c29b456a2bf91463da9f36`. The host is a Ryzen 9 9950X, Linux 7.3.4 x86-64.


## Pilot protocol

`dev-confirm` only, 72 instances, seeds 0 and 1, 5,300,000,000 work ticks per run; six concurrent `nice -n 19` processes and a 3600 s safety timeout. No held-out instances are used. Commands, with each `{ticks}`, `{seed}` and `{input}` substituted:

```
<bin> -q --tick-limit {ticks} --seed {seed} {input}
<bin> -q --factor --tick-limit {ticks} --seed {seed} {input}
<bin> -q --factor --eliminate --tick-limit {ticks} --seed {seed} {input}
<bin> -q --factor --eliminate --factor-eliminate --tick-limit {ticks} --seed {seed} {input}
```

All four commands were wrapped in `nice -n 19`; consequently the harness's executable hash identifies `nice`, while the candidate binary hash above identifies the solver.

Coverage B is +1 when only the arm solves, −1 when only base solves, and 0 otherwise, averaged over (instance, seed) blocks. UNSAT without proof checking is `unsat_unchecked`; SAT models are checked by the harness. Tick comparisons measure algorithmic work, not wall-clock speed. Success requires B clearly above factoring alone, broad across families, and correctness gates; a pilot is not a promotion decision.
**Cohort disclosure:** The design and parameter choices were fixed from the eight attribution probes and `dev-race` diagnostic runs before the full 72-instance `dev-confirm` pilot. Five named probes (3b97191d, a8f45f8b, d5efaaee, d6402b48 and f3bda5fc) also belong to `dev-confirm`; both their one-conflict diagnostics and their probe-pilot records therefore used that cohort. The full pilot below used all of `dev-confirm`, a confirmation cohort, and must not be used to tune or select variants. These data are no longer fresh for this feature; any future confirmation must use a different cohort.


## Dev-confirm result

All 576 records completed: no wall timeouts, invalid models, crashes, or disagreements. UNSATs here remain `unsat_unchecked`. Base solved 21 SAT and 10 UNSAT; factor solved 19 SAT and 16 UNSAT; old factor+BVE solved 17 SAT and 10 UNSAT; integrated solved 13 SAT and 11 UNSAT. The respective coverage B values versus base are +4/144 = +0.0278, −4/144 = −0.0278, and −7/144 = −0.0486. The integrated candidate fails the success criterion: it is below factoring alone and the gains are not broad. Do not promote it; retain only as an opt-in negative result.

Each table entry for an arm is solved blocks followed by the net coverage numerator (gains minus losses) against base; divide by the number of blocks for that row's B.

| Family | Blocks | Base | Factor | Old | Integrated |
|---|---:|---:|---:|---:|---:|
| overall | 144 | 31 | 35 (+4) | 27 (−4) | 24 (−7) |
| argumentation | 2 | 2 | 2 (0) | 2 (0) | 2 (0) |
| bioinformatics | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| brent-equations | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| cardinality-constraints | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| circuit-equivalence-checking | 8 | 1 | 2 (+1) | 2 (+1) | 2 (+1) |
| crafted-cec | 4 | 0 | 0 (0) | 0 (0) | 1 (+1) |
| diagnosis | 6 | 4 | 4 (0) | 4 (0) | 4 (0) |
| ensemble-computation | 6 | 0 | 0 (0) | 0 (0) | 0 (0) |
| fermat | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| fpga-routing | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| hamiltonian | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| hamiltonian-cycle | 4 | 0 | 0 (0) | 0 (0) | 0 (0) |
| hardware-model-checking | 4 | 0 | 0 (0) | 0 (0) | 0 (0) |
| heule-nol | 6 | 0 | 0 (0) | 0 (0) | 0 (0) |
| hgen | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| independent-set | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| matrix-multiplication | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| maxsat-optimum | 4 | 2 | 1 (−1) | 1 (−1) | 0 (−2) |
| minimal-superpermutation | 4 | 0 | 0 (0) | 0 (0) | 0 (0) |
| miter | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| modcircuits | 2 | 2 | 0 (−2) | 1 (−1) | 1 (−1) |
| multiplier-circuits | 2 | 1 | 1 (0) | 0 (−1) | 0 (−1) |
| mutilated-chessboard | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| oddball-weighing | 2 | 2 | 2 (0) | 0 (−2) | 2 (0) |
| perfect-matching | 2 | 0 | 1 (+1) | 0 (0) | 0 (0) |
| phnf | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| polynomial-multiplication | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| prime-testing | 4 | 1 | 1 (0) | 1 (0) | 0 (−1) |
| pythagorean-triples | 6 | 0 | 0 (0) | 0 (0) | 0 (0) |
| random | 2 | 1 | 1 (0) | 1 (0) | 1 (0) |
| random-graph-xorsat | 4 | 0 | 0 (0) | 0 (0) | 0 (0) |
| rbsat | 2 | 2 | 1 (−1) | 1 (−1) | 1 (−1) |
| register-allocation | 6 | 0 | 5 (+5) | 4 (+4) | 3 (+3) |
| school-timetabling | 6 | 4 | 6 (+2) | 4 (0) | 2 (−2) |
| set-covering | 8 | 1 | 0 (−1) | 0 (−1) | 0 (−1) |
| sgen-balanced | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| software-verification | 4 | 0 | 0 (0) | 0 (0) | 0 (0) |
| sorting-networks | 6 | 4 | 4 (0) | 4 (0) | 4 (0) |
| subsumptiontest | 4 | 0 | 0 (0) | 0 (0) | 0 (0) |
| summle | 2 | 0 | 1 (+1) | 0 (0) | 0 (0) |
| termination-analysis | 2 | 0 | 0 (0) | 0 (0) | 0 (0) |
| test-configuration | 2 | 2 | 2 (0) | 0 (−2) | 0 (−2) |
| unknown-cases | 2 | 2 | 1 (−1) | 2 (0) | 1 (−1) |

## Eight attribution probes

The five `dev-confirm` members use the runs above; the other three are `dev-control` members and were run separately with the same four commands, seeds, tick limit and six-job limit. These are the selected attribution probes, not an unbiased cohort. The entries use the same solved-block count and net coverage numerator as above.

| Family | Blocks | Base | Factor | Old | Integrated |
|---|---:|---:|---:|---:|---:|
| overall | 16 | 6 | 7 (+1) | 2 (−4) | 6 (0) |
| ensemble-computation | 6 | 0 | 0 (0) | 0 (0) | 0 (0) |
| polynomial-multiplication | 2 | 1 | 0 (−1) | 0 (−1) | 1 (0) |
| rbsat | 2 | 1 | 2 (+1) | 0 (−1) | 1 (0) |
| school-timetabling | 2 | 2 | 2 (0) | 2 (0) | 2 (0) |
| summle | 2 | 0 | 1 (+1) | 0 (0) | 0 (0) |
| test-configuration | 2 | 2 | 2 (0) | 0 (−2) | 2 (0) |

Thus B on these 16 blocks is +0.0625 for factor, −0.25 for the old combination and 0 for integrated. No invalid models, crashes or wall timeouts were reported; UNSAT is unchecked in these timing runs.

### Full opt-in bundle after rebasing

After rebasing on main `c070cce`, binary SHA-256 `ff42408358a12ce3159be53bb23b17162c5b80018237fd6cf43599362dc27ca7`, the same eight probes and seeds were run at 5.3 billion ticks with:

```
<bin> -q --eliminate --probe --substitute --sweep --factor --eager-subsume --tick-limit {ticks} --seed {seed} {input}
<bin> -q --eliminate --probe --substitute --sweep --factor --eager-subsume --factor-eliminate --tick-limit {ticks} --seed {seed} {input}
```

The first command is the bundle baseline. The integrated bundle solves 4/16 versus 8/16 for the baseline: B = −4/16 = −0.25, no crashes, invalid models, or answer disagreements, and no wall timeouts. UNSATs in this tick pilot are unchecked.

| Family | Blocks | Bundle | Integrated bundle (net) |
|---|---:|---:|---:|
| ensemble-computation | 6 | 0 | 0 (0) |
| polynomial-multiplication | 2 | 1 | 0 (−1) |
| rbsat | 2 | 2 | 0 (−2) |
| school-timetabling | 2 | 2 | 2 (0) |
| summle | 2 | 1 | 0 (−1) |
| test-configuration | 2 | 2 | 2 (0) |

Raw records: `runs/factor-elim/2026-11-22-factor-elim-bundle.jsonl`. As above, five probes are also `dev-confirm` members; the others are `dev-control`.

## Correctness gates before rebasing

At seed 13 and 5,000 conflicts, default conflicts/decisions/propagations exactly matched `/tmp/ab-bins/main-3f1a537`: 65138afd 5,000/17,273/2,927,644; 02066c11 5,000/36,198/782,367; 2d0c041c 5,000/6,375/274,044; a38affaa 5,000/8,299/464,235. Binary SHA-256 for that reference was `bab3481ac3260045f9b7b1380b431a34a9feb47eeae6dd2fe4252e5017dbd5d8`.

`tools/bin/drat-trim` verified proofs produced with `--factor --eliminate --factor-eliminate` for generated `php holes=7` and `php holes=8`, and for `efc1b7cc3861df8c2b68ca10399b794e` (944 fresh factor variables, 665 eliminated variables). The proof-checked `benchmarks/generated/dev` sweep compared against Kissat at 30 s: both solved 28/29 (16 SAT models and 12 checked UNSAT proofs), one timeout each, no wrong answers, crashes or disagreements. The first attempt to include factoring in the generic DRUP-only differential configurations correctly failed on RAT lemmas; the final tests instead exercise the integrated configuration against brute force and check models, while external DRAT checks verify the proof-producing path. `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --release` passed on this pre-rebase code.

Raw records: `runs/factor-elim/2026-11-22-factor-elim-pilot.jsonl`, `…-probes-extra.jsonl` and `…-proof.jsonl`.

## Gates after rebasing

The four default 5,000-conflict trajectories still matched the same reference in all three counters. `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --release` passed, including the combined-pass and incremental differential configurations. The rebased integrated config with `--sweep --probe --substitute --eager-subsume` produced DRAT proofs verified by `drat-trim` for php-h7 and php-h8 (18 and 21 fresh variables). The rebased integrated config without the extra passes also produced a verified proof for efc1b7cc (944 fresh variables). With the extra passes efc1b7cc returned UNKNOWN at the 5.3-billion tick cap, so its combined-pass proof was inconclusive, not verified. The 32 full-bundle probe runs above were crash-free.

The rebased proof-checked `benchmarks/generated/dev` sweep used integrated, integrated plus all four extra passes, and Kissat with 30 s timeout, 60 s checker timeout and six jobs. Each solved 28/29 (16 verified SAT and 12 proof-verified UNSAT), with one timeout, zero crashes, zero wrong verdicts and no disagreements. Raw: `runs/factor-elim/2026-11-22-factor-elim-rebased-proof.jsonl`.
