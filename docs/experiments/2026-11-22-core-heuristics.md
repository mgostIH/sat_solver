# Focused move-to-front and reason-side bumps

Hypothesis: Kissat's focused VMTF ordering and reason-side bumps reduce conflicts on industrial UNSAT formulas. Baseline: `a9aa7c4`, default settings. Both changes are opt-in and can be measured independently; neither changes clause derivation.

VMTF retains a stamped doubly-linked queue and a cursor across assignments, moves the analyzed set in old-stamp order, and uses the existing activity heap in stable mode. Only the current mode's structure is bumped, as in Kissat `bump.c:65-110`; returning to focused mode resets the search cursor. Reason-side bumping inspects one reason edge from each minimized learnt literal (`analyze.c:130-212`), skips root and already analyzed variables, rolls back additions above 10× the analyzed set, increases a delay after overflow, halves it after success, and suppresses the pass at a corrected per-mode decision-rate EMA of 10 or more. Kissat's delay rules are in `kimits.c:160-201`, and its rate update and 100,000-sample window are in `analyze.c:379-387,527-536` and `options.h:50`.

The queue and extra bumps only alter branching priorities. Inprocessing may deactivate variables without unlinking them; the cursor skips them. The normal proof path is unchanged. Scratch queue/order state is maintained across backtracking and mode switches. The experiment is exploratory on the Kissat-selected dev-quick cohort; shared load makes wall timings unsuitable for comparisons. UNSAT results without independently checked proofs are `unsat_unchecked`.

## Setup

Ryzen 9 9950X, shared machine, `nice -n 19`, up to four simultaneous solver processes. First screen each UNSAT dev-quick formula (including the three requested diagnostic instances) with the default arm at seed 0 and a 60-second wall limit. The seven solved in that screen were `02066c11` (planning), `26114429` (sgen), `4282ea42` (subsumptiontest), `65138afd` (test-configuration), `9a839bad` (diagnosis), `9cd3acdb` (equivalence-chain-principle), and `ad9eb96b` (termination-analysis). The other eight timed out; this is a shared-load screening criterion, not a general difficulty claim.

For each screened instance and seed 0–2, run our solver with `--time-limit 120 --seed SEED` and respectively no additional flags, `--focused-vmtf`, `--bump-reasons`, or both. Run Kissat 4.0.4 with `--time=120 --seed=SEED`, with and without `--bumpreasons=false`. Kissat has no option to select scores instead of VMTF *within* focused mode; `--stable=2` also changes mode policy and restart behavior, so it is not an isolated VMTF comparison. Kissat search ticks are not comparable to our work ticks.

The work counter charges scanned reason clauses but does not explicitly charge queue maintenance or sorting; tick comparisons are not a measurement of per-operation CPU cost. Check any promising arm in a wall-time race before promotion.

Exact race arms:

```text
base=/home/dennis/Desktop/Coding/sat_solver-core/target/release/sat-solver --tick-limit {ticks} --seed {seed} {input}
vmtf=/home/dennis/Desktop/Coding/sat_solver-core/target/release/sat-solver --focused-vmtf --tick-limit {ticks} --seed {seed} {input}
reasons=/home/dennis/Desktop/Coding/sat_solver-core/target/release/sat-solver --bump-reasons --tick-limit {ticks} --seed {seed} {input}
both=/home/dennis/Desktop/Coding/sat_solver-core/target/release/sat-solver --focused-vmtf --bump-reasons --tick-limit {ticks} --seed {seed} {input}
```

## Correctness

`cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --release` passed (91 tests). The differential matrix exercises each feature independently and both together with rapid mode switching. With neither flag, `--conflicts 5000 --seed 13` matched `/tmp/ab-bins/main-abd5dc3` exactly for conflicts/decisions/propagations: `65138afd` 5000/17399/2878070, `02066c11` 5000/38876/791286, `2d0c041c` 5000/6300/268530, and `a38affaa` 5000/9657/489856.

With both flags and seed 0, `sat-solver --focused-vmtf --bump-reasons --seed 0 --time-limit 180 INPUT PROOF` produced UNSAT proofs verified by `tools/bin/drat-trim INPUT PROOF -t 890` for a 3-pigeons/2-holes smoke formula and `ad9eb96bac59319fc2f7daffd1f961f8.cnf`; the latter checker returned `s VERIFIED` after 70.676 seconds. Earlier 120-second flagged proof attempts on planning and battleship timed out and are not counted as passes.

## Results

