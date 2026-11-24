# Elimination parity, 2026-11-24

## Question and protocol

Hypothesis: the difference in achieved bounded variable elimination (BVE) is due to scheduling/effort and/or definitional gate resolution. Reference: Kissat 4.0.4. Compare one deterministic copy-11 instance per `dev-race.tsv` family, four arms, 50,000 conflicts. For a selected high-gap instance test both ablations on five fresh renamed copies. Counters/conflicts are the outcome; the shared machine precludes a wall-speed claim. Stop at 50 families plus the selected prize runs and mechanism comparison, within two hours.

A 15 s per-arm safety limit was added to the panel to make the two-hour cap compatible with 276 sequential runs; it can censor a panel cell before 50,000 conflicts. Censored/solved rows must not be interpreted as matched-budget outcomes. Prize runs use 2,000,000 conflicts and a 120 s harness limit. One solver process at a time, unlocked, alongside other machine users.

## Implementation comparison

* Ours runs BVE once before search (`crates/sat-cdcl/src/solver.rs:727`) and later only from restart processing (`solver.rs:1953-1961`); first configured interval 10,000 conflicts, subsequent gap `10000*(rounds+1)`. A returned/skipped pass does not increment rounds but the scheduling update still executes.
* Ours charges setup, clause scanning, literal visits, hashing, duplicate scans, and commit work against `max(10000, 0.020 * search ticks since last BVE)`. First pass is raised to at least 20 times estimated setup, and a later pass whose budget is below twice setup returns without a round (`eliminate.rs:45-59,73-119,141-145,153-164,179-182,215-225,253-270`). `--eliminate-effort 100` changes only the multiplier. This is **not** equivalent to Kissat's 100 permille: ticks and charged work differ.
* Kissat schedules from `kissat_eliminating` only when irredundant clauses remain, reduction was not just performed at this conflict, the conflict limit is reached and eliminate/subsume marks have changed (`tools/src/kissat/src/eliminate.c:21-38`). Its first limit is 500 conflicts times a formula-size-dependent multiplier at least 25; later intervals are `500*n*log10(n+9)^2` with the same multiplier (`kimits.c:27-57,88-97,123-126`, `kimits.h:112-131`, `eliminate.c:595-601`). A Kissat elimination invocation has up to two internal rounds (`eliminate.c:416-527`), so its `eliminations` and our `eliminate_rounds` count invocations, not comparable internal passes.
* Kissat's effort is **number of attempted resolution pairs**, and is 0.1 times `max(search ticks since last invocation, 10 million)` (`kimits.h:135-170`, `resolve.c:154-158`, `eliminate.c:428,478-485`); it checks after popping each candidate, so an atomic attempt can overshoot. Our work-unit budget instead charges many operations per resolution attempt. Both use occurrence/clause limits 2000 and 100 by default, but ours also rejects a pure variable once either list individually exceeds the occurrence limit (`eliminate.rs:153-174`); Kissat exempts pure literals from its summed-occurrence limit (`resolve.c:273-301`).
* Bound means permitted net clause growth: ours starts 0 and grows by one per counted invocation up to 16 regardless of whether a pass finished (`eliminate.rs:137,176`); Kissat's bound update function is written to raise 0→1→2→4→8→16 only after completion and retry all variables on growth (`eliminate.c:329-372`; `resolve.c:282-294`). **Correction from follow-up instrumentation:** the caller's completion test observes the outer `last_round_eliminated`, shadowed by the loop-local variable, and tests `remain` after releasing the heap (`eliminate.c:426,466,518-529,543-545`). Thus it reports complete on normal budget-exhausted exits too; traces show doubling despite unfinished queues. Do not infer actual completion-based growth from the update function alone. Ours removes duplicate/existing resolvents before counting, whereas Kissat counts generated nontautological resolvents (`eliminate.rs:214-250`, `resolve.c:189-245`). Ours orders candidates initially by occurrence product and does not update the queue after commits; Kissat uses capped product minus sum plus activity/relevancy and updates/reinserts neighbors (`eliminate.rs:124-130`, `eliminate.c:41-80,94-116`).
* `--extract=0` disables BVE gate extraction specifically (`gates.c:34-38`), not independent congruence extraction. The default tries equivalence, AND, ITE and a general bounded Kitten definition (`gates.c:34-58`, `equivalences.c:5-36`, `ands.c:6-86`, `ifthenelse.c`, `definition.c:91-162`). General definitions are UNSAT-core based and can derive units (`definition.c:128-163,188-221`). Gate resolution restricts pairs to gate-vs-other on both sides (plus gate-vs-gate where required), instead of all positive-by-negative pairs (`resolve.c:311-350`). XOR code in this revision is `congruence/xor` machinery, not a distinct `xors.c` BVE extractor: do not claim `--xors=0` isolates BVE gates.

## Panel results

The panel comprises 69 labels (68 named families plus the unlabelled `unknown` bucket), 276 arms. All ours arms either returned a result or reached 50,000 conflicts; the only reference censored family was sorting-networks (both Kissat arms stopped at about 29,000 conflicts at the 15 s safety cap). Kissat conflict checks can overshoot 50,000 by a few. Complete raw counters, statuses, termination codes, actual conflicts and elapsed safety-limit measurements are in [the TSV](2026-11-24-ElimParity.tsv). No UNSAT proof was checked in this exploration; panel UNSAT claims are `unsat_unchecked`.

Fractions are decimal, not percent; `NA` means undefined or not exposed. Each cell is **invocations / eliminated / eliminated divided by active at first invocation**, not the number of internal Kissat rounds. First-invocation active populations differ between solvers and configurations, and cumulative elimination may include newly introduced variables: the ratio is not a fixed-cohort survival rate. For ours the initial active count is variables occurring in irredundant clauses at first BVE; for Kissat it is the verbose first-pass `out of` count. The raw TSV also records our resolvents added and clauses removed, and Kissat's attempted resolution pairs. The pinned Kissat binary does not expose BVE-specific added-resolvent or removed-clause counters; attempted pairs include failed and tautological attempts and must not be called added resolvents. This limitation prevents the requested like-for-like clause-count table.

Both-solver conflict-matched subset: among 34 families/buckets with a nonzero reference denominator and both ours and Kissat reaching at least 50,000, median ours/Kissat eliminated is 0.495; effort 100/Kissat median 0.923. Default ratio below 0.5: argumentation, battleship, cellular-automata, clique-formulas, cryptography, edge-matching, ensemble-computation, multiplier-circuits, planning, puzzle, random-csp, random-modularity, rbsat, set-covering, subgraph-isomorphism, summle and the unlabelled bucket. With effort 100 the remaining >2× gaps are battleship, cellular-automata, cryptography, multiplier-circuits and random-modularity. Among 35 matched Kissat/gates-off rows with nonzero default count, median signed fraction lost is 0; only cellular-automata loses over half (967→185, 80.9%). These are single-copy *counter screens*, not proof of a performance benefit or of causal attribution; matched conflict counts are not matched search states. Other >2× raw ratios visible below include early solves and are not comparable at a fixed horizon.

