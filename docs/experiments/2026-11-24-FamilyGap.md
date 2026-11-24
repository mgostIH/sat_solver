# Family conflict-gap mechanisms — 2026-11-24

## Plan

Hypothesis: one or more reference techniques explain the conflict gaps reported on renamed copy 1 of three selected development instances. Baseline: pinned `8c7d812` solver binaries and kissat 4.0.4. Measure five variable-renamed copies (seeds 1–5), two million conflicts per run. A gap is robust only when ours requires at least twice the reference's conflicts on four of five copies. On robust instances, ablate one reference feature at a time on copies 1–3, then, absent a decisive single feature, pairs among the five most impactful switches. A feature is decisive only if every ablated run requires at least as many conflicts as ours on that copy. Compare any decisive feature's counters and implementation against ours, including an intervention proposal. Record negative results and unresolved cases. SAT models must be checked; UNSAT without checked proof is labeled `unsat_unchecked`. One solver process at a time, no shared machine lock; conflicts rather than timing are the metric. Total budget: 2.5 hours.

## Setup

Worktree `FamilyGap` is based on `3f07b0bf1293c96c318ae1a6cbff58b41995e169`; the measured Rust binaries are the pinned `8c7d812` build. Hardware: Ryzen 9 9950X, Linux 7.3.4-300.fc45.x86_64. Runs were sequential, unlocked, one solver process at a time; other workers could be active. No wall-time comparison is claimed. Premise runs started at 11:21 and reference model checking finished at 11:23.

| Binary | SHA-256 |
|---|---|
| `/tmp/review-bins/sat-solver-8c7d812` | `fef59ed5ef82526feadd9b80af33dc040d3fa7b56eebb016a0109ae4d9a15272` |
| `/tmp/review-bins/sat-scramble-8c7d812` | `1d99c9a30385e326af2dd15660b7eb6dbe6ecca3b0b29c2732267e364075452c` |
| `/tmp/review-bins/sat-bench-8c7d812` | `6b2f0c3579d766c2add4d37c4533dd3fd8283ee890dadefdceb77846bd2d3e67` |
| `/home/dennis/Desktop/Coding/sat_solver/tools/bin/kissat` 4.0.4 | `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c` |

The IDs and compressed-file SHA-256 cache keys are from `benchmarks/sets/dev-race.tsv`; the `.cache/sat-bench/<key>.cnf` files are decompressed inputs, not files whose contents necessarily hash to the key.

| ID | Family | Cache key |
|---|---|---|
| `4c89e8704c4970eaa101e160cc0710dc` | fpga-routing | `5f3e976e475d2f6a1c6ba88323ea043988077c43e1b68f36709261a2eae2ee68` |
| `f4215829cd6dd9c735cf07f2c6355b04` | random-graph-xorsat | `157436708809defb3d8cb2e2c777371ddc94ec2086acb5bdecd5dc4daba951d5` |
| `9962b2bcc448d1dd5be737b32620a2b8` | parity-games | `2404e069a2c84903438f617a157b6d20ddb9ae167fb828993c590d4ad209a7e0` |