Each cell is conflicts/ticks; our ticks are `work-ticks`, Kissat's are `search_ticks` from a separate `-v` run (different units). All runs below returned UNSAT without proof checking (`unsat_unchecked`); the independently proof-checked run above is separate.

| Instance | Seed | Default | VMTF | Reasons | Both | Kissat | Kissat no reasons |
|---|---:|---:|---:|---:|---:|---:|---:|
| 02066c11 | 0 | 586841/6754358354 | 471364/5199037818 | 527175/5895820842 | 307262/2780971233 | 179485/266204502 | 185267/280149320 |
| 02066c11 | 1 | 423564/4467284572 | 633906/8126424572 | 612274/7057957001 | 275399/2355978755 | 191259/269334579 | 192708/284591628 |
| 02066c11 | 2 | 795142/10436168738 | 508938/5888373126 | 517529/5603035002 | 735537/10228304630 | 151437/205057763 | 179620/264961438 |
| 26114429 | 0 | 258724/1213989081 | 205548/1040788301 | 357482/1990741593 | 239043/1250068473 | 72028/72642635 | 96736/96408967 |
| 26114429 | 1 | 265441/1265786774 | 182010/953078607 | 377787/2107994178 | 221742/1159375422 | 76668/71690441 | 97820/87408335 |
| 26114429 | 2 | 266277/1274500348 | 186160/990997819 | 357152/1985463741 | 211828/1076869541 | 92646/86544920 | 71128/73660066 |
| 4282ea42 | 0 | 434139/5796335499 | 515657/7026817958 | 434139/5796335499 | 515657/7026817958 | 377275/587035230 | 377275/587035230 |
| 4282ea42 | 1 | 529274/7410341397 | 523515/7102313471 | 529274/7410341397 | 523515/7102313471 | 383980/594887829 | 383980/594887829 |
| 4282ea42 | 2 | 487872/6556662802 | 521390/7145033701 | 487872/6556662802 | 521390/7145033701 | 373294/581586819 | 373294/581586819 |
| 65138afd | 0 | 228479/2298613814 | 342458/4185982691 | 95462/666561301 | 433696/5010437290 | 124675/254308356 | 427908/1180713924 |
| 65138afd | 1 | 142621/1365994461 | 329434/3997925730 | 92905/681871948 | 478873/6207660148 | 301102/753260335 | 345691/1026458663 |
| 65138afd | 2 | 123760/1176480843 | 383351/4988548705 | 80663/562566108 | 480209/5814251508 | 83165/172610514 | 548870/1589536466 |
| 9a839bad | 0 | 553400/7547839095 | 540274/7884503567 | 675940/9346999012 | 630471/9223302091 | 809303/903218292 | 948320/1291008643 |
| 9a839bad | 1 | 603218/8439032903 | 577747/8759283331 | 606349/8623211777 | 587622/8506324549 | 727439/856276040 | 1084987/1429909937 |
| 9a839bad | 2 | 557528/7683529976 | 681402/10262767320 | 672543/9486131218 | 587732/8721305301 | 710939/800520548 | 1086492/1423829298 |
| 9cd3acdb | 0 | 1298585/13172459413 | 1063793/11961929763 | 2890239/21423736962 | 1080150/11981280109 | 377701/440947491 | 333686/437488997 |
| 9cd3acdb | 1 | 3339133/22094395125 | 1248773/12468049310 | 2930286/22157186087 | 1051972/11302278426 | 440988/536616343 | 272423/338756905 |
| 9cd3acdb | 2 | 1304602/14058882768 | 2549550/23313608818 | 1345618/14043810106 | 2738826/22611661775 | 827522/969673842 | 791189/972029536 |
| ad9eb96b | 0 | 632792/9914513280 | 652526/10769358008 | 694049/10068809210 | 702239/10656265412 | 34060/47846502 | 34113/48156410 |
| ad9eb96b | 1 | 702892/11851986118 | 629223/10339552990 | 774304/11881538103 | 644689/9513135509 | 26153/37351968 | 20790/37636053 |
| ad9eb96b | 2 | 688492/10915389865 | 713748/11767282090 | 731250/10747648084 | 701155/10990267472 | 30367/42489114 | 34220/46896975 |

The effect is mixed: reasons alone reduce conflicts on all three `65138afd` seeds but worsen all three `26114429` seeds; the combined arm improves all three `02066c11` seeds but worsens all three `65138afd` seeds. Kissat's reason bumps likewise help markedly on `65138afd`, while their effect varies on other families. Continue to the requested family-clustered tick race; these seven selected instances do not justify promotion.