| family (hash prefix) | ours rounds / vars / active | 100‰ rounds / vars / active | Kissat rounds / vars / active | gates off rounds / vars / active | ours/K | 100‰/K | gate loss |
|---|---:|---:|---:|---:|---:|---:|---:|
| alloy-vpn-models (d7f01fd4) | 1/20730/0.546 | 1/20730/0.546 | 0/0/NA | 0/0/NA | NA | NA | NA |
| argumentation (8b31606e) | 1/3/0.003 | 2/181/0.193 | 2/210/0.216 | 2/210/0.216 | 0.014 | 0.862 | 0.000 |
| battleship (5baf53a1) | 1/0/0.000 | 1/0/0.000 | 2/37/0.037 | 2/37/0.037 | 0.000 | 0.000 | 0.000 |
| bioinformatics (04907203) | 1/388/0.215 | 3/608/0.337 | 2/623/0.320 | 2/621/0.319 | 0.623 | 0.976 | 0.003 |
| bounded-model-checking (b9bd54b8) | 1/822/0.291 | 1/822/0.291 | 0/0/NA | 0/0/NA | NA | NA | NA |
| brent-equations (18babbd2) | 1/17768/0.248 | 1/17768/0.248 | 0/0/NA | 0/0/NA | NA | NA | NA |
| cardinality-constraints (67158b82) | 1/578/0.349 | 3/682/0.412 | 2/505/0.425 | 2/372/0.313 | 1.145 | 1.350 | 0.263 |
| cellular-automata (bc71c439) | 1/14/0.000 | 1/14/0.000 | 2/967/0.027 | 2/185/0.005 | 0.014 | 0.014 | 0.809 |
| clique-formulas (cb2e8b7f) | 1/41/0.116 | 2/81/0.230 | 2/123/0.347 | 2/123/0.347 | 0.333 | 0.659 | 0.000 |
| clustered-random (8d6d41e7) | 2/232/0.236 | 3/256/0.261 | 2/245/0.249 | 2/245/0.249 | 0.947 | 1.045 | 0.000 |
| coloring (f98c70f0) | 1/900/0.333 | 1/900/0.333 | 1/900/0.333 | 1/900/0.333 | 1.000 | 1.000 | 0.000 |
| cover (dac6f7f5) | 1/209/0.412 | 3/270/0.533 | 2/244/0.622 | 2/244/0.622 | 0.857 | 1.107 | 0.000 |
| crafted-cec (8390dca2) | 2/24166/0.794 | 3/24329/0.799 | 2/26012/0.854 | 2/24982/0.820 | 0.929 | 0.935 | 0.040 |
| cryptography (8a71b6a5) | 1/78/0.032 | 3/169/0.068 | 2/398/0.166 | 2/217/0.091 | 0.196 | 0.425 | 0.455 |
| cryptography-cbmc (437a986d) | 1/17409/0.682 | 1/17409/0.682 | 1/19524/0.715 | 1/19351/0.708 | 0.892 | 0.892 | 0.009 |
| diagnosis (4e955208) | 1/26505/0.312 | 2/33872/0.399 | 2/40136/0.536 | 2/36552/0.488 | 0.660 | 0.844 | 0.089 |
| dining-philosophers (939ff1d8) | 1/568/0.718 | 1/568/0.718 | 0/0/NA | 0/0/NA | NA | NA | NA |
| edge-matching (edfce5a5) | 1/12/0.006 | 2/243/0.112 | 2/226/0.101 | 2/229/0.102 | 0.053 | 1.075 | -0.013 |
| ensemble-computation (fd717a75) | 1/1829/0.044 | 2/14575/0.353 | 2/11979/0.369 | 2/11688/0.360 | 0.153 | 1.217 | 0.024 |
| equivalence-chain-principle (9cd3acdb) | 1/17905/0.289 | 1/17905/0.289 | 2/24997/0.396 | 2/24993/0.396 | 0.716 | 0.716 | 0.000 |
| fdmus (e8f7859e) | 1/1273/0.813 | 1/1273/0.813 | 0/0/NA | 0/0/NA | NA | NA | NA |
| fermat (938be7a0) | 1/754/0.223 | 3/798/0.236 | 2/202/0.080 | 2/163/0.065 | 3.733 | 3.950 | 0.193 |
| fpga-routing (10f58658) | 1/1404/0.289 | 1/1404/0.289 | 0/0/NA | 0/0/NA | NA | NA | NA |
| genurq (039b45f4) | 1/16/0.065 | 1/16/0.065 | 0/0/NA | 0/0/NA | NA | NA | NA |
| glassy-gen (3f9eb8a8) | 1/1/0.005 | 2/1/0.005 | 1/1/0.005 | 1/1/0.005 | 1.000 | 1.000 | 0.000 |
| hamiltonian (22df1827) | 2/0/0.000 | 3/0/0.000 | 2/0/0.000 | 2/0/0.000 | NA | NA | NA |
| hardware-model-checking (546f8e06) | 1/30244/0.590 | 1/30244/0.590 | 2/39879/0.762 | 2/37793/0.722 | 0.758 | 0.758 | 0.052 |
| hgen (072785fd) | 1/0/0.000 | 2/0/0.000 | 2/0/0.000 | 2/0/0.000 | NA | NA | NA |
| matrix-multiplication (037d21e0) | 1/0/0.000 | 1/0/0.000 | 2/174/0.045 | 1/44/0.011 | 0.000 | 0.000 | 0.747 |
| minimal-disagreement-parity (2ecabde9) | 0/0/NA | 0/0/NA | 0/0/NA | 0/0/NA | NA | NA | NA |
| minimal-superpermutation (1b8c45c4) | 1/4484/0.642 | 2/4612/0.660 | 2/4800/0.687 | 2/4800/0.687 | 0.934 | 0.961 | 0.000 |
| miter (bd402997) | 2/1517/0.103 | 3/4657/0.317 | 2/5495/0.621 | 2/4599/0.520 | 0.276 | 0.847 | 0.163 |
| modcircuits (b1afc919) | 1/36/0.098 | 1/36/0.098 | 1/116/0.198 | 1/112/0.191 | 0.310 | 0.310 | 0.034 |
| mosoi-289 (1167631f) | 0/0/NA | 0/0/NA | 0/0/NA | 0/0/NA | NA | NA | NA |
| multiplier-circuits (0c5d7e7a) | 2/172/0.012 | 3/174/0.012 | 2/6015/0.496 | 1/3832/0.316 | 0.029 | 0.029 | 0.363 |
| mutilated-chessboard (dea0f4c1) | 1/102/0.288 | 2/102/0.288 | 2/122/0.345 | 2/125/0.353 | 0.836 | 0.836 | -0.025 |
| oddball-weighing (c569d4b2) | 1/1615/0.484 | 2/2157/0.647 | 2/1216/0.603 | 2/1207/0.598 | 1.328 | 1.774 | 0.007 |
| or_randxor (758f9ed6) | 2/1345/0.786 | 3/1351/0.789 | 2/1360/0.799 | 2/1358/0.797 | 0.989 | 0.993 | 0.001 |
| ordering-principle (40d26f31) | 1/0/0.000 | 1/0/0.000 | 1/0/0.000 | 1/0/0.000 | NA | NA | NA |
| p-center (d971241c) | 0/0/NA | 0/0/NA | 0/0/NA | 0/0/NA | NA | NA | NA |
| parity-games (6e1d60d1) | 1/107/0.359 | 1/107/0.359 | 0/0/NA | 0/0/NA | NA | NA | NA |
| phnf (e7343148) | 1/161/0.004 | 2/1165/0.029 | 2/25079/0.437 | 2/24628/0.430 | 0.006 | 0.046 | 0.018 |
| planning (e5b11161) | 1/2792/0.187 | 2/6026/0.405 | 2/6128/0.447 | 2/4782/0.349 | 0.456 | 0.983 | 0.220 |
| polynomial-multiplication (9e1daf59) | 1/3150/0.436 | 2/3150/0.436 | 2/3150/0.436 | 2/2598/0.359 | 1.000 | 1.000 | 0.175 |
| prime-testing (8b193463) | 1/1425/0.014 | 1/1425/0.014 | 2/61090/0.769 | 1/57248/0.720 | 0.023 | 0.023 | 0.063 |
| puzzle (0a5ae0d5) | 1/139/0.062 | 2/362/0.162 | 2/613/0.236 | 2/613/0.236 | 0.227 | 0.591 | 0.000 |
| ramseycube (957bbd4b) | 0/0/NA | 0/0/NA | 0/0/NA | 0/0/NA | NA | NA | NA |
| random (ec9d716c) | 1/0/0.000 | 2/0/0.000 | 2/0/0.000 | 2/0/0.000 | NA | NA | NA |
| random-circuits (adf6dacd) | 1/306/0.097 | 1/306/0.097 | 2/310/0.100 | 2/253/0.082 | 0.987 | 0.987 | 0.184 |
| random-csp (d429ab8e) | 1/78/0.034 | 3/808/0.352 | 2/652/0.272 | 2/652/0.272 | 0.120 | 1.239 | 0.000 |
| random-graph-xorsat (a5455ab7) | 1/36/0.300 | 2/37/0.308 | 1/42/0.350 | 1/42/0.350 | 0.857 | 0.881 | 0.000 |
| random-modularity (d7be1fc6) | 1/45/0.020 | 2/78/0.035 | 2/170/0.079 | 2/173/0.080 | 0.265 | 0.459 | -0.018 |
| rbsat (2a1eb785) | 1/56/0.013 | 2/997/0.240 | 2/1163/0.268 | 2/1163/0.268 | 0.048 | 0.857 | 0.000 |
| reg-n (303ba611) | 1/2522/0.511 | 1/2522/0.511 | 0/0/NA | 0/0/NA | NA | NA | NA |
| register-allocation (246afd75) | 1/40/0.158 | 3/68/0.269 | 2/75/0.296 | 2/75/0.296 | 0.533 | 0.907 | 0.000 |
| relational-dependencies (8833e405) | 1/0/0.000 | 1/0/0.000 | 0/0/NA | 0/0/NA | NA | NA | NA |
| scheduling (829d75d6) | 1/6991/0.120 | 1/6991/0.120 | 2/15767/0.270 | 2/8824/0.151 | 0.443 | 0.443 | 0.440 |
| set-covering (75cc1f02) | 1/3/0.002 | 3/482/0.320 | 2/320/0.212 | 2/320/0.212 | 0.009 | 1.506 | 0.000 |
| software-verification (19b53b59) | 0/0/NA | 0/0/NA | 0/0/NA | 0/0/NA | NA | NA | NA |
| sorting-networks (000a41cd) | 1/404/0.015 | 1/404/0.015 | 2/1469/0.053 | 2/1230/0.044 | 0.275 | 0.275 | 0.163 |
| subgraph-isomorphism (34edff0f) | 1/95/0.019 | 2/855/0.167 | 2/1440/0.244 | 2/1440/0.244 | 0.066 | 0.594 | 0.000 |
| subsumptiontest (4282ea42) | 1/0/0.000 | 1/0/0.000 | 2/0/0.000 | 2/0/0.000 | NA | NA | NA |
| summle (085b8ebc) | 1/5424/0.166 | 3/8272/0.253 | 2/12661/0.431 | 2/12088/0.412 | 0.428 | 0.653 | 0.045 |
| termination-analysis (5cf0eee7) | 1/33935/0.165 | 1/33935/0.165 | 0/0/NA | 0/0/NA | NA | NA | NA |
| test-configuration (65138afd) | 1/1933/0.159 | 2/2653/0.218 | 2/2912/0.239 | 2/2912/0.239 | 0.664 | 0.911 | 0.000 |
| testpattern-generation (1f679d62) | 1/434/0.451 | 1/434/0.451 | 0/0/NA | 0/0/NA | NA | NA | NA |
| theorem-proving (d9ffb5e2) | 1/334/0.332 | 1/334/0.332 | 0/0/NA | 0/0/NA | NA | NA | NA |
| unknown (0bc5a5c4) | 1/128/0.121 | 2/352/0.332 | 2/356/0.340 | 2/350/0.335 | 0.360 | 0.989 | 0.017 |
| xor-chain (37382b66) | 1/440/0.045 | 3/1077/0.111 | 2/487/0.056 | 2/455/0.052 | 0.903 | 2.211 | 0.066 |

Among the 37 rows where both ours arms and Kissat all reach the cap, effort 100 raises the number eliminated in 27, lowers it in none, and leaves it unchanged in 10. Examples (default / effort 100 / Kissat) are argumentation 3/181/210, ensemble-computation 1,829/14,575/11,979, and cellular-automata 14/14/967. On cellular-automata extraction-off Kissat eliminates 185, implicating gate extraction in the *reference's counter difference on this copy*. On argumentation extraction off leaves 210 unchanged, implicating the effort/scheduling path rather than gate extraction as the more promising first difference to test. [INFERENCE] Different trajectories can contribute to all these counter changes; these observations alone do not identify which budget or policy component is necessary.

## Reproduction and measurement limitations

Main source snapshot `3f07b0b`; pinned search binaries are from `8c7d812` and the experimental-flag variant from `ea408f1` (the latter was supplied as identical without its extra switches). Host: Ryzen 9 9950X, Fedora Linux x86-64. SHA-256:

| file | SHA-256 |
|---|---|
| `/tmp/review-bins/sat-solver-8c7d812` | `fef59ed5ef82526feadd9b80af33dc040d3fa7b56eebb016a0109ae4d9a15272` |
| `/tmp/review-bins/sat-solver-elim-ea408f1` | `50e96e3f14f97dcf56ca1d342a5f572217fae97468930cc1574a3af2ee9bcbf4` |
| `/tmp/review-bins/sat-scramble-8c7d812` | `1d99c9a30385e326af2dd15660b7eb6dbe6ecca3b0b29c2732267e364075452c` |
| `/tmp/review-bins/sat-bench-8c7d812` | `6b2f0c3579d766c2add4d37c4533dd3fd8283ee890dadefdceb77846bd2d3e67` |
| `tools/bin/kissat` | `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c` |

Selection: `awk -F '\t' 'NR>1&&!a[$3]++{print $3,$1,$4}' benchmarks/sets/dev-race.tsv`. For each selected hash `H`, `F=/tmp/sat-bench-scr/s11/$H.cnf` and in this order:

```sh
/tmp/review-bins/sat-solver-elim-ea408f1 --conflicts 50000 --time-limit 15 "$F"
/tmp/review-bins/sat-solver-elim-ea408f1 --conflicts 50000 --time-limit 15 --eliminate-effort 100 "$F"
tools/bin/kissat --conflicts=50000 --time=15 -s -v "$F"
tools/bin/kissat --conflicts=50000 --time=15 -s -v --extract=0 "$F"
```

Each command's merged output was retained under `/tmp/ElimParity/$H-ARM.log`, with a 23 s external emergency timeout; `/tmp/ElimParity/panel-runs.jsonl` records argv and exits. Those scratch files are ephemeral; the checked-in TSV is the durable counter extract. The panel ran before the five-copy prize rather than establishing the original `303480ca` premise first; the panel is therefore a selection screen, not confirmation of that premise. The prize comparison below explicitly retests it on copies. Instance and config choice is post-selection, not a representative estimate for the family.