From the worktree, each copy was generated and our solver run as follows (`ID` is the first eight characters, `SHA` the table's cache key, and `N=1..5`):

```sh
/tmp/review-bins/sat-scramble-8c7d812 ".cache/sat-bench/$SHA.cnf" seed=$N > "/tmp/FamilyGap/$ID-$N.cnf"
/tmp/review-bins/sat-solver-8c7d812 -n --conflicts 2000000 "/tmp/FamilyGap/$ID-$N.cnf" \
  > "/tmp/FamilyGap/$ID-$N.ours.out" 2> "/tmp/FamilyGap/$ID-$N.ours.err"
```

For reference runs, `sat-bench` invokes the following capture wrapper, which tees the actual solver output and preserves kissat's exit code:

```sh
#!/usr/bin/env bash
out=$1
shift
/home/dennis/Desktop/Coding/sat_solver/tools/bin/kissat -s --conflicts=2000000 "$@" | tee "$out"
exit "${PIPESTATUS[0]}"
```

The wrapper was `/tmp/FamilyGap/kissat-capture.sh`, SHA-256 `86ddeed550ff8bfe4b97d9e5e06dbac4689dbbf1629a0c78af4f7762cc4ae2d2`. For each copy:

```sh
F="/tmp/FamilyGap/$ID-$N.cnf"
O="/tmp/FamilyGap/$ID-$N.kissat.out"
/tmp/review-bins/sat-bench-8c7d812 run \
  --solver "kissat=/tmp/FamilyGap/kissat-capture.sh $O {input}" \
  --instances "$F" --timeout 3600 --out /tmp/FamilyGap/checked.jsonl --tag baseline
```

The reference command actually executed is `kissat -s --conflicts=2000000 FILE`; the harness independently checks its SAT model against that copy. [Checked JSONL](2026-11-24-FamilyGap-checked.jsonl) contains the per-copy SHA-256 and all 15 `sat_verified` verdicts. Our CLI checks its own SAT model, even with `-n`; all 15 runs exited 10 and reported SAT. There were no UNSAT claims, conflict-limit hits, or harness timeouts. Counts below are from `c conflicts` in our stdout and `c conflicts:` in kissat's stdout. Full outputs and generated copies are under `/tmp/FamilyGap/`.

An initial attempt to invoke `tools/bin/kissat` relative to this worktree failed because that path is not populated there; those failed invocations are not data. The model-checked runs above use the absolute main-checkout binary.

## Five-copy premise

Each cell is `ours / kissat` conflicts; bold means ours is at least twice kissat, the prespecified criterion.

| Instance | Seed 1 | Seed 2 | Seed 3 | Seed 4 | Seed 5 | ≥2× copies |
|---|---:|---:|---:|---:|---:|---:|
| fpga-routing `4c89e870` | **184,137 / 28,434** | 25,107 / 61,010 | 58,695 / 122,090 | 57,198 / 42,968 | 64,862 / 62,530 | 1/5 |
| random-graph-xorsat `f4215829` | **252,889 / 101,996** | 124,303 / 535,450 | 169,732 / 299,849 | 408,699 / 266,299 | 353,908 / 262,133 | 1/5 |
| parity-games `9962b2bc` | **33,060 / 15,655** | 82,923 / 187,119 | **89,995 / 18,289** | 33,084 / 19,508 | 185,731 / 411,733 | 2/5 |

## Decision and limits

Drop all three under the fixed four-of-five rule. The original copy-1 observations reproduce, but neither the fpga-routing nor the xorsat gap reaches 2× on any other copy; parity-games does so on only one other copy. These are instance-and-seed results, not a claim about every instance of these families, equal runtime, or a measure of average family performance.

No instance qualifies for the conditional ablation stage. Accordingly there is no switch or switch-pair table, no identified mechanism, no counter/code comparison, and no justified confirming intervention in ours. This is a negative premise result, not evidence that the solvers have no important implementation differences. The 2.5-hour budget was an upper bound; continuing reference ablations on these dropped instances would violate the specified selection rule. No solver code was changed.

## Second round: six frontier instances

**Plan, fixed before results.** Screen the six named development instances on five renamed copies (seeds 1–5), baseline binaries above, 2,000,000 conflicts and 120 seconds per run. A copy whose solve is censored is reported with its observed conflict count, and the requested operational rule treats censoring as above the conflict cap. An instance qualifies if ours is at least twice kissat's conflicts on four copies; distinguish this operational rule from what the observed lower bounds alone prove. For each qualifying instance ablate one reference switch at a time on copies 1–3; a decisive switch raises reference conflicts to at least ours on all three copies. If none is decisive, test the pairs among the five most impactful switches. For any decisive switch compare corresponding counters and ours on/off, inspect both implementations, and propose a confirming intervention. Where elimination is implicated also test `/tmp/review-bins/sat-solver-elim-ea408f1 --eliminate-effort 100`. One solver at a time; no lock; two-hour total time box. SAT models checked; UNSAT remains `unsat_unchecked` without a checked proof.

### Premise setup and results

Reference SAT models are checked by `sat-bench`; UNSAT is `unsat_unchecked`. Our SAT models are checked by the solver. Censored runs print `UNKNOWN`; conflict counts in those cells are observed lower bounds, not hypothetical solved counts. With `C` denoting a conflict-capped run, the requested convention ranks it above 2,000,000, but this does **not** prove that its true solve conflict count is twice another count above 1,000,000. Such cases are separately identified rather than falsely called proven.

Input cache keys (manifest column 2, compressed SHA-256):

| ID | Family | Cache key |
|---|---|---|
| `0c9da400944b002f90fd385d4fdab385` | subsumptiontest | `4b6bc8b33e5508719a545f042c6b202a914c9aa937e8d22df16bf01e4a43ca76` |
| `74931e82fd208ed949fa44bccd80df6b` | subsumptiontest | `0646652c84226b2d00338353ea1fcef10f0c55ce4b6a87319f0e81671d4f2166` |
| `efc0a77b8cddd9041d3073a5c83298f0` | termination-analysis | `642ffb34a1d7643fac02dfc6e72a57ccfc7aa60ca1b56e59dbe3e5b6b1dc8995` |
| `ab0853dbdacc81a2f06a5906b5f48bab` | edge-matching | `b3a126c27b5c9ed217c874332e2174f0bcc6623be7e085b74e21fb7dff45d0e5` |
| `bc71c439e136607aadbbac91cc34d378` | cellular-automata | `50e049204717153f3f9408132cf07e5f94bff3ab0a2c5eb1a4370ebe1cd17875` |
| `b09585f2346c207e9e14a3daf0de46cf` | register-allocation | `a27367ed4a2db62de3fce5ed42ca73c1311a81c9b7f91e1e60d40ee2c077995b` |

Each `ID` below is the first eight characters of the ID above, `SHA` the corresponding cache key and `N=1..5`:

```sh
F="/tmp/FamilyGap/round2/$ID-$N.cnf"
/tmp/review-bins/sat-scramble-8c7d812 ".cache/sat-bench/$SHA.cnf" seed=$N > "$F"
/tmp/review-bins/sat-solver-8c7d812 -n --conflicts 2000000 --time-limit 120 "$F" \
  > "/tmp/FamilyGap/round2/$ID-$N.ours.out" 2> "/tmp/FamilyGap/round2/$ID-$N.ours.err"
/tmp/review-bins/sat-bench-8c7d812 run \
  --solver "kissat=/tmp/FamilyGap/kissat-capture2.sh /tmp/FamilyGap/round2/$ID-$N.kissat.out {input}" \
  --instances "$F" --timeout 140 --out /tmp/FamilyGap/round2/checked.jsonl --tag premise
```

The capture wrapper is the first-round wrapper above but invokes `kissat -s --conflicts=2000000 --time=120 "$@"`; its SHA-256 is `bba06ea23b19a213e188b7d0ee203293cdecbdd24d7dc246fe1e6827c8a1c5dc`. The harness timeout is only a 20-second shutdown grace; kissat's `--time` sets a real-time alarm (`tools/src/kissat/src/application.c:466–467`). The Rust limit is measured inside the solver; model checking and input parsing may add elapsed wall time. All 30 reference runs completed: [checked JSONL](2026-11-24-FamilyGap-round2-checked.jsonl) contains 20 `sat_verified`, 10 `unsat_unchecked`, and each scrambled input's SHA-256. All Rust SAT results were internally model checked; Rust UNSAT results below are also `unsat_unchecked`. Run sequentially and unlocked on the same hardware/binaries as round 1, 11:33–12:15.

Cells are `ours / kissat` conflicts. `T` is time-censored, `C` conflict-censored; both are lower bounds. Every unmarked pair solved.

| Instance | Seed 1 | Seed 2 | Seed 3 | Seed 4 | Seed 5 | ≥2× established |
|---|---:|---:|---:|---:|---:|---:|
| `0c9da400` subsumptiontest | 532,238 / 208,286 | 496,020 / 140,863 | 490,801 / 141,354 | 476,944 / 215,077 | 496,026 / 134,290 | 5/5 |
| `74931e82` subsumptiontest | 747,563 T / 162,039 | 758,589 / 165,125 | 820,029 / 158,357 | 807,501 / 157,443 | 788,344 / 157,765 | 5/5 |
| `efc0a77b` termination | 132,659 T / 14,461 | 129,470 T / 6,549 | 130,009 T / 10,489 | 110,371 / 11,172 | 142,461 T / 13,806 | 5/5 |
| `ab0853db` edge-matching | 618,765 / 210,660 | 689,595 / 274,407 | 156,119 / 696,198 | 303,825 / 340,727 | 306,520 / 116,500 | 3/5 |
| `bc71c439` cellular | 2,000,000 C / 583,708 | 2,000,000 C / 570,747 | 251,320 / 717,025 | 654,678 / 716,754 | 136,140 / 1,891,386 | 2/5 |
| `b09585f2` register | 2,000,000 C / 1,553,867 | 2,000,000 C / 1,512,380 | 2,000,000 C / 1,786,307 | 2,000,000 C / 1,145,726 | 2,000,000 C / 1,601,411 | 0/5 established; 5/5 indeterminate |

The first three meet the four-of-five threshold even using the actual lower bounds. Edge-matching and cellular fail. Register-allocation is indeterminate: treating censoring as an arbitrarily large number would select it, but a lower bound of 2,000,000 cannot establish twice any of the reference results here. Its operational selection and any ablations must not be interpreted as a measured twofold conflict gap.

### Partial reference ablations

For `FEATURE` in the table, copies 1–3 were run with the same harness and limits as above, inserting `--$FEATURE=0` before `{input}`. All 27 resulting SAT models are independently checked in [ablation JSONL](2026-11-24-FamilyGap-round2-ablations.jsonl). Raw solver output is `/tmp/FamilyGap/round2/$ID-$N.off-$FEATURE.out`. The automation was `/tmp/FamilyGap/round2/run-ablations.sh`, SHA-256 `13999d262f870d52bf1facece033cb805a91e724e0bb54e3b7dfc0e5c2b8e192`.

| ID | Reference option disabled | Seed 1 | Seed 2 | Seed 3 |
|---|---|---:|---:|---:|
| `0c9da400` | none | 208,286 | 140,863 | 141,354 |
| | `sweep` | 358,355 | 374,376 | 370,888 |
| | `vivify` | 139,898 | 206,617 | 140,901 |
| | `probe` | 419,101 | 381,122 | 372,935 |
| `74931e82` | none | 162,039 | 165,125 | 158,357 |
| | `sweep` | 586,953 | 527,426 | 529,380 |
| | `vivify` | 176,647 | 169,153 | 158,993 |
| | `probe` | 604,658 | 525,189 | 524,339 |
| `efc0a77b` | none | 14,461 | 6,549 | 10,489 |
| | `eliminate` | 70,374 | 6,549 | 10,489 |
| | `congruence` | 12,786 | 13,207 | 10,538 |
| | `substitute` | 10,882 | 7,433 | 11,742 |

None of these switches is decisive against the observed Rust conflict counts, even where those counts are only lower bounds. Disabling sweeping consistently increases conflicts on both subsumptiontest instances but never reaches ours on these copies. Probe-off produces a similar increase, but it is not an independent proof of probing itself as the cause: probing controls other inprocessing. The reference default on `0c9da400` seed 1 reports 122 sweep units and one sweep equivalence versus zero of each for ours, where sweeping is disabled by default (`crates/sat-cdcl/src/config.rs:182–192,232`); `--sweep=0` reports zero sweep units. That is a counter difference and a testable lead, **not** an established explanation of the full gap. Reference sweep calls `kitten_randomize_phases` per query (`tools/src/kissat/src/sweep.c:40–45`); our experimental sweep also randomizes per query when configured (`crates/sat-cdcl/src/solver/sweep.rs:179–188`), so claiming that ours lacks phase randomization would be wrong. A confirming intervention would enable `--sweep` in ours on copies 1–3 and compare conflicts, sweep units and equivalences, including a proof-checked lane before any promotion.

The termination copy-1 reference elimination-off result grows to 70,374 conflicts, but copies 2–3 remain unchanged; elimination is not decisive. On its default copy 1 kissat reports 42,806 eliminated variables, ours 30,915 at time censoring; on copy 2 kissat reports zero and ours 23,545 at censoring, so totals across unequal trajectories do not by themselves identify a mechanism. A useful next intervention, not performed here, is the specified `/tmp/review-bins/sat-solver-elim-ea408f1 --eliminate-effort 100`, binary SHA-256 `50e96e3f14f97dcf56ca1d342a5f572217fae97468930cc1574a3af2ee9bcbf4`, compared to its flag-off counterpart on each copy. Rust budgets occurrence work from search ticks and skips a later round if budget is below twice setup (`crates/sat-cdcl/src/solver/eliminate.rs:45–59`); kissat limits elimination resolutions (`tools/src/kissat/src/eliminate.c:416–428`) and uses a separate conflict schedule (`:21–38,595–601`). Different budgets and counters are not directly interchangeable.

### Incomplete work

At this checkpoint a runtime instruction requested wrapping up after the current step; the director did not request stopping. The remaining one-switch ablations, top-five pair tests, our on/off feature runs and elimination-effort run were not performed at that checkpoint. The following continuation resumes those experiments. No solver code was changed.

## Continuation: three robust conflict gaps

The director restricted this round to `0c9da400`, `74931e82` and `efc0a77b`, preserving the five renamed copies and the 2M-conflict / 120-second caps. Before results: compare default with `--sweep`, `--eliminate-effort 100` (pinned `ea408f1` binary above), and `--focused-phase-cycle` on all five copies; pursue reference single-switch ablations and pairs, prioritizing sweep plus the largest effects on the subsumptiontest instances. One solver at a time, no machine lock, total continuation budget 90 minutes. Censored results are lower bounds; SAT is model-checked and UNSAT not proof-checked is marked `unsat_unchecked`.

### Our interventions

For each row and copy, use the same CLI and limits as the premise, adding the indicated flag. `elim100` uses `/tmp/review-bins/sat-solver-elim-ea408f1` and `--eliminate-effort 100`; the other arms use `/tmp/review-bins/sat-solver-8c7d812`. All SAT models are checked internally by the CLI; `T` marks the observed conflicts on an `UNKNOWN` time-censored run. Runs started 12:27 and ended 13:37, one process at a time without the lock. As before, elapsed times include other machine activity and are not a promotion gate.

| ID | Arm | Seed 1 | Seed 2 | Seed 3 | Seed 4 | Seed 5 |
|---|---|---:|---:|---:|---:|---:|
| `0c9da400` | default | 532,238 | 496,020 | 490,801 | 476,944 | 496,026 |
| | `--sweep` | 533,542 | 483,035 | 563,315 T | 484,691 | 534,346 |
| | elim100 | 533,313 | 486,928 | 491,394 | 488,190 | 496,026 |
| | `--focused-phase-cycle` | 471,237 | 463,809 | 476,016 | 456,234 | 496,018 |
| `74931e82` | default | 747,563 T | 758,589 | 820,029 | 807,501 | 788,344 |
| | `--sweep` | 237,952 T | 237,176 T | 254,172 T | 240,003 T | 232,730 T |
| | elim100 | 820,018 | 794,937 | 820,028 | 793,798 | 794,753 |
| | `--focused-phase-cycle` | 768,530 | 784,192 | 786,954 | 761,490 | 807,592 |
| `efc0a77b` | default | 132,659 T | 129,470 T | 130,009 T | 110,371 | 142,461 T |
| | `--sweep` | 108,808 | 104,832 | 122,632 | 82,302 | 128,382 T |
| | elim100 | 68,017 | 88,440 | 78,341 | 154,003 T | 156,018 T |
| | `--focused-phase-cycle` | 140,457 T | 2,184 | 2,696 | 138,717 T | 128,739 T |

The focused-phase intervention on termination seeds 2–3 finds verified models in fewer conflicts than even reference default (6,549 and 10,489), but not consistently across five copies. Kissat imposes initial or inverted fixed phases in the second and fourth of eight focused intervals (`tools/src/kissat/src/decide.c:155–187`); our default disables this exact policy (`crates/sat-cdcl/src/config.rs:215`), while the intervention enables it at mode switch (`crates/sat-cdcl/src/solver.rs:2018–2040`). On seed 2 our default's censored run has 47,055 focused and 82,415 stable conflicts; the phase-cycle run solves with 1,102 focused and 1,082 stable conflicts, after two mode switches. [INFERENCE] This strongly implicates a phase-sensitive search trajectory on these copies, not a demonstrated general causal explanation of the full five-copy gap; the copies 1, 4 and 5 do not show a comparable solve.

#### Sweeping and subsumption counters

On `0c9da400` seed 1 our default/sweep-enabled/reference-default report sweep units `0 / 0 / 122`, sweep equivalences `0 / 0 / 1`; our sweep-enabled run processes 1,488 environments and 7,776 SAT mini-queries, with no UNSAT mini-query, and spends 35.67 s in sweep on this shared-load run. Kissat reports 291 sweep mini-solves and 25.83 million kitten ticks. On `74931e82` seed 1 our sweep-enabled censored run has zero units/equivalences after 1,723 environments and 6,661 SAT mini-queries, while kissat has 302 sweep units. Thus simply turning on our sweep does not reproduce the reference's useful sweep counters; the additional 83.13 s spent sweeping on that censored run is not a controlled timing comparison.

Reference refuses a sweeping candidate if either polarity's occurrence count is zero or exceeds the environment clause limit (`tools/src/kissat/src/sweep.c:1478–1495`); ours schedules every unassigned representative with any occurrence and sorts by total occurrences (`crates/sat-cdcl/src/solver/sweep.rs:735–747`). Its extraction also builds a capped local environment (`:345–435`). [INFERENCE] A targeted confirming intervention is to apply reference polarity-occurrence eligibility and compare scheduled candidates, environment sizes, units/equivalences and conflicts on the same three copies; this source difference is established, but its responsibility for the counter divergence is not yet shown.

For `0c9da400` seed 1, our default reports zero subsumed and 3,404 strengthened in 0.330 s of its subsumption rounds; reference reports 32,293 subsumed and 58,053 strengthened over its full different trajectory. These aggregate counters are not equal-work pass comparisons. The earlier `2026-11-23-satgap.md:48,96–102` 3.35 s startup observation predates a signature-filter optimization; the pinned binary here reports 0.330 s for its full subsumption counter, and its productive strengthenings must not be dismissed.

### Additional reference ablations

Same `sat-bench` wrapper and limits as the partial screen above; completed records including prior ones are in [continuation JSONL](2026-11-24-FamilyGap-continuation.jsonl). Unmarked results are verified SAT. `T` means `UNKNOWN` after the 120-second reference limit, with observed lower-bound conflicts; cancelled runs are not used. These screens were selected for phase/sweep hypotheses rather than from a complete ranking of all single switches.

| ID | Disabled switches | Seed 1 | Seed 2 | Seed 3 |
|---|---|---:|---:|---:|
| `efc0a77b` | stable | 144,455 T | 117,744 T | 102,519 |
| | target | 161,576 | 11,428 | 12,605 |
| | phase | 46,326 | 2,485 | 30,554 |
| `0c9da400` | sweep + vivify | 382,406 | 371,257 | 381,679 |
| | sweep + stable | 389,937 | 392,495 | 395,438 |
| | sweep + target | 369,792 | 394,912 | 385,433 |
| `74931e82` | sweep + vivify | 552,639 | 531,058 | 580,773 |
| | sweep + stable | 652,779 | 638,042 | 645,886 |
| | sweep + target | 582,428 | not run | not run |

Disabling stable mode in kissat substantially increases work on termination, but does not demonstrate an ablation at least as hard as the unknown full solve conflicts for all three copies: seed 2's bound is lower than ours' observed bound and seed 3 actually solves below ours' bound. Neither target nor initial phase alone is decisive. None of the completed pairs reaches the observed default-ours lower bound for all three copies. Among the completed subsumption pairs, sweep+stable is the largest consistently on both instances; this is not a global top-five ranking. The partially completed target pair is shown only for its completed checked cell.

At the 90-minute continuation limit the remaining single switches, most pairs, and the last two target-pair cells were not run; the batch was stopped while the second target-pair cell was running, which is excluded. No complete reference switch census, exhaustive pair comparison, or decisive reference-feature mechanism is established. [Detailed Rust counters](2026-11-24-FamilyGap-ours.tsv) and all verified reference records are retained for continuation. All claims here are instance-and-copy specific, not a general speed or promotion claim.