## Prize: renamed copies

The named random-circuits instance `303480ca7e8322d771c94caf4ebd4e95` is the motivating premise. We also selected argumentation `8b31606e10656ff7eb2936262b647443` (effort counter gap with no Kissat gate-count loss) and cellular-automata `bc71c439e136607aadbbac91cc34d378` (large Kissat extraction-off counter loss). The latter two were chosen after inspecting the panel. Each copy is a further polarity-preserving rename and shuffle of copy 11 using seeds 1–5, not an independent instance.

For `303480ca`, all five effort-100 SAT models and all ten Kissat SAT models were independently checked by `sat-bench`; ours default solved four, also model-checked, with seed 2 censored at 1,205,009 conflicts. On the four both solved, increasing effort saved 24.3%, 38.3%, 25.7%, and 48.6% of conflicts (median 32.0%), so the named premise's conflict benefit holds directionally on the four comparable copies, not as an exact 35% universal gain. Kissat gates-off/default conflict changes across the five copies have mixed signs; the counter result is not by itself an unambiguous speed claim. Absolute conflicts are in the per-copy table below. This is instance-specific and does not establish wall-clock speed, especially under the shared-machine safety limit.

For argumentation, all five default and gates-off Kissat runs are exactly identical in conflict and eliminated-variable counts, and all ten SAT models verify. Effort 100 in ours is strictly worse in conflicts on four copies (two hit 2M without a result), and better on one; all eight returned SAT models verify. More eliminated variables is not inherently fewer conflicts, and the 50k counter gap is not a prize in itself. These two named instance results argue against adopting a global effort change purely from parity counters.

For cellular-automata the reference default eliminated many more variables on every copy (10,459–12,857 vs 532–4,073 with extraction off), but *unchecked* UNSAT conflict outcomes are mixed: default is faster on seeds 2, 3 and 5, extraction-off on seeds 1 and 4 (seed 1 default hits the conflict cap). The claims are not proof-verified and are reported solely as diagnostic observations, not verified UNSAT evidence. They do not support a consistent causal performance gain for extraction on this instance. Ours similarly has mixed diagnostic conflict outcomes. Proof checking would be necessary before treating these UNSAT answers as evidence.

Cells below are `verdict / conflicts / BVE invocations / eliminated`, with `unknown` denoting a conflict or wall cap. SAT verdicts are checked against the exact renamed input by sat-bench; `unsat_unchecked` is not independently proved. The associated [raw JSONL](2026-11-24-ElimParity-prize.jsonl) contains full per-run provenance, copy SHA-256 and safety timeouts; [the compact TSV](2026-11-24-ElimParity-prize.tsv) adds conflict and BVE counters extracted from full stdout. Times are not speed measurements.

| instance / seed | ours | effort 100 | Kissat | gates off |
|---|---:|---:|---:|---:|
| 303480ca-s1 | sat_verified/754368/7/677 | sat_verified/571192/8/1053 | sat_verified/218267/5/1056 | sat_verified/217680/5/996 |
| 303480ca-s2 | unknown/1205009/10/585 | sat_verified/614891/9/902 | sat_verified/154071/4/1040 | sat_verified/217204/5/997 |
| 303480ca-s3 | sat_verified/951195/9/558 | sat_verified/586429/9/1006 | sat_verified/237335/5/1048 | sat_verified/223328/5/970 |
| 303480ca-s4 | sat_verified/879576/8/556 | sat_verified/653154/10/1004 | sat_verified/177295/5/1048 | sat_verified/224387/5/994 |
| 303480ca-s5 | sat_verified/1133352/10/578 | sat_verified/582837/9/975 | sat_verified/177305/5/1050 | sat_verified/214625/5/996 |
| 8b31606e-s1 | sat_verified/1218773/7/469 | unknown/2000000/19/610 | sat_verified/516796/7/636 | sat_verified/516796/7/636 |
| 8b31606e-s2 | sat_verified/247565/2/180 | sat_verified/414705/8/483 | sat_verified/1366463/11/624 | sat_verified/1366463/11/624 |
| 8b31606e-s3 | sat_verified/1255196/7/460 | unknown/2000000/19/594 | sat_verified/541425/7/650 | sat_verified/541425/7/650 |
| 8b31606e-s4 | sat_verified/1579991/8/485 | sat_verified/1186423/14/580 | sat_verified/1759480/12/650 | sat_verified/1759480/12/650 |
| 8b31606e-s5 | sat_verified/218551/2/182 | sat_verified/357579/7/466 | sat_verified/81570/3/301 | sat_verified/81570/3/301 |
| bc71c439-s1 | unknown/1913917/5/941 | unknown/1948490/15/1475 | unknown/2000001/14/12857 | unsat_unchecked/443548/7/1929 |
| bc71c439-s2 | unsat_unchecked/833692/2/529 | unsat_unchecked/763157/8/822 | unsat_unchecked/566122/8/11235 | unsat_unchecked/1353854/12/3196 |
| bc71c439-s3 | unsat_unchecked/1053700/3/615 | unknown/2000000/16/1628 | unsat_unchecked/389120/7/11365 | unsat_unchecked/959794/10/2878 |
| bc71c439-s4 | unknown/1991563/4/638 | unknown/2000000/16/1596 | unsat_unchecked/469370/7/10459 | unsat_unchecked/138501/4/532 |
| bc71c439-s5 | unsat_unchecked/701170/2/33 | unsat_unchecked/226932/3/444 | unsat_unchecked/940745/10/12715 | unsat_unchecked/1879841/14/4073 |

Prize reproduction (the wrapper records complete output while passing the unmodified solver's exit code to the independently model-checking harness):

```sh
for H in 303480ca7e8322d771c94caf4ebd4e95 8b31606e10656ff7eb2936262b647443 bc71c439e136607aadbbac91cc34d378; do
  for N in 1 2 3 4 5; do
    /tmp/review-bins/sat-scramble-8c7d812 "/tmp/sat-bench-scr/s11/$H.cnf" "seed=$N" \
      > "/tmp/ElimParity/prize/${H:0:8}-s$N.cnf"
  done
done
# prize-wrapper.sh takes ARM and FILE, invokes one of:
/tmp/review-bins/sat-solver-elim-ea408f1 --conflicts 2000000 --time-limit 118 "$F"
/tmp/review-bins/sat-solver-elim-ea408f1 --conflicts 2000000 --time-limit 118 --eliminate-effort 100 "$F"
tools/bin/kissat --conflicts=2000000 --time=118 -s "$F"
tools/bin/kissat --conflicts=2000000 --time=118 -s --extract=0 "$F"
# Each command is piped through tee into /tmp/ElimParity/prize/NAME-ARM.log;
# wrapper enables pipefail and exits ${PIPESTATUS[0]}.
/tmp/review-bins/sat-bench-8c7d812 run \
  --solver 'ours=/tmp/ElimParity/prize-wrapper.sh ours {input}' \
  --solver 'effort100=/tmp/ElimParity/prize-wrapper.sh effort100 {input}' \
  --solver 'kissat=/tmp/ElimParity/prize-wrapper.sh kissat {input}' \
  --solver 'gatesoff=/tmp/ElimParity/prize-wrapper.sh gatesoff {input}' \
  --instances /tmp/ElimParity/prize --timeout 120 --jobs 1 \
  --out /tmp/ElimParity/prize.jsonl --tag ElimParity
```

The internal 118 s limit allows a normal UNKNOWN and final counters before the harness's 120 s hard wall timeout. The wrappers and full logs are ephemeral; solver binary hashes and command arguments are specified above, the raw JSONL records actual outcomes, and the TSV records the full reported counters. UNSAT proof files were intentionally not requested; do not treat the UNSAT claims as verified.

## Fixed 200,000-conflict premise replay

Replaying the motivating case at the claimed horizon on all five renamed copies gives the following, with `conflicts / BVE invocations / eliminated`; `SAT` is independently model-checked, all other cells are UNKNOWN at the limit. Kissat can overshoot slightly. This supports the large default elimination gap but **does not reproduce the claim that effort 100 reaches approximately 1,000 eliminated variables by 200,000 conflicts** on these copies. It reaches 311–531, while default reaches 269–373. Kissat's 970–1,056 includes three SAT runs terminating before the cap, so those cells are not fixed-horizon state comparisons.

| copy | ours | ours 100‰ | Kissat | Kissat no extraction |
|---|---:|---:|---:|---:|
| seed 1 | 200000/2/373 | 200000/3/498 | 200003/5/1056 | 200000/5/996 |
| seed 2 | 200000/1/275 | 200000/4/311 | SAT 154071/4/1040 | 200000/5/997 |
| seed 3 | 200000/1/269 | 200000/4/531 | 200001/5/1048 | 200000/5/970 |
| seed 4 | 200000/2/373 | 200000/4/483 | SAT 177295/5/1048 | 200001/5/994 |
| seed 5 | 200000/2/278 | 200000/4/514 | SAT 177305/5/1050 | 200001/5/996 |

Same commands as the prize except replace the conflict cap with `200000`, internal time limit with 30 s, and sat-bench wall limit with 32 s. Runs use only these five already-generated copies, jobs=1; outputs and complete argv are in `/tmp/ElimParity/horizon/` and `/tmp/ElimParity/horizon.jsonl` (scratch). An all-UNKNOWN ours result at 200k is not a solve, and 100‰ at eventual solve is not the same endpoint as 200k.

## Ranked recommendation

1. **Instrument before changing policy.** Add per-invocation due/skip reasons, setup, available/consumed budget, attempted pairs, queue completion, bound and active-variable counts to our BVE, with comparable counters in a research-only Kissat build. Then separate the setup guard, effort accounting units, and schedules by intervention on the selected copies. The present effort switch changes a multiplier, not just a Kissat-equivalent budget; 27/37 counter increases and the `303480ca` conflict benefit justify isolating mechanism, but argumentation is a clear regression. No new global 100‰ default from this evidence.
2. **Gate extraction is a second priority, conditional on a verified prize.** It strongly changes the reference's cellular-automata elimination counts over five copies but does not show a consistent conflict prize there; no blanket recommendation to implement Kitten definitions follows. Ablate equivalence/AND/ITE/general definitions individually, proof-check UNSAT before relying on it, and extend to instances where performance impact is consistent. If warranted, start with existing syntactic gate machinery and proof/model-extension correctness, not a broad unmeasured Kitten port.
3. **Study the geometric bound and refreshed candidate queue after instrumentation.** Kissat's bound growth and neighbor score updates are concrete parity differences, but neither is isolated by the first screen. The follow-up below corrects the initial interpretation of completion and tests geometric growth per actual call.

Decision: continue mechanism isolation, do not promote a default or claim broad speedup from this screen.
## Follow-up: BVE mechanism isolation

This follow-up uses two named instances, each five further polarity-preserving renamed copies, each arm limited to 200,000 conflicts and then separately to 2,000,000 conflicts, with a 118 s solver limit and 120 s harness wall safety limit. All arms run sequentially, one solver at a time, unlocked. SAT answers are independently model checked by `sat-bench`; UNSAT claims are explicitly unchecked. Conflicts are deterministic until a wall cap; wall times on the shared machine are not performance evidence.

The source changes on this branch are **research instrumentation and scratch interventions, not a proposal for production**. The instrumented solver with `SAT_BVE_RESEARCH` unset was compared against `/tmp/review-bins/sat-solver-elim-ea408f1`, both at exactly 50,000 conflicts:

| copy | decisions | propagations | ticks | replacement probes | BVE ticks | work ticks |
|---|---:|---:|---:|---:|---:|---:|
| `303480ca-s1` both binaries | 803021 | 2204640 | 26994877 | 30390422 | 56323404 | 267354590 |
| `8b31606e-s1` both binaries | 73349 | 3608368 | 46634989 | 325531743 | 12062094 | 577661928 |

This demonstrates identical recorded behavior on those two copies at that horizon, not a proof of equivalence on all inputs. Instrumented binary SHA-256 `3a8ac0e839e42d65875216fd052cb57f5ff607cad1064d6b09f34e0a2e2d3946`; instrumented reference `/tmp/ElimParity/kissat-src/build/kissat` SHA-256 `9dd98d49c499883347b6b67c5da0e5605ea8301200ba29a1f10713b6b4e565d1`. The reference source is the pinned 4.0.4 copy with [this research-only patch](2026-11-24-ElimParity-kissat.patch), built using `./configure -s && make -j4`.
At the 200,000-conflict horizon the instrumented Kissat reproduces the original pinned reference's exact conflict and eliminated-variable totals on all five circuit copies (three solve early), as recorded in the preceding horizon section. This is a further limited neutrality check, not a general equivalence proof.

For the four mutually exclusive single interventions, set `SAT_BVE_RESEARCH` to:

* `skip`: remove the 2×setup early return but keep the original budget and all other checks; this does not promise actual candidate work if setup already exhausts the budget.
* `pairs`: use `0.1 * max(search ticks since last pass, 10,000,000)` as a count of attempted resolution pairs, check it between candidate attempts, and do not charge setup, literal, duplicate or commit work to this limit. We still poll interrupts and measure original work. This changes the first-pass policy too; our search-tick definition, queues, gate handling, and other mechanics remain ours, so it is not a full Kissat port.
* `schedule`: use Kissat's initial 500 and `500*n*log10(n+9)^2` subsequent conflict deltas, each scaled by `25+4.5*(log10(C+10)-5)^2`, where C is current binary-plus-irredundant clause count. Ours still initiates at restart callbacks, retains its initial root pass, and lacks Kissat's changed-variable/reduction gates; this tests the numerical schedule, not exact reference scheduling.
* `bound`: grow the bound `0,1,2,4,8,16` on each completed *call*, including queue-incomplete calls, matching the reference's observed 4.0.4 behavior described in the correction above. A due call that returns before constructing its queue remains skipped and does not advance. This changes only the growth sequence, not our candidate ordering or queue.

Our `bve_trace` lines report actual conflict and due threshold, skip reason, offered/used budget, setup, active variable estimate, initial queue size, candidates tried and eliminated, bound, queue completion, committed resolvents and attempted pairs. Used ticks exclude the post-loop learnt-clause scan; total `eliminate_ticks` includes it. The pre-call active estimate includes unassigned non-eliminated variables, not just variables present in irredundant clauses. The reference trace is one row per *internal round*, reports the invocation-wide resolution budget and used amount plus round-specific use, candidate and active counts, and committed nonunit resolvents plus separately generated units. The budget units and active counts are not identical between implementations. `complete=1` in the reference trace means its internal queue and forward-subsumption were complete at that point, not the erroneous later bound-update completion flag.

### Per-round 200,000-conflict comparison

This table pairs rows by display order only: these are not matched points of search. `—` means one solver has fewer invocations/internal rounds. On an early-return skip `bound=NA` because the solver never computed a bound; the TSV's `prospective_bound` is derived from the last executed call (default: increment by one to 16; `bound` arm: double to 16). A reference budget and its `used` are *invocation cumulative* and may repeat across inner rounds. Full machine-readable rows for all six arms, including skipped calls, reason, setup, ticks and pairs, are [here](2026-11-24-ElimParity-follow-rounds.tsv); [horizon totals](2026-11-24-ElimParity-follow-horizon.tsv) and [model-checking records](2026-11-24-ElimParity-follow-horizon.jsonl) retain statuses and copy hashes.

| copy / index | ours: conflict / due / skip / budget / used / active / scheduled / tried / eliminated / bound / complete / resolvents | Kissat: conflict / due / inner round / budget / used / active / scheduled / tried / eliminated / bound / complete / resolvents+units |
|---|---|---|
| 303480ca-s1 / 1 | 0 / 0 / none / 56323400 / 56323404 / 2768 / 2753 / 298 / 283 / 0 / 0 / 21790 | 12575 / 12574 / 1 / 1000000 / 1004336 / 2589 / 2589 / 111 / 108 / 0 / 0 / 10906+0 |
| 303480ca-s1 / 2 | 10001 / 10000 / setup / 36817 / 0 / 2446 / 0 / 0 / 0 / NA / 0 / 0 | 25109 / 25108 / 1 / 1000000 / 1005234 / 2482 / 2482 / 193 / 167 / 1 / 0 / 12167+0 |
| 303480ca-s1 / 3 | 30005 / 30001 / setup / 159898 / 0 / 2425 / 0 / 0 / 0 / NA / 0 / 0 | 52226 / 52221 / 1 / 1000000 / 1004550 / 2270 / 2269 / 431 / 259 / 2 / 0 / 14162+0 |
| 303480ca-s1 / 4 | 50130 / 50005 / setup / 417214 / 0 / 2423 / 0 / 0 / 0 / NA / 0 / 0 | 95950 / 95950 / 1 / 1960919 / 1960945 / 1863 / 1863 / 1825 / 470 / 4 / 0 / 23071+0 |
| 303480ca-s1 / 5 | 70162 / 70130 / setup / 837993 / 0 / 2419 / 0 / 0 / 0 / NA / 0 / 0 | 160970 / 160969 / 1 / 10901648 / 99883 / 1313 / 1312 / 1336 / 46 / 8 / 0 / 600+0 |
| 303480ca-s1 / 6 | 91009 / 90162 / setup / 1368220 / 0 / 2417 / 0 / 0 / 0 / NA / 0 / 0 | 160970 / 160969 / 2 / 10901648 / 169796 / 1266 / 901 / 918 / 6 / 8 / 0 / 133+0 |
| 303480ca-s1 / 7 | 112059 / 111009 / setup / 1998144 / 0 / 2417 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s1 / 8 | 132059 / 132059 / setup / 3834527 / 0 / 2398 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s1 / 9 | 152404 / 152059 / setup / 4854559 / 0 / 2398 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s1 / 10 | 180006 / 172404 / none / 6364652 / 6364652 / 2395 / 2365 / 106 / 90 / 1 / 0 / 2498 | — |
| 303480ca-s2 / 1 | 0 / 0 / none / 56381140 / 56381140 / 2769 / 2753 / 291 / 275 / 0 / 0 / 21672 | 12575 / 12575 / 1 / 1000000 / 1006351 / 2589 / 2589 / 124 / 116 / 0 / 0 / 10537+0 |
| 303480ca-s2 / 2 | 10000 / 10000 / setup / 36515 / 0 / 2422 / 0 / 0 / 0 / NA / 0 / 0 | 25111 / 25108 / 1 / 1000000 / 1003874 / 2470 / 2470 / 182 / 171 / 1 / 0 / 14018+0 |
| 303480ca-s2 / 3 | 30002 / 30000 / setup / 148687 / 0 / 2419 / 0 / 0 / 0 / NA / 0 / 0 | 52223 / 52223 / 1 / 1000000 / 1005410 / 2269 / 2268 / 420 / 293 / 2 / 0 / 14313+0 |
| 303480ca-s2 / 4 | 50128 / 50002 / setup / 363295 / 0 / 2416 / 0 / 0 / 0 / NA / 0 / 0 | 95960 / 95957 / 1 / 2053283 / 1854703 / 1821 / 1821 / 1973 / 456 / 4 / 0 / 20601+2 |
| 303480ca-s2 / 5 | 70128 / 70128 / setup / 852506 / 0 / 2287 / 0 / 0 / 0 / NA / 0 / 0 | 95960 / 95957 / 2 / 2053283 / 2053292 / 1345 / 1344 / 709 / 4 / 4 / 0 / 101+0 |
| 303480ca-s2 / 6 | 91009 / 90128 / setup / 1341331 / 0 / 2281 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s2 / 7 | 111011 / 111009 / setup / 2189242 / 0 / 2270 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s2 / 8 | 131484 / 131011 / setup / 3318238 / 0 / 2137 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s2 / 9 | 152446 / 151484 / setup / 4319731 / 0 / 2107 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s2 / 10 | 179205 / 172446 / setup / 5349507 / 0 / 2090 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s3 / 1 | 0 / 0 / none / 56398860 / 56398872 / 2770 / 2754 / 285 / 269 / 0 / 0 / 21314 | 12574 / 12573 / 1 / 1000000 / 1001915 / 2583 / 2583 / 104 / 103 / 0 / 0 / 10181+0 |
| 303480ca-s3 / 2 | 10001 / 10000 / setup / 38592 / 0 / 2432 / 0 / 0 / 0 / NA / 0 / 0 | 25109 / 25107 / 1 / 1000000 / 1001080 / 2476 / 2476 / 208 / 191 / 1 / 0 / 13937+0 |
| 303480ca-s3 / 3 | 30001 / 30001 / setup / 203490 / 0 / 2395 / 0 / 0 / 0 / NA / 0 / 0 | 52219 / 52219 / 1 / 1140839 / 1141778 / 2244 / 2243 / 506 / 269 / 2 / 0 / 14175+0 |
| 303480ca-s3 / 4 | 50126 / 50001 / setup / 494716 / 0 / 2370 / 0 / 0 / 0 / NA / 0 / 0 | 95947 / 95944 / 1 / 1517266 / 1517302 / 1847 / 1847 / 928 / 304 / 4 / 0 / 16356+2 |
| 303480ca-s3 / 5 | 70241 / 70126 / setup / 838228 / 0 / 2172 / 0 / 0 / 0 / NA / 0 / 0 | 159880 / 159879 / 1 / 7327512 / 224294 / 1462 / 1462 / 1536 / 174 / 8 / 0 / 4167+0 |
| 303480ca-s3 / 6 | 91007 / 90241 / setup / 1355179 / 0 / 2157 / 0 / 0 / 0 / NA / 0 / 0 | 159880 / 159879 / 2 / 7327512 / 323600 / 1288 / 1117 / 1156 / 7 / 8 / 0 / 194+0 |
| 303480ca-s3 / 7 | 112051 / 111007 / setup / 1972065 / 0 / 2156 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s3 / 8 | 132054 / 132051 / setup / 2749169 / 0 / 2155 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s3 / 9 | 152054 / 152054 / setup / 4346583 / 0 / 2155 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s3 / 10 | 179202 / 172054 / setup / 5756416 / 0 / 2152 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s4 / 1 | 0 / 0 / none / 56261680 / 56261688 / 2767 / 2753 / 291 / 275 / 0 / 0 / 21608 | 12580 / 12575 / 1 / 1000000 / 1002869 / 2587 / 2587 / 179 / 155 / 0 / 0 / 12445+0 |
| 303480ca-s4 / 2 | 10001 / 10000 / setup / 37490 / 0 / 2453 / 0 / 0 / 0 / NA / 0 / 0 | 25113 / 25112 / 1 / 1000000 / 1001688 / 2432 / 2432 / 239 / 189 / 1 / 0 / 13019+0 |
| 303480ca-s4 / 3 | 30005 / 30001 / setup / 253891 / 0 / 2438 / 0 / 0 / 0 / NA / 0 / 0 | 52224 / 52223 / 1 / 1000000 / 1004154 / 2211 / 2211 / 300 / 166 / 2 / 0 / 10913+0 |
| 303480ca-s4 / 4 | 50005 / 50005 / setup / 665121 / 0 / 2408 / 0 / 0 / 0 / NA / 0 / 0 | 95940 / 95937 / 1 / 2753780 / 2003301 / 1983 / 1983 / 2037 / 491 / 4 / 0 / 24540+0 |
| 303480ca-s4 / 5 | 72011 / 70005 / setup / 1724119 / 0 / 2404 / 0 / 0 / 0 / NA / 0 / 0 | 95940 / 95937 / 2 / 2753780 / 2314933 / 1491 / 1487 / 1498 / 8 / 4 / 0 / 154+0 |
| 303480ca-s4 / 6 | 92013 / 92011 / setup / 2977920 / 0 / 2404 / 0 / 0 / 0 / NA / 0 / 0 | 161151 / 161149 / 1 / 9508135 / 94689 / 1311 / 1311 / 1336 / 36 / 8 / 0 / 542+0 |
| 303480ca-s4 / 7 | 114108 / 112013 / setup / 4660131 / 0 / 2404 / 0 / 0 / 0 / NA / 0 / 0 | 161151 / 161149 / 2 / 9508135 / 151970 / 1275 / 779 / 788 / 3 / 8 / 0 / 68+0 |
| 303480ca-s4 / 8 | 135086 / 134108 / setup / 5653000 / 0 / 2404 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s4 / 9 | 156012 / 155086 / none / 6700409 / 6700414 / 2394 / 2359 / 112 / 98 / 1 / 0 / 2828 | — |
| 303480ca-s4 / 10 | 190021 / 186012 / setup / 1573140 / 0 / 2285 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s5 / 1 | 0 / 0 / none / 56354340 / 56354343 / 2769 / 2753 / 287 / 272 / 0 / 0 / 21538 | 12581 / 12577 / 1 / 1000000 / 1007168 / 2583 / 2583 / 134 / 123 / 0 / 0 / 10512+0 |
| 303480ca-s5 / 2 | 10000 / 10000 / setup / 37533 / 0 / 2437 / 0 / 0 / 0 / NA / 0 / 0 | 25116 / 25113 / 1 / 1000000 / 1003807 / 2454 / 2454 / 200 / 185 / 1 / 0 / 13731+0 |
| 303480ca-s5 / 3 | 30003 / 30000 / setup / 240701 / 0 / 2412 / 0 / 0 / 0 / NA / 0 / 0 | 52225 / 52224 / 1 / 1000000 / 1006944 / 2241 / 2241 / 342 / 249 / 2 / 0 / 13564+0 |
| 303480ca-s5 / 4 | 50125 / 50003 / setup / 480023 / 0 / 2399 / 0 / 0 / 0 / NA / 0 / 0 | 95959 / 95959 / 1 / 3314859 / 2066955 / 1919 / 1919 / 1954 / 445 / 4 / 0 / 26964+0 |
| 303480ca-s5 / 5 | 70128 / 70125 / setup / 750306 / 0 / 2152 / 0 / 0 / 0 / NA / 0 / 0 | 95959 / 95959 / 2 / 3314859 / 2348462 / 1473 / 1467 / 1492 / 5 / 4 / 0 / 95+0 |
| 303480ca-s5 / 6 | 91006 / 90128 / setup / 1148449 / 0 / 2133 / 0 / 0 / 0 / NA / 0 / 0 | 161331 / 161331 / 1 / 9484594 / 104418 / 1298 / 1298 / 1336 / 39 / 8 / 0 / 565+0 |
| 303480ca-s5 / 7 | 118196 / 111006 / setup / 1906986 / 0 / 2122 / 0 / 0 / 0 / NA / 0 / 0 | 161331 / 161331 / 2 / 9484594 / 170902 / 1259 / 785 / 792 / 4 / 8 / 0 / 105+0 |
| 303480ca-s5 / 8 | 138197 / 138196 / setup / 3166809 / 0 / 2111 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 303480ca-s5 / 9 | 162151 / 158197 / none / 4658676 / 2687663 / 2101 / 2051 / 6 / 6 / 1 / 0 / 1 | — |
| 303480ca-s5 / 10 | 198199 / 192151 / setup / 1761421 / 0 / 2093 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 8b31606e-s1 / 1 | 0 / 0 / none / 12062080 / 12062094 / 942 / 942 / 763 / 0 / 0 / 0 / 0 | 14164 / 14163 / 1 / 2748376 / 291599 / 963 / 963 / 963 / 2 / 0 / 0 / 8+0 |
| 8b31606e-s1 / 2 | 10000 / 10000 / setup / 168435 / 0 / 942 / 0 / 0 / 0 / NA / 0 / 0 | 14164 / 14163 / 2 / 2748376 / 511645 / 961 / 231 / 231 / 0 / 0 / 0 / 0+0 |
| 8b31606e-s1 / 3 | 30006 / 30000 / setup / 491246 / 0 / 942 / 0 / 0 / 0 / NA / 0 / 0 | 28373 / 28373 / 1 / 2335281 / 290206 / 961 / 961 / 1068 / 210 / 1 / 0 / 1260+0 |
| 8b31606e-s1 / 4 | 52937 / 50006 / setup / 813319 / 0 / 942 / 0 / 0 / 0 / NA / 0 / 0 | 28373 / 28373 / 2 / 2335281 / 550704 / 751 / 286 / 286 / 0 / 1 / 0 / 0+0 |
| 8b31606e-s1 / 5 | 76107 / 72937 / setup / 1155353 / 0 / 942 / 0 / 0 / 0 / NA / 0 / 0 | 59230 / 59228 / 1 / 4426031 / 258475 / 752 / 752 / 784 / 94 / 2 / 0 / 752+0 |
| 8b31606e-s1 / 6 | 103308 / 96107 / setup / 1606023 / 0 / 942 / 0 / 0 / 0 / NA / 0 / 0 | 59230 / 59228 / 2 / 4426031 / 496246 / 658 / 292 / 292 / 0 / 2 / 0 / 0+0 |
| 8b31606e-s1 / 7 | 124115 / 123308 / setup / 1976938 / 0 / 942 / 0 / 0 / 0 / NA / 0 / 0 | 109238 / 109237 / 1 / 7183528 / 217959 / 659 / 659 / 715 / 118 / 4 / 0 / 1290+0 |
| 8b31606e-s1 / 8 | 144268 / 144115 / none / 2317546 / 2317546 / 942 / 942 / 650 / 190 / 1 / 0 / 1140 | 109238 / 109237 / 2 / 7183528 / 417050 / 541 / 286 / 286 / 0 / 4 / 0 / 0+0 |
| 8b31606e-s1 / 9 | 175316 / 174268 / setup / 394007 / 0 / 752 / 0 / 0 / 0 / NA / 0 / 0 | 180815 / 180815 / 1 / 10159501 / 193834 / 541 / 541 / 582 / 114 / 8 / 0 / 1882+0 |
| 8b31606e-s1 / 10 | — | 180815 / 180815 / 2 / 10159501 / 374986 / 427 / 294 / 294 / 0 / 8 / 0 / 0+0 |
| 8b31606e-s2 / 1 | 0 / 0 / none / 12078240 / 12078263 / 933 / 933 / 752 / 3 / 0 / 0 / 12 | 14157 / 14157 / 1 / 2723609 / 285939 / 950 / 950 / 950 / 1 / 0 / 0 / 4+0 |
| 8b31606e-s2 / 2 | 10002 / 10000 / setup / 159954 / 0 / 930 / 0 / 0 / 0 / NA / 0 / 0 | 14157 / 14157 / 2 / 2723609 / 504329 / 949 / 231 / 231 / 0 / 0 / 0 / 0+0 |
| 8b31606e-s2 / 3 | 30005 / 30002 / setup / 487358 / 0 / 930 / 0 / 0 / 0 / NA / 0 / 0 | 28391 / 28391 / 1 / 2346635 / 283263 / 949 / 949 / 1046 / 204 / 1 / 0 / 1224+0 |
| 8b31606e-s2 / 4 | 50316 / 50005 / setup / 766481 / 0 / 930 / 0 / 0 / 0 / NA / 0 / 0 | 28391 / 28391 / 2 / 2346635 / 530861 / 745 / 273 / 273 / 0 / 1 / 0 / 0+0 |
| 8b31606e-s2 / 5 | 72006 / 70316 / setup / 1075106 / 0 / 930 / 0 / 0 / 0 / NA / 0 / 0 | 59259 / 59258 / 1 / 4479445 / 255778 / 746 / 746 / 784 / 94 / 2 / 0 / 752+0 |
| 8b31606e-s2 / 6 | 95112 / 92006 / setup / 1457273 / 0 / 930 / 0 / 0 / 0 / NA / 0 / 0 | 59259 / 59258 / 2 / 4479445 / 487201 / 652 / 288 / 288 / 0 / 2 / 0 / 0+0 |
| 8b31606e-s2 / 7 | 116154 / 115112 / setup / 1803747 / 0 / 930 / 0 / 0 / 0 / NA / 0 / 0 | 109304 / 109303 / 1 / 7771095 / 226250 / 652 / 652 / 695 / 112 / 4 / 0 / 1225+0 |
| 8b31606e-s2 / 8 | 136630 / 136154 / none / 2165178 / 2165178 / 930 / 930 / 634 / 177 / 1 / 0 / 1062 | 109304 / 109303 / 2 / 7771095 / 433073 / 540 / 287 / 287 / 0 / 4 / 0 / 0+0 |
| 8b31606e-s2 / 9 | 166998 / 166630 / setup / 408096 / 0 / 753 / 0 / 0 / 0 / NA / 0 / 0 | 180661 / 180659 / 1 / 10941153 / 198207 / 540 / 540 / 583 / 115 / 8 / 0 / 1895+0 |
| 8b31606e-s2 / 10 | 197468 / 196998 / setup / 801560 / 0 / 753 / 0 / 0 / 0 / NA / 0 / 0 | 180661 / 180659 / 2 / 10941153 / 382348 / 425 / 294 / 294 / 0 / 8 / 0 / 0+0 |
| 8b31606e-s3 / 1 | 0 / 0 / none / 12069880 / 12069920 / 928 / 928 / 752 / 0 / 0 / 0 / 0 | 14162 / 14162 / 1 / 2824409 / 283519 / 975 / 975 / 977 / 3 / 0 / 0 / 12+0 |
| 8b31606e-s3 / 2 | 10000 / 10000 / setup / 163076 / 0 / 928 / 0 / 0 / 0 / NA / 0 / 0 | 14162 / 14162 / 2 / 2824409 / 487127 / 972 / 218 / 218 / 0 / 0 / 0 / 0+0 |
| 8b31606e-s3 / 3 | 30007 / 30000 / setup / 470360 / 0 / 928 / 0 / 0 / 0 / NA / 0 / 0 | 28414 / 28414 / 1 / 2300173 / 282034 / 972 / 972 / 1078 / 220 / 1 / 0 / 1320+0 |
| 8b31606e-s3 / 4 | 51678 / 50007 / setup / 764100 / 0 / 928 / 0 / 0 / 0 / NA / 0 / 0 | 28414 / 28414 / 2 / 2300173 / 530943 / 752 / 281 / 281 / 0 / 1 / 0 / 0+0 |
| 8b31606e-s3 / 5 | 72013 / 71678 / setup / 1030136 / 0 / 928 / 0 / 0 / 0 / NA / 0 / 0 | 59347 / 59345 / 1 / 4274470 / 244476 / 755 / 755 / 807 / 88 / 2 / 0 / 704+0 |
| 8b31606e-s3 / 6 | 93059 / 92013 / setup / 1338252 / 0 / 928 / 0 / 0 / 0 / NA / 0 / 0 | 59347 / 59345 / 2 / 4274470 / 463138 / 667 / 285 / 285 / 0 / 2 / 0 / 0+0 |
| 8b31606e-s3 / 7 | 118208 / 113059 / setup / 1806612 / 0 / 928 / 0 / 0 / 0 / NA / 0 / 0 | 109626 / 109625 / 1 / 7014610 / 211854 / 667 / 667 / 707 / 132 / 4 / 0 / 1420+0 |
| 8b31606e-s3 / 8 | 140108 / 138208 / none / 2189182 / 2189193 / 928 / 928 / 635 / 177 / 1 / 0 / 1062 | 109626 / 109625 / 2 / 7014610 / 406866 / 535 / 289 / 289 / 0 / 4 / 0 / 0+0 |
| 8b31606e-s3 / 9 | 170325 / 170108 / setup / 409875 / 0 / 751 / 0 / 0 / 0 / NA / 0 / 0 | 181246 / 181246 / 1 / 10286818 / 183490 / 535 / 535 / 570 / 109 / 8 / 0 / 1813+0 |
| 8b31606e-s3 / 10 | — | 181246 / 181246 / 2 / 10286818 / 354511 / 426 / 294 / 294 / 0 / 8 / 0 / 0+0 |
| 8b31606e-s4 / 1 | 0 / 0 / none / 12091840 / 12091878 / 939 / 939 / 760 / 4 / 0 / 0 / 16 | 14166 / 14162 / 1 / 2644114 / 298745 / 972 / 972 / 972 / 1 / 0 / 0 / 4+0 |
| 8b31606e-s4 / 2 | 10002 / 10000 / setup / 173812 / 0 / 935 / 0 / 0 / 0 / NA / 0 / 0 | 14166 / 14162 / 2 / 2644114 / 511059 / 971 / 218 / 218 / 0 / 0 / 0 / 0+0 |
| 8b31606e-s4 / 3 | 30004 / 30002 / setup / 501869 / 0 / 935 / 0 / 0 / 0 / NA / 0 / 0 | 28355 / 28355 / 1 / 2275654 / 301775 / 971 / 971 / 1074 / 226 / 1 / 0 / 1356+0 |
| 8b31606e-s4 / 4 | 50592 / 50004 / setup / 782300 / 0 / 935 / 0 / 0 / 0 / NA / 0 / 0 | 28355 / 28355 / 2 / 2275654 / 569837 / 745 / 285 / 285 / 0 / 1 / 0 / 0+0 |
| 8b31606e-s4 / 5 | 71912 / 70592 / setup / 1058063 / 0 / 935 / 0 / 0 / 0 / NA / 0 / 0 | 59146 / 59146 / 1 / 5117762 / 250406 / 747 / 747 / 786 / 100 / 2 / 0 / 800+0 |
| 8b31606e-s4 / 6 | 93058 / 91912 / setup / 1391694 / 0 / 935 / 0 / 0 / 0 / NA / 0 / 0 | 59146 / 59146 / 2 / 5117762 / 479164 / 647 / 286 / 286 / 0 / 2 / 0 / 0+0 |
| 8b31606e-s4 / 7 | 118200 / 113058 / setup / 1814335 / 0 / 935 / 0 / 0 / 0 / NA / 0 / 0 | 109212 / 109212 / 1 / 8163317 / 225625 / 647 / 647 / 685 / 110 / 4 / 0 / 1191+0 |
| 8b31606e-s4 / 8 | 140107 / 138200 / none / 2216289 / 2216326 / 935 / 935 / 642 / 174 / 1 / 0 / 1044 | 109212 / 109212 / 2 / 8163317 / 430510 / 537 / 284 / 284 / 0 / 4 / 0 / 0+0 |
| 8b31606e-s4 / 9 | 170459 / 170107 / setup / 408797 / 0 / 761 / 0 / 0 / 0 / NA / 0 / 0 | 180587 / 180586 / 1 / 11619166 / 197361 / 537 / 537 / 578 / 110 / 8 / 0 / 1847+0 |
| 8b31606e-s4 / 10 | — | 180587 / 180586 / 2 / 11619166 / 380713 / 427 / 293 / 293 / 0 / 8 / 0 / 0+0 |
| 8b31606e-s5 / 1 | 0 / 0 / none / 12080400 / 12080400 / 936 / 936 / 755 / 1 / 0 / 0 / 4 | 14158 / 14158 / 1 / 2714385 / 286214 / 957 / 957 / 958 / 2 / 0 / 0 / 8+0 |
| 8b31606e-s5 / 2 | 10002 / 10000 / setup / 163211 / 0 / 935 / 0 / 0 / 0 / NA / 0 / 0 | 14158 / 14158 / 2 / 2714385 / 491631 / 955 / 220 / 220 / 0 / 0 / 0 / 0+0 |
| 8b31606e-s5 / 3 | 30005 / 30002 / setup / 488322 / 0 / 935 / 0 / 0 / 0 / NA / 0 / 0 | 28387 / 28387 / 1 / 2123352 / 280890 / 955 / 955 / 1037 / 207 / 1 / 0 / 1242+0 |
| 8b31606e-s5 / 4 | 52068 / 50005 / setup / 792701 / 0 / 935 / 0 / 0 / 0 / NA / 0 / 0 | 28387 / 28387 / 2 / 2123352 / 526932 / 748 / 276 / 276 / 0 / 1 / 0 / 0+0 |
| 8b31606e-s5 / 5 | 72252 / 72068 / setup / 1060360 / 0 / 935 / 0 / 0 / 0 / NA / 0 / 0 | 59296 / 59294 / 1 / 4451612 / 236782 / 749 / 749 / 773 / 92 / 2 / 0 / 734+0 |
| 8b31606e-s5 / 6 | 93072 / 92252 / setup / 1400966 / 0 / 935 / 0 / 0 / 0 / NA / 0 / 0 | 59296 / 59294 / 2 / 4451612 / 452699 / 657 / 287 / 287 / 0 / 2 / 0 / 0+0 |
| 8b31606e-s5 / 7 | 118200 / 113072 / setup / 1835425 / 0 / 935 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 8b31606e-s5 / 8 | 138632 / 138200 / setup / 2260292 / 0 / 935 / 0 / 0 / 0 / NA / 0 / 0 | — |
| 8b31606e-s5 / 9 | 159113 / 158632 / none / 2529745 / 2529745 / 935 / 935 / 645 / 181 / 1 / 0 / 1086 | — |
| 8b31606e-s5 / 10 | 189222 / 189113 / setup / 383685 / 0 / 754 / 0 / 0 / 0 / NA / 0 / 0 | — |

### Intervention counters at 200,000 conflicts

Each cell is eliminated variables (actual conflicts, with SAT marked when solved early). Do not compare the early-SAT totals as fixed-horizon measurements. All SAT models below were checked. The pair-budget arm increases elimination on four of five `303480ca` copies and all five argumentation copies; it falls on circuit seed 1. At default on the ten copies, 79 of 97 due/initial attempts are skipped for the 2×setup gate. In circuit seed 1, simply dropping that gate leads to four expensive queue constructions with **zero candidates tried**: setup already exceeds the unchanged budget. It also resets the since-last-pass search-tick reference and changes subsequent invocation spacing. Merely forcing calls is therefore not equivalent to giving elimination enough work budget.

The pair intervention's circuit seed-1 anomaly is informative: its first pass eliminates 113 and every later invocation stops immediately after producing a unit (between 2 and 7 attempted pairs), reaching only 127 by 200k; ours stops a pass on the first unit (`eliminate.rs`, original lines 313–316), whereas Kissat flushes and continues (`eliminate.c:490–495`). This is an additional mechanism not isolated by the requested four interventions. On other copies the pair-budget intervention reaches 1,045–1,081 eliminations by 200k. The schedule-only and bound-only interventions largely leave elimination counts at baseline at this horizon, because the setup gate usually prevents entering later calls. These are counter observations, not by themselves evidence of a solve-time win.

| copy | default | skip | pairs | schedule | bound | Kissat |
|---|---:|---:|---:|---:|---:|---:|
| 303480ca-s1 | 373 (200000) | 283 (200000) | 127 (200000) | 283 (200000) | 373 (200000) | 1056 (200003) |
| 303480ca-s2 | 275 (200000) | 275 (200000) | 1081 (200000) | 275 (200000) | 275 (200000) | 1040 (154071, SAT) |
| 303480ca-s3 | 269 (200000) | 278 (200000) | 1052 (200000) | 269 (200000) | 269 (200000) | 1048 (200001) |
| 303480ca-s4 | 373 (200000) | 275 (200000) | 1045 (200000) | 379 (200000) | 373 (200000) | 1048 (177295, SAT) |
| 303480ca-s5 | 278 (200000) | 272 (200000) | 1069 (200000) | 278 (200000) | 278 (200000) | 1050 (177305, SAT) |
| 8b31606e-s1 | 190 (200000) | 0 (200000) | 441 (198224, SAT) | 190 (200000) | 190 (200000) | 538 (200001) |
| 8b31606e-s2 | 180 (200000) | 3 (200000) | 433 (200000) | 180 (200000) | 180 (200000) | 526 (200001) |
| 8b31606e-s3 | 177 (200000) | 0 (133928, SAT) | 429 (200000) | 177 (200000) | 177 (200000) | 552 (200000) |
| 8b31606e-s4 | 178 (200000) | 4 (200000) | 350 (94143, SAT) | 178 (200000) | 178 (200000) | 547 (200001) |
| 8b31606e-s5 | 182 (200000) | 1 (200000) | 390 (136050, SAT) | 182 (200000) | 182 (200000) | 301 (81570, SAT) |
### Conflicts to solve, cap 2,000,000

Cells are `verdict/conflicts`; `sat_verified` means the exact renamed input's model passed the harness. `unknown` is censored at 2M or the internal 118 s wall limit and is not a solution. The default column reuses the model-checked baseline from the earlier prize run (same pinned baseline, and the research binary was shown neutral on two copies above); other columns are the four new research arms. The [raw records](2026-11-24-ElimParity-follow-solve.jsonl) and [extracted totals](2026-11-24-ElimParity-follow-solve.tsv) preserve all 40 runs.

| copy | default | skip | pairs | schedule | bound |
|---|---:|---:|---:|---:|---:|
| 303480ca-s1 | sat_verified/754368 | sat_verified/727887 | sat_verified/396897 | sat_verified/1063622 | sat_verified/774554 |
| 303480ca-s2 | unknown/1205009 | sat_verified/1161593 | sat_verified/336839 | unknown/1230204 | unknown/1160659 |
| 303480ca-s3 | sat_verified/951195 | sat_verified/769799 | sat_verified/235739 | sat_verified/866874 | sat_verified/980534 |
| 303480ca-s4 | sat_verified/879576 | sat_verified/1078575 | sat_verified/303403 | sat_verified/924514 | sat_verified/836859 |
| 303480ca-s5 | sat_verified/1133352 | sat_verified/983746 | sat_verified/357648 | unknown/1128081 | sat_verified/1043092 |
| 8b31606e-s1 | sat_verified/1218773 | sat_verified/657311 | sat_verified/198224 | sat_verified/214192 | sat_verified/1550021 |
| 8b31606e-s2 | sat_verified/247565 | sat_verified/1217987 | sat_verified/512969 | sat_verified/1524548 | sat_verified/247565 |
| 8b31606e-s3 | sat_verified/1255196 | sat_verified/133928 | unknown/2000000 | sat_verified/679420 | sat_verified/1732474 |
| 8b31606e-s4 | sat_verified/1579991 | sat_verified/1082505 | sat_verified/94143 | sat_verified/920441 | sat_verified/968666 |
| 8b31606e-s5 | sat_verified/218551 | sat_verified/1634712 | sat_verified/136050 | unknown/2000000 | sat_verified/218551 |


**Circuit:** `pairs` solves all five, including seed 2 where default is wall-censored, and takes 0.248–0.526 times the conflicts of default on the four commonly solved copies (geometric mean 0.345). This corroborates a substantial instance-specific prize across five renamings, but not an equal-wall-time claim. `skip` also solves seed 2, but is slower in conflicts on seed 4 and wins or loses modestly on the other common solves. The schedule-only and bound-only arms are mixed and both wall-censor seed 2.

**Argumentation:** `pairs` improves three of five copies, worsens seed 2 (512,969 vs 247,565) and reaches 2M without solving seed 3 while default solves at 1,255,196; conditional common-solve geometric mean 0.334 excludes that censored loss. `skip` is strongly mixed (from 0.107× to 7.48× baseline conflicts); schedule is similarly mixed and does not solve seed 5 within 2M. `bound` is near baseline on aggregate with copy-dependent changes. More aggressive pair-based elimination is not a uniformly beneficial change across renamings.

**Ranked decision:** (1) investigate resolution-pair budgeting as the first parity mechanism, including the first-pass change and copy-dependent downside, and fix/instrument unit-triggered early exit as a separate hypothesis before any production implementation or default change; (2) do not remove the setup guard alone—forced passes can spend setup and try no candidates; (3) numerical schedule or geometric bound alone did not repair the setup-budget mismatch at 200k and show mixed solve outcomes, so they are lower priority. The reference's actual bound advancement is geometric per invocation even on budget exhaustion for the source-level reason above; it must not be described as confirmed completion-based behavior. (4) Gate-extraction parity remains a separate intervention; these results do not establish its value. Any future implementation needs proof/model-extension and incremental tests and the project's paired default-promotion gate.

### Exact reproduction of follow-up

From the research worktree, build `cargo build --release -p sat-cli --bin sat-solver`; make the reference research source by copying `tools/src/kissat` to `/tmp/ElimParity/kissat-src`, applying `2026-11-24-ElimParity-kissat.patch` with `patch -p1`, then `./configure -s && make -j4`. Copy creation and seeds are recorded in the earlier prize section. `F` denotes each of the ten `303480ca-s1..s5.cnf` and `8b31606e-s1..s5.cnf` files. For the horizon, run each arm with `CAP=200000`; for solve use `CAP=2000000`:

```sh
# The wrapper selects one arm at a time and pipes stdout through tee to its log:
SAT_BVE_RESEARCH=skip     target/release/sat-solver --conflicts "$CAP" --time-limit 118 "$F"
SAT_BVE_RESEARCH=pairs    target/release/sat-solver --conflicts "$CAP" --time-limit 118 "$F"
SAT_BVE_RESEARCH=schedule target/release/sat-solver --conflicts "$CAP" --time-limit 118 "$F"
SAT_BVE_RESEARCH=bound    target/release/sat-solver --conflicts "$CAP" --time-limit 118 "$F"
# Horizon comparison only:
env -u SAT_BVE_RESEARCH target/release/sat-solver --conflicts 200000 --time-limit 118 "$F"
/tmp/ElimParity/kissat-src/build/kissat --conflicts=200000 --time=118 -s "$F"
```

The actual `sat-bench run` template for each arm was `/tmp/ElimParity/follow-wrapper.sh horizon ARM {input}` or `... solve ARM {input}` with `--instances /tmp/ElimParity/follow-input --timeout 120 --jobs 1 --out /tmp/ElimParity/follow-{horizon,solve}.jsonl`. The wrapper runs the corresponding command above with `set -o pipefail`, tees stdout to `/tmp/ElimParity/follow-{horizon,solve}/COPY-ARM.log`, and returns `${PIPESTATUS[0]}`. Raw logs and wrappers are scratch; committed JSONL and TSV contain the checked outcomes and extracted trace information. `--proof-check` was not requested because these ten instances are SAT and every reported solve was model-checked. No builds, tests or benchmarks beyond those named above were run as verification.

## ElimPort: diagnosing the Kissat-budget port, 2026-11-24

**Hypothesis:** on `test-configuration` 65138afd copy 13, the port's excessive BVE and conflict count reflect a restriction or scheduling difference from Kissat, not simply effort. Compare port commit `fbdf642` (`--eliminate-kissat-budget`) with Kissat 4.0.4, then intervene one mechanism at a time. Measure 50,000-conflict per-round counters on this copy, random-circuits `303480ca` s13 and argumentation `8b31606e` s13; compare each solver at the same horizon, except any early solve or wall cap explicitly marked. Check five copies each of 65138afd and 303480ca at a fixed horizon and to solve, 2,000,000-conflict cap, with independently model-checked SAT and unchecked UNSAT marked. Copies s11–s14 are the existing suite renamings; s15 is a fresh polarity-preserving scramble of s11 using seed 15. The shared machine uses the queue for multiprocess jobs and one unlocked process otherwise. Single changes are scratch-only; production port remains owned by the director.

We will check reference forward-subsumption, gate extraction and inner-round ablations as well as source-level score, bound counting, clause-size and unit handling. Observing a difference in end-of-run counters alone is not a mechanism; any inference needs a matched-budget counter or targeted intervention. Stop when the three-instance round table and five-copy intervention comparisons are complete, or at the 90-minute time box.

**Amendment at 15:47, before the replacement panel:** equal-horizon replay refuted the motivating 65138afd-s13 over-elimination premise. Per director instruction, cancel the pending per-copy intervention jobs and stop searching for a missing restriction. Replace them with an equal-horizon (50k, 120k conflicts) three-way counter panel: pinned `fbdf642` default, the same binary with `--eliminate-kissat-budget`, and Kissat. The additional instances are K1 discordant copies from battleship and termination-analysis, selected below. Report five-copy solve conflicts as secondary only; execute those 30 cells in one queued job with `--jobs 13`. UNSAT answers remain explicitly unchecked absent proofs. The earlier table and negative ablations remain documented rather than discarded.

### Fixed-horizon round traces

Port binary `fbdf642` SHA-256 `55a84a4b7e5e78775780de26e6695623dd5ebd816afb33b46aafbfb0a1fc6beb`; research instrumented port SHA-256 `a098c071785d604df507e4b662bbbafd7176dc6e79f37aebf021e6577b86f87f`; research Kissat with statistics and trace SHA-256 `2d5ddd50662959f73bb97916b2aa066e26bda4639640b0e7743c69adc5286ec4`. On all three s13 instances the research port with interventions off exactly matched the pinned port at 50,000 conflicts in decisions, propagations, ticks, eliminated variables, resolvents and work ticks. The instrumented Kissat comes from `tools/src/kissat` with `--statistics` plus this note's reference trace patch and adds counts for gate-eliminated variables and forward-subsumed clauses.

Columns inside each cell are `conflicts / bound / pair budget / pair use / scheduled / tried / eliminated / resolvents / gate-eliminated / forward-subsumed`; Kissat counts use cumulative invocation budgets, and its inner rounds get separate rows. Adjacent cells align by row index, not search state. Dash denotes not applicable or no row. 65138afd uses **120,000 conflicts** (the original 50,000 table was extended after seeing little difference); 303480ca and 8b31606e use 50,000. All six runs reached those horizons with UNKNOWN. Full traces include timing/status and other fields in [the TSV](2026-11-24-ElimPort-rounds.tsv).

| instance / row | port | Kissat |
|---|---|---|
| 65138afd / 1 | 0/0/1000000/203098/12174/12174/1933/7732/-/- | 12910/0/3418669/158949/12180/12305/1942/7761/1930/0 |
| 65138afd / 2 | 10002/1/1000000/273554/10241/10241/968/8703/-/- | 12910/0/3418669/158949/0/0/0/0/0/0 |
| 65138afd / 3 | 40007/2/2971326/268347/9273/9273/0/0/-/- | 25890/1/2456521/205046/10238/10307/969/8704/965/0 |
| 65138afd / 4 | 82104/4/4410382/295862/9273/9273/27/246/-/- | 25890/1/2456521/205046/0/0/0/0/0/0 |
| 65138afd / 5 | — | 53979/2/5333981/198129/9269/9275/2/12/0/0 |
| 65138afd / 6 | — | 53979/2/5333981/198129/0/0/0/0/0/0 |
| 65138afd / 7 | — | 99221/4/8692673/217729/9232/9256/18/144/0/0 |
| 65138afd / 8 | — | 99221/4/8692673/217729/0/0/0/0/0/0 |
| 303480ca / 1 | 0/0/1000000/1006873/2753/133/119/8488/-/- | 12574/0/1000000/1004346/2584/115/106/10726/67/542 |
| 303480ca / 2 | 10001/1/1000000/1006860/2602/197/157/9417/-/- | 25109/1/1000000/1007107/2457/157/155/11830/56/1466 |
| 303480ca / 3 | 40003/2/1000000/1008929/2422/202/136/8905/-/- | — |
| 8b31606e / 1 | 0/0/1000000/289157/938/938/2/8/-/- | 14162/0/2752330/288178/954/954/1/4/0/0 |
| 8b31606e / 2 | 10000/1/1000000/292013/936/936/175/1050/-/- | 14162/0/2752330/504929/230/230/0/0/0/0 |
| 8b31606e / 3 | 40001/2/2232695/293744/761/761/111/888/-/- | 28398/1/2294552/290310/953/1047/213/1278/0/0 |
| 8b31606e / 4 | — | 28398/1/2294552/544350/281/281/0/0/0/0 |

At 120k on `65138afd-s13`, port/Kissat eliminate **2,928/2,931**, not 4,867/2,931: the latter comparison was between search endpoints at 298,624 and 154,780 conflicts. At 50k the counts are 2,901/2,911. This copy does not support a premise of excess port elimination at either matched horizon. Kissat attributes 1,930 of its first 1,942 and 965 of its next 969 eliminations to gates, but `--extract=0` yields 2,933 eliminated at 120,001 conflicts versus 2,931 default at 120,000; `--forward=0` yields 2,931 at 120,000, with zero forward-subsumed clauses in the default run. Thus neither reference extraction nor forward subsumption explains an alleged excess on this copy at this point. That ablation does not prove search outcomes or other copies are unaffected.

On the random-circuits copy, Kissat forward-subsumes 542 and 1,466 clauses in its first two inner rounds; reference extraction-off changes 50k eliminated from 261 to 225 and forward-off to 297. Argumentation shows zero gate and zero forward-subsumed in its first two invocations; the port's 288 versus Kissat's 214 at 50k is an actual matched-horizon difference. These are descriptive counters, not matched clause databases.
### Replacement panel: default versus port versus Kissat

Selected by the requested K1 criterion from `runs/screen-K1-2026-11-24-s1*.jsonl`: battleship `2dd79829405516b6add235e8fc4732b8` s11 has Kissat `sat_verified` while `kissat-ourelim` times out; termination-analysis `5ba5f821d8f8891b41a822c9e374dc45` s13 has Kissat `unsat_unchecked` while `kissat-ourelim` times out. The latter is an unchecked UNSAT claim, not a verified result. Test configuration is `65138afdf7eb054be5131f2b0de84369` s13. All are dev-race instances.

`default` and `port` are the same pinned `fbdf642` binary without and with `--eliminate-kissat-budget`. Kissat is the instrumented reference build described above. Each run was executed separately, `--conflicts 50000` or `120000` (`--conflicts=... -s` in Kissat), solver wall limit 110 s, harness 120 s, `sat-bench --jobs 1`, unlocked. Actual conflicts and verdicts are shown: UNKNOWN at the requested conflict cap is a matched observation except Kissat can overshoot by two conflicts. `unsat_unchecked` is not proof-verified and is **not** a 120k fixed-horizon observation. SAT models, if any, were independently checked. The 18 [raw records](2026-11-24-ElimPort-primary.jsonl) and [counter TSV](2026-11-24-ElimPort-primary.tsv) preserve copy SHA-256, counters and status.

The two cost units are **not cross-solver comparable**. For ours the table shows `100 × eliminate_ticks / work-ticks`, deterministic instrumented work, not CPU time. For Kissat it shows the built-in CPU-process-time profile percentage (`profile.c:26–28,48–67`), nested BVE work included; coarse hundredths-of-a-second and shared-machine contention make it descriptive rather than a wall-speed comparison. The TSV retains absolute tick numerators and denominators and Kissat CPU seconds. For ours, resolvents are the built-in committed count including units. For Kissat they are instrumented sums of connected BVE resolvents plus direct derived units across its internal rounds. BVE invocations are not Kissat's internal rounds (the latter are separately in the TSV).

| copy | limit | arm | verdict / conflicts | eliminated | resolvents added | BVE invocations | BVE work ticks / total % or Kissat CPU % |
|---|---:|---|---|---:|---:|---:|---:|
| 2dd79829405516b6add235e8fc4732b8 | 50000 | default | unknown/50000 | 0 | 0 | 1 | 0.116% ticks |
| 2dd79829405516b6add235e8fc4732b8 | 50000 | port | unknown/50000 | 78 | 468 | 3 | 0.890% ticks |
| 2dd79829405516b6add235e8fc4732b8 | 50000 | kissat | unknown/50002 | 77 | 462 | 2 | 1.53% CPU |
| 2dd79829405516b6add235e8fc4732b8 | 120000 | default | unknown/120000 | 0 | 0 | 1 | 0.044% ticks |
| 2dd79829405516b6add235e8fc4732b8 | 120000 | port | unknown/120000 | 156 | 1170 | 4 | 0.603% ticks |
| 2dd79829405516b6add235e8fc4732b8 | 120000 | kissat | unknown/120000 | 78 | 470 | 3 | 0.98% CPU |
| 5ba5f821d8f8891b41a822c9e374dc45 | 50000 | default | unknown/50000 | 1558 | 8364 | 1 | 0.626% ticks |
| 5ba5f821d8f8891b41a822c9e374dc45 | 50000 | port | unknown/50000 | 1812 | 10451 | 3 | 2.198% ticks |
| 5ba5f821d8f8891b41a822c9e374dc45 | 50000 | kissat | unknown/50000 | 1652 | 9105 | 2 | 6.11% CPU |
| 5ba5f821d8f8891b41a822c9e374dc45 | 120000 | default | unknown/120000 | 1796 | 10352 | 3 | 0.510% ticks |
| 5ba5f821d8f8891b41a822c9e374dc45 | 120000 | port | unknown/120000 | 1868 | 11300 | 4 | 0.985% ticks |
| 5ba5f821d8f8891b41a822c9e374dc45 | 120000 | kissat | unknown/120000 | 2030 | 14378 | 4 | 3.25% CPU |
| 65138afdf7eb054be5131f2b0de84369 | 50000 | default | unknown/50000 | 1933 | 7732 | 1 | 2.000% ticks |
| 65138afdf7eb054be5131f2b0de84369 | 50000 | port | unknown/50000 | 2901 | 16435 | 3 | 12.941% ticks |
| 65138afdf7eb054be5131f2b0de84369 | 50000 | kissat | unknown/50001 | 2911 | 16465 | 2 | 3.32% CPU |
| 65138afdf7eb054be5131f2b0de84369 | 120000 | default | unsat_unchecked/74330 | 2008 | 8322 | 2 | 1.522% ticks |
| 65138afdf7eb054be5131f2b0de84369 | 120000 | port | unknown/120000 | 2928 | 16681 | 4 | 7.776% ticks |
| 65138afdf7eb054be5131f2b0de84369 | 120000 | kissat | unknown/120000 | 2931 | 16621 | 4 | 2.97% CPU |


At 50k, port/Kissat eliminated 2,901/2,911 with 16,435/16,465 resolvents on test-configuration, and 78/77 with 468/462 on battleship: close for these counters despite different schedules and implementation. Termination differs more (1,812/1,652). At 120k, test-configuration port/Kissat remain close (2,928/2,931), but battleship port/Kissat are 156/78 and termination are 1,868/2,030. The port's and reference's equality is therefore **instance- and horizon-dependent**, not general full parity. In battleship the port enters its bound-4 round at conflict 88,009 and eliminates another 78; Kissat has only entered three invocations by 120k. This is an observable scheduling/bound-state difference, not proof it caused the K1 solve flip. The 120k default test-configuration answer came at 74,330 and is unchecked; do not treat its end counters as if measured at 120k.

Reference-trace neutrality was checked against pinned `tools/bin/kissat` at 50k on all three instances: actual conflicts, decisions, propagations, eliminated variables and attempted resolutions matched exactly. The original reference did not print the same `ticks` field in this build, so tick equality was not established. Port tracing was checked against pinned fbdf642 on three prior s13 instances at 50k as above; the replacement panel itself uses the pinned port directly, so no tracing instrumentation was needed for its counters.

Exact commands: construct the three symlinks under `/tmp/ElimPort/selected`, then `/tmp/review-bins/sat-bench-8c7d812 run` with six solver templates `/tmp/ElimPort/primary-wrapper.sh CAP ARM {input}`, `CAP` in `{50000,120000}`, `ARM` in `{default,port,kissat}`, `--instances /tmp/ElimPort/selected --timeout 120 --jobs 1`. The wrapper invokes the pinned solver with `--conflicts CAP --time-limit 110` and the port flag for `port`, or `/tmp/ElimPort/kissat-src/build/kissat --conflicts=CAP --time=110 -s` for `kissat`; it tees unchanged stdout and returns the solver exit status. Reference source was copied from `tools/src/kissat`, [patched](2026-11-24-ElimPort-kissat.patch), configured `--statistics -s`, and built `make -j4`. The port trace build was copied from `fbdf642` and [patched in scratch](2026-11-24-ElimPort-port.patch); that patch includes unused, unverified intervention switches prepared before the director canceled interventions and is **not a production change or a recommendation**.
### Five-copy premise replay at 120k

The fixed-horizon premise was also checked on five copies using pinned port versus research Kissat, one process at a time. [Extracted results](2026-11-24-ElimPort-five-copy.tsv) include all actual conflicts. Copies s11 and s13 reach 120k in both arms: port eliminates 2,928 on each, Kissat 2,931 on each (s11 overshoots by one conflict). The other three pairs are not matched: port claims `unsat_unchecked` on s12 at 66,307 and s14 at 71,869 conflicts; Kissat claims `unsat_unchecked` on s15 at 96,119. Do not infer 120k elimination counts for those early-exit arms or treat their UNSAT claims as evidence of correctness. This supports comparable elimination on two matched copies, not on all five.

The secondary five-copy solve comparison has been submitted as **one** priority-3 queue job `ElimParity-secondary`: `/tmp/ElimPort/secondary-job.sh` invokes `sat-bench run --jobs 13 --timeout 120` over all ten copy CNFs with pinned default, port and Kissat, each at 2,000,000 conflicts and internal 110 s wall limit. Pending as of 15:52 behind existing S5/S6/B2 jobs; no result is claimed here. It writes `/tmp/ElimPort/secondary.jsonl` and logs in `/tmp/ElimPort/secondary-logs/`; the harness checks every SAT model and labels UNSAT `unsat_unchecked`. Earlier pending per-copy research jobs were removed as requested.

**Decision:** The requested equal-horizon table is complete. The `65138afd-s13` excess-elimination premise was an unequal-horizon artifact; no missing restriction has been established. The port is near Kissat for two of the selected cases at 50k, but its battleship counter differs at 120k and termination varies across horizons, so this is evidence of partial counter parity, not general equality or a performance promotion. The broader S6 screen is the director's next step.
