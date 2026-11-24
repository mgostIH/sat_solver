# CircuitGap: search parameters and mode schedule

## Protocol

Hypothesis: reference numeric settings, or a cheap search-policy difference, explain the random-circuits conflict gap. Before running, the criterion was four of five copies solved below 400,000 conflicts for the combined reference intervention; if at least four hit 1,000,000, bisect the changed options, then measure the reverse intervention in ours. Otherwise test cheap algorithmic differences. The limit is 1,000,000 conflicts, not wall time; a hit is censored, not a solve count. This is an instance-specific exploratory diagnosis, not a general speed claim. Ryzen 9 9950X, branch base `8c7d812`; each unlocked batch has at most one solver process at a time. SAT answers from our CLI are model-checked; Kissat SAT answers are only verified where explicitly marked checked by sat-bench. UNSAT without a verified DRAT proof is unchecked.

Instance `303480ca7e8322d771c94caf4ebd4e95`, family random-circuits, compressed source key `38c1eb27eb45d6658e3aa8906e5f6f9f03371443e79f6693377e389d2bc5345c`; decompressed source SHA-256 `d3338c04e29f5c8b7e75686fa30fd9927babb7b34b9f7c87785397662f59d8e2`. Copies are made with `/tmp/review-bins/sat-scramble-8c7d812 .cache/sat-bench/38c1eb27eb45d6658e3aa8906e5f6f9f03371443e79f6693377e389d2bc5345c.cnf seed=N > /tmp/CircuitGap/N.cnf` for N=1..5, without polarity flips. Their SHA-256 values in seed order: `9b97e6a102160bbc9cbfdafb0ded23e916874a0b2ebaf914678a3edad211f2ac`, `0c0bd40db2bf5296c51f1111bae017e0361c57ffc913bef7d03e827e6edd3205`, `c8a4ff65fe726084e156bafcc5d5aca87a4a449ac0cfee9df602acf77b5e9389`, `b6f5dce17513be260dc99c04d56a554b02810a5b2178df048f510b75b29d6bba`, `c68390180a30140cb00f1bd9a880a6925e0df13720f6190dbd32bed376617d63`.

Pinned executable SHA-256: solver `fef59ed5ef82526feadd9b80af33dc040d3fa7b56eebb016a0109ae4d9a15272`, bench `6b2f0c3579d766c2add4d37c4533dd3fd8283ee890dadefdceb77846bd2d3e67`, scramble `1d99c9a30385e326af2dd15660b7eb6dbe6ecca3b0b29c2732267e364075452c`, Kissat 4.0.4 `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c`.

## Option inventory

Inventory is `tools/bin/kissat --help`, `--range`, and `tools/src/kissat/src/options.h:9-170`; `name=value` is the Kissat default. Each row lists individual options even where grouped. Our values refer to promoted defaults, not `Config::baseline` alone: `crates/sat-cdcl/src/config.rs:177-193,201-263` (C below). 'No equivalent' means no directly corresponding exposed setting or implementation was identified, not proof that the underlying feature is wholly absent. Nominally equal numbers do not imply equivalent algorithms. Output/logging controls (`quiet`, `verbose`, `profile`, `statistics`, `flushproof`), incremental API selection, and build/debug-only options are not search parameters and are excluded.

| Kissat options and defaults | Ours or difference, with source reference |
|---|---|
| `bump=1`, `bumpreasons=1`, `bumpreasonslimit=10`, `bumpreasonsrate=10`, `decay=50` | enabled, reason bump, relative 10, rate 10 and VSIDS 0.95: C:203-207; `solver.rs:1100-1190`. |
| `restart=1`, `restartint=1`, `restartmargin=10`, `restartreusetrail=1`, `emafast=33`, `emaslow=100000` | Kissat restart enabled, same nominal constants and trail reuse: C:183-185; `solver.rs:1839-1845,2148-2157,2186-2192,2205-2234`. |
| `reluctant=1`, `reluctantint=1024`, `reluctantlim=1048576` | enabled, same nominal unit/limit: C:212, `solver.rs:102,2159-2163`. |
| `stable=1`, `modeinit=1000`, `modeint=1000` | switch enabled and first interval 1000; no equivalent to focused conflict-budget `modeint` thereafter: ours doubles tick budget at every switch (`solver.rs:1990-2021`; Kissat `mode.c:69-101`). |
| `reduce=1`, `reduceinit=1000`, `reduceint=1000`, `reducehigh=900`, `reducelow=500` | enabled; first 2000, growth +300 and delete 50%, not Kissat's square-root intervals and changing fraction; C:253-254, `solver.rs:2240-2281`. |
| `tier1=2`, `tier2=6`, `tier1relative=500`, `tier2relative=900`, `focusedtiers=1`, `promote=1` | static 2/6, dynamic glue promotion; no percentile tier equivalent; C:255-256, `solver.rs:1209-1219,2263-2269`. Protection/aging and glue definitions differ. |
| `phase=1`, `phasesaving=1`, `forcephase=0`, `target=1`, `rephase=1`, `rephaseinit=1000`, `rephaseint=1000`, `walkeffort=50`, `walkinitially=0` | initial phase false; phase saving, stable target, rephase 1000 and walk 50 enabled; forced focused phase cycle and stable-only rephase are off, walk starts differently (C:210-219,261; `solver.rs:2021-2041`). No separately exposed initial-walk option. |
| `minimize=1`, `minimizedepth=1000`, `minimizeticks=1`, `shrink=3` | minimize and shrink enabled, no equivalent depth cap/tick-accounting switch; ours shrink then minimize (`solver.rs:1271-1292`, `1333-1365`), Kissat minimizes/shrinks with level grouping and recursive shrink. |
| `eagersubsume=4` | enabled over four prior clauses (C:42-43,186; `solver.rs:1510-1552`). |
| `chrono=1`, `chronolevels=100`, `otfs=1`, `jumpreasons=1` | no equivalent chronology, OTFS or binary reason jumping (`solver.rs:1196-1259,1303-1313`). |
| `randec=1`, `randecfocused=1`, `randecinit=500`, `randecint=500`, `randeclength=10`, `randecstable=0`, `seed=0` | randec default off, seed 0 (C:204,259-260); no separate stable-mode equivalent. |
| `reorder=2`, `reorderinit=10000`, `reorderint=10000`, `reordermaxsize=100`, `tumble=1`, `warmup=1` | no equivalent Kissat periodic reordering, input tumbling or warmup; initial numeric-order heap/queue `solver.rs:539-571`. |
| `lucky=1`, `luckyearly=1`, `luckylate=1` | lucky enabled, no separate early/late switches (C:183; `solver/lucky.rs:12`). |
| `eliminate=1`, `eliminatebound=16`, `eliminateclslim=100`, `eliminateeffort=100`, `eliminateinit=500`, `eliminateint=500`, `eliminateocclim=2000`, `eliminaterounds=2` | elimination enabled, initial bound 0 growing by round, clause 100, effort 20 permille, interval 10000, occurrences 2000; no corresponding round cap (C:241-248; `solver/eliminate.rs:49-55,119-137,163-172`). Kissat bound is a maximum; ours initial bound is not the same quantity. |
| `probe=1`, `probeinit=100`, `probeint=100`, `proberounds=2`, `mineffort=10` | probing enabled, initial interval 2000, effort 100 permille, minimum 1000 ticks, no equivalent rounds option; other passes have their own effort floors (C:226-229,243-252; `solver/probe.rs:19-32`). Kissat `mineffort` is a 10-million tick reference before applying each fraction, not a single direct pass floor (`kimits.h:135-160`). |
| `preprocess=1`, `preprocessbackbone=1`, `preprocesscongruence=1`, `preprocessfactor=1`, `preprocessprobe=1`, `preprocessrounds=1`, `preprocessweep=1`, `simplify=1` | root preprocessing and corresponding enabled passes, except sweeping off; no separate reference-identical pass scheduling/round switches (C:220-252). |
| `ands=1`, `equivalences=1`, `ifthenelse=1`, `extract=1`, `definitions=1`, `definitioncores=2`, `definitionticks=1000000` | gate extraction and substitution/congruence exist, but no individually equivalent extraction/definition switches or definition-core limit identified (C:230-232,242; `solver/congruence.rs`, `solver/eliminate.rs`). |
| `congruence=1`, `congruenceandarity=1000000`, `congruenceands=1`, `congruencebinaries=1`, `congruenceites=1`, `congruenceonce=0`, `congruencexorarity=4`, `congruencexorcounts=2`, `congruencexors=1` | congruence enabled; no directly equivalent individual gate and round/arity options identified (C:190,231; `solver/congruence.rs:12`). |
| `factor=1`, `factorcandrounds=2`, `factordelay=4`, `factoreffort=50`, `factorhops=3`, `factoriniticks=700`, `factorsize=5`, `factorstructural=0` | enabled structured factoring; implementation/scheduling differ, no equivalent per-option numeric parameters identified (C:187; `solver/factor.rs:90-96`). |
| `fastel=0`, `fastelclslim=100`, `fastelim=8`, `fasteloccs=100`, `fastelrounds=4`, `fastelsub=1` | no separately implemented Kissat fast-elimination pass; normal elimination described above. |
| `forward=1`, `forwardeffort=100`, `subsumeclslim=1000`, `subsumeocclim=1000` | backward subsumption enabled, effort 20 permille and separate 10000 floor; no matching forward-BVE scheduling or identical clause/occurrence caps identified (C:220-224; `solver/subsume.rs:128-141`). |
| `substitute=1`, `substituteeffort=10`, `substituterounds=2` | substitution enabled; no matching effort/round parameters identified (C:189; `solver/substitute.rs:147`). |
| `sweep=1`, `sweepclauses=1024`, `sweepcomplete=0`, `sweepdepth=2`, `sweepeffort=100`, `sweepfliprounds=1`, `sweepmaxclauses=32768`, `sweepmaxdepth=3`, `sweepmaxvars=8192`, `sweeprand=0`, `sweepvars=256` | sweeping disabled; optional sweep uses initial 1024/2/100/256, different mini-solver phases and internal limits (C:232-241; `solver/sweep.rs:354-362,710-729`). |
| `backbone=1`, `backboneeffort=20`, `backbonemaxrounds=1000`, `backbonerounds=100`, `bigbigfraction=990`, `transitive=1`, `transitiveeffort=20`, `transitivekeep=1` | no equivalent standalone backbone or transitive-reduction pass/settings identified. |
| `vivify=1`, `vivifyeffort=100`, `vivifyfocusedtiers=1`, `vivifyirr=3`, `vivifysort=1`, `vivifytier1=3`, `vivifytier2=3`, `vivifytier3=1` | enabled learned-clause vivification, 100 permille; no separate irredundant or tier effort fractions or equivalent candidate sorting identified (C:249-252; `solver/vivify.rs:22-28`). |
| `compact=1`, `compactlim=10`, `defraglim=75`, `defragsize=262144`, `smallclauses=100000` | no directly equivalent compaction/defragmentation/classification knobs identified; garbage collection is present (`solver.rs:2290-2292`). |

## Baseline

Each seed was run sequentially with `/tmp/review-bins/sat-solver-8c7d812 --conflicts 1000000 /tmp/CircuitGap/N.cnf` and `tools/bin/kissat -s --conflicts=1000000 /tmp/CircuitGap/N.cnf`. Ours verifies SAT models internally; these raw Kissat runs alone do not independently verify models. Logs are `/tmp/CircuitGap/ours-N.log` and `/tmp/CircuitGap/kissat-N.log`. A `>=` count is UNKNOWN at the cap.

| binary | seed 1 | seed 2 | seed 3 | seed 4 | seed 5 |
|---|---:|---:|---:|---:|---:|
| ours | 724809 | 769257 | >=1000000 | 668275 | >=1000000 |
| Kissat | 201681 | 230852 | 209556 | 195378 | 229707 |

The previously reported 100-second run was time-censored, not a million-conflict result: ours solves seeds 1 and 2 before the current cap, so the asserted four-of-five million-conflict failure does not hold for this pinned binary and the actual five copies.

## Combined CLI intervention

Run with `sat-bench run --jobs 1 --timeout 1800` and the five explicit CNF paths. Solver templates use `/bin/bash /tmp/CircuitGap/checked-run.sh BINARY LABEL OPTIONS {input}`. The wrapper runs `BINARY -s --conflicts=1000000 OPTIONS INPUT | tee /tmp/CircuitGap/LABEL-INPUT.log` with `pipefail` and returns the binary's exit code. Wrapper SHA-256 `3f760452fbca8af86200663cd81b00c209ed91b2d1f45737802255d55eff5be0`; the bench records name bash as executable, so the independently hashed actual solver is listed above. All SAT models in this section were checked by the harness; raw records: `2026-11-24-CircuitGap-combined.jsonl`.

Combined options, with unspecified options at the reference default:

```text
--chrono=0 --otfs=0 --randec=0 --sweep=0 --phase=0 --reorder=0
--jumpreasons=0 --backbone=0 --transitive=0 --warmup=0 --tumble=0
--reduceinit=2000 --reduceint=2300 --reducehigh=500 --reducelow=500
--probeinit=2000 --probeint=2000 --eliminateinit=10000
--eliminateint=10000 --eliminateeffort=20 --eliminatebound=0 --vivifyirr=0
```

Values with the same meanings retain reference defaults. These changes are deliberately approximate where there is no direct knob: in particular `reduceint=2300` is not our +300 arithmetic schedule, the elimination bound is a maximum rather than our growing initial bound, and Kissat's inprocessing, dynamic tiers and mode lengths do not become ours. `--tumble=0` and `--reorder=0` remove policies absent in ours, but do not reproduce our activation order. `--vivifyirr=0` does not port our full vivifier. Thus this is not a complete search-algorithm equivalence test.

| checked SAT conflicts | seed 1 | seed 2 | seed 3 | seed 4 | seed 5 |
|---|---:|---:|---:|---:|---:|
| Kissat default | 201681 | 230852 | 209556 | 195378 | 229707 |
| Combined approximation | 404544 | 338662 | 390544 | 306379 | 325842 |

Four of five are below 400,000 and all solve within 405,000, triggering the prescribed algorithmic tests. The changed available settings jointly increase conflicts, but do not reproduce four million-conflict failures. This does not exclude an unrepresentable parameter interaction.

## Algorithmic interventions

Source comparison finds these unrepresentable differences: ours shrinks then minimizes and uses an abstract-level redundancy test without Kissat's singleton-frame restriction, while Kissat groups levels in descending order (`solver.rs:1271-1292`, `1333-1365`; `tools/src/kissat/src/analyze.c:229-299,560-565`, `minimize.c:19-38`); activation and equal-score tie order differ (`solver.rs:533-555`, `flags.c:5-19`); ours stores post-minimization LBD including UIP, Kissat stores pre-minimization non-UIP glue (`solver.rs:1264-1269,1315-1316`; `learn.c:190-204`). Reduction ranks both primarily by glue then clause length, but eligibility, aging, dynamic tiers, tie order and deletion fractions differ (`solver.rs:2240-2281`, `reduce.c:62-86,102-115`).

Three independently built scratch reference variants were tested with default options, along with the reference's `--tumble=0`. For each source copy, configure and build with `./configure && nice -n 10 make -j4`; all model checks use the wrapper and bench command described above. Scratch executables and SHA-256:

* `kissat-mode`: `bc3766d6779d60c0b4f091e1f5e31c3993b91e5e9437d417551848bd2649b4f9`. In `kimits.h` add `uint64_t budget` to `limits.mode`; in `mode.c:update_mode_limit` replace the alternating focused conflict/stable tick schedule by tick budgets equal to the first focused interval's measured search ticks, doubled on each subsequent switch (saturating at `UINT64_MAX`); in `kissat_switching_search_mode`, use the conflict limit only before the first switch and tick limit thereafter. This moves the scheduling rule toward `solver.rs:1990-2008`, but the solvers' tick definitions and other mode behavior still differ.
* `kissat-no-singleton`: `4759f6b5496b84e301204fa51903b855ec06c210524148e3b8e194a3d38c7d42`. In `minimize.c:minimized_index`, replace `frame->used <= 1` by `!frame->used`. This allows singleton levels but still excludes absent levels at that check; it is not a full port of our abstract-level test.
* `kissat-zero`: `9b406677f5b15d46dd8176450b0ac8d3f01a37cbac4cfd657c7daa937318c063`. In `flags.c:18` initialize activation scores to `0.0` instead of `1 - 1/variables_activated`. The focused queue and heap insertion order remain Kissat's; this is not exact activation-order parity.

Each variant and the default binary was run with `--conflicts=1000000 -s`, one solver process at a time via `sat-bench run --jobs 1 --timeout 1800`. Raw records: `2026-11-24-CircuitGap-algorithms.jsonl`; individual solver logs `/tmp/CircuitGap/{mode,singleton,zero,tumble}-N.cnf.log`. All are verified SAT.

| setting | seed 1 | seed 2 | seed 3 | seed 4 | seed 5 |
|---|---:|---:|---:|---:|---:|
| default | 201681 | 230852 | 209556 | 195378 | 229707 |
| doubled tick mode schedule | 183022 | 210172 | 173509 | 230921 | 193165 |
| singleton check relaxed | 201681 | 230852 | 209556 | 195378 | 229707 |
| zero initial activation scores | 230301 | 208188 | 216408 | 200177 | 210384 |
| `--tumble=0` | 216458 | 201115 | 192170 | 214228 | 208179 |

None creates the specified failure. The identical singleton vector does not establish that the modified check actually ran or that the full minimizer is equivalent; in default `shrink=3`, `kissat_minimize_clause` returns before its ordinary minimization loop (`minimize.c:172-178`), and recursive shrink has different call contexts.

For a more meaningful singleton test, `--shrink=2` makes Kissat run the ordinary minimizer before shrink. For order, a fourth scratch binary `kissat-order` (SHA-256 `96e133bd0d483c9cbbf81282e8b00e8b8e2cf0363cbd486e47c954bb16d5395f`) changes `analyze.c:561` to `if (GET_OPTION (shrink)) sort_deduced_clause (solver);`; it skips sorting only with `--shrink=0`, because reference shrinking requires contiguous level blocks. Thus order is tested without shrink, not under the actual default. The last two rows also combine an individual scratch change with all combined CLI options above. Commands and checked outcomes are in `2026-11-24-CircuitGap-interactions.jsonl`; all use the same wrapper, cap and five copies. All thirty SAT results were model-checked.

| setting | seed 1 | seed 2 | seed 3 | seed 4 | seed 5 |
|---|---:|---:|---:|---:|---:|
| reference `--shrink=0` | 199762 | 200219 | 206372 | 231577 | 250227 |
| skip level sort, `--shrink=0` | 207715 | 200757 | 237763 | 233059 | 204083 |
| reference `--shrink=2` | 196773 | 119721 | 168703 | 241004 | 208314 |
| relax singleton, `--shrink=2` | 209293 | 221431 | 255392 | 203594 | 114325 |
| combined CLI + doubled tick modes | 363094 | 382559 | 336751 | 416879 | 394793 |
| combined CLI + zero initial scores | 269828 | 377800 | 335779 | 393898 | 376206 |

The changed singleton rule changes search under `shrink=2`, but does not cause the failure. Unsorted minimization and the mode/score interactions also do not reproduce the gap. Unsorted-with-shrink and exact heap/queue parity remain untested.

Finally, `kissat-glue` (SHA-256 `81df65b0dd9520aa0924e797f0ea5759bfee74a1a08bb529b5f3996af3191397`) changes `learn.c:190-204` to count distinct levels in the final sorted learned clause, including UIP, for the stored long-clause glue. The pre-minimization glue is still passed to `kissat_update_learned` for restart averages, as in ours. It does not change later glue recomputation or Kissat's dynamic tier policy. The sorted-clause counting is used only when minimization is enabled; both tested configurations use the default `minimize=1`. Built as above, checked using the same five files, cap, runner and model-checking harness. Raw records `2026-11-24-CircuitGap-glue.jsonl`.

| setting | seed 1 | seed 2 | seed 3 | seed 4 | seed 5 |
|---|---:|---:|---:|---:|---:|
| post-minimize stored glue | 237408 | 200867 | 213446 | 202359 | 198504 |
| combined CLI + post-minimize stored glue | 375104 | 367177 | 388505 | 367851 | 390382 |

All ten models are verified SAT. The modified initial glue alone or with the combined approximation does not reproduce the failure.

## Conclusion and limits

The asserted baseline premise changes at the conflict cap: ours solves three, not one, within one million conflicts; Kissat solves all five below 231k. The combined available-option approximation solves all five within 405k and four below 400k. Mode scheduling, singleton restriction, order without shrink, initial scores, input tumbling and initial stored-glue interventions also do not make Kissat fail like ours; all measured reference SAT models are verified. These observations are specific to this instance and its five renamings, and do not prove that numeric or algorithmic parameters in general cannot explain the gap.

The reference CLI cannot encode our exact dynamic tier, reduction, inprocessing, mode and minimization behavior. The singleton, ordering, score and glue changes are partial parity experiments, not complete ports; in particular ordering with shrink, exact activation/tie order, later glue recomputation, and the interaction of all differences remain open. The prescribed failure trigger was not met, so no bisection or reverse intervention in ours was performed, and no default was tuned or changed. [INFERENCE] The next useful mechanism experiment is a comparable early decision/bump/propagation trace with the combined approximation, rather than treating the conflict vectors as an isolated diagnosis.

## Follow-up: leave-one-group-out attribution

The combined approximation increases conflict counts on all five copies, but changes many options jointly. This follow-up measures add-one and leave-one-out groups to locate the cost, without attributing an interaction to any single flag. We reuse the deterministic, verified Kissat default and combined rows above; all other rows run the same 1M conflict cap, same five copies, `-s`, the checked wrapper, and `sat-bench run --jobs 1 --timeout 1800`. The 45-minute follow-up began at 11:06 on 2026-11-24. The exact invocation is `/tmp/CircuitGap/group-sweep.sh`, SHA-256 `8a457822407382af922c45f11f3038e64a6e9a119648cbe473848bd358d0628c`; each solver template and its checked outcome are retained in the follow-up JSONL.

Groups:

* A reduction: `--reduceinit=2000 --reduceint=2300 --reducehigh=500 --reducelow=500`.
* B elimination: `--eliminateinit=10000 --eliminateint=10000 --eliminateeffort=20 --eliminatebound=0`.
* C probing: `--probeinit=2000 --probeint=2000`.
* D vivification: `--vivifyirr=0`.
* E policy: `--chrono=0 --otfs=0 --randec=0 --sweep=0 --phase=0 --reorder=0 --jumpreasons=0 --backbone=0 --transitive=0 --warmup=0 --tumble=0`.

For each row the ratio is the geometric mean over the five paired per-seed conflict-count ratios against the verified default; it is not a wall-clock speed ratio. Eliminated-variable values are Kissat's `c eliminated:` end-of-run statistic; different end points/searches make them descriptive rather than controlled per-round work.

All 50 new group-run answers were `sat_verified`; the records are `2026-11-24-CircuitGap-groups.jsonl`. Each cell is conflicts / eliminated variables; ratios are to the original default row. `+X` means only group X is changed from default, and `−X` means the full combined set except X.

| configuration | seed 1 | seed 2 | seed 3 | seed 4 | seed 5 | geomean ratio |
|---|---:|---:|---:|---:|---:|---:|
| default | 201681 / 1038 | 230852 / 1061 | 209556 / 997 | 195378 / 1020 | 229707 / 1022 | 1.0000 |
| combined | 404544 / 989 | 338662 / 981 | 390544 / 967 | 306379 / 992 | 325842 / 992 | 1.6492 |
| +A | 173431 / 1050 | 196605 / 1052 | 203292 / 1061 | 184172 / 1009 | 203332 / 1027 | 0.9007 |
| +B | 340777 / 936 | 291024 / 890 | 314786 / 914 | 259447 / 979 | 265815 / 941 | 1.3751 |
| +C | 209297 / 995 | 209588 / 1048 | 236403 / 1031 | 193034 / 1081 | 250104 / 1052 | 1.0272 |
| +D | 242557 / 974 | 209577 / 1028 | 261868 / 1028 | 252879 / 1022 | 199335 / 1007 | 1.0891 |
| +E | 190838 / 1113 | 237556 / 1133 | 140550 / 1075 | 199190 / 1086 | 149727 / 1056 | 0.8462 |
| −A | 371324 / 999 | 378900 / 989 | 371675 / 1005 | 407177 / 1012 | 370306 / 1000 | 1.7827 |
| −B | 380212 / 1133 | 208480 / 1100 | 230521 / 1100 | 148251 / 1067 | 148230 / 1080 | 0.9828 |
| −C | 395368 / 958 | 368163 / 986 | 434055 / 918 | 411115 / 982 | 376471 / 965 | 1.8612 |
| −D | 326259 / 967 | 226992 / 0 | 258269 / 978 | 354308 / 979 | 337474 / 981 | 1.3918 |
| −E | 326252 / 847 | 387014 / 845 | 313551 / 863 | 327101 / 861 | 310867 / 831 | 1.5585 |

The isolated elimination group increases conflicts on all five copies, while removing it from the combined set reduces the geometric ratio from 1.6492 to 0.9828; it is the dominant measured group in these comparisons, not an additive or unique accounting of the combined increase. Other groups interact: removing A or C raises the ratio. Seed 2 of `−D` reports zero eliminated variables and zero elimination rounds; it also reports 980 extension variables. The statistic is copied as reported, not corrected to resemble neighboring runs.

The corresponding end-of-run `c eliminations:` round counts on seeds 1–5 are default `5,5,5,5,5`, combined `1,1,1,1,1`, +B `1,1,1,1,1`, and −B `7,5,5,4,4`. These establish that the interventions changed realized elimination activity, but do not by themselves establish which round or eliminated variable caused a search-path change.

### Dissecting the elimination group

Kissat starts its allowed additional-clause bound at zero (`tools/src/kissat/src/kimits.c:123-126`) and raises it after a complete elimination round from 0 to 1, then by doubling, up to `eliminatebound` (`eliminate.c:339-366`). Thus `--eliminatebound=0` clamps the maximum, not just the initial value. For the four single-option investigations below, write I=`--eliminateinit=10000`, T=`--eliminateint=10000`, F=`--eliminateeffort=20`, U=`--eliminatebound=0`; their unmodified defaults are 500, 500, 100 and 16 respectively. Each single option is tried alone, then reverted individually from the full combined configuration; to detect interactions within B, each is also reverted from B alone. The invocation is `/tmp/CircuitGap/elimination-sweep.sh` SHA-256 `a5f3c87b744ec237dfa1ecb3c3f7b830663c5bc0d8afd1b3e30cba29ad5213a5`, using the same checked runner and budget as above.

All 60 results in `2026-11-24-CircuitGap-elimination.jsonl` are `sat_verified`. As above, each cell is conflicts / eliminated variables, and the ratio is the paired geometric mean relative to default. `only` changes that single option from default, `combined −` restores it from the combined configuration, and `B −` restores it from group B alone.

| configuration | seed 1 | seed 2 | seed 3 | seed 4 | seed 5 | ratio |
|---|---:|---:|---:|---:|---:|---:|
| only I | 281396 / 1085 | 282670 / 951 | 272090 / 999 | 259447 / 979 | 265967 / 1066 | 1.2781 |
| only T | 271653 / 879 | 286622 / 924 | 321532 / 934 | 285018 / 938 | 296663 / 954 | 1.3705 |
| only F | 335176 / 995 | 259582 / 1051 | 231984 / 854 | 233269 / 782 | 195227 / 812 | 1.1599 |
| only U | 218726 / 1103 | 215261 / 1108 | 240154 / 1053 | 211062 / 1122 | 228122 / 1088 | 1.0445 |
| combined − I | 411850 / 994 | 380521 / 986 | 400004 / 983 | 407742 / 1032 | 357725 / 994 | 1.8363 |
| combined − T | 412174 / 1160 | 301598 / 999 | 405585 / 1175 | 307906 / 1033 | 342487 / 1115 | 1.6476 |
| combined − F | 404544 / 989 | 338662 / 981 | 390544 / 967 | 306379 / 992 | 325842 / 992 | 1.6492 |
| combined − U | 387947 / 989 | 354478 / 981 | 393705 / 967 | 306379 / 992 | 336658 / 992 | 1.6639 |
| B − I | 278196 / 982 | 286241 / 935 | 286794 / 974 | 268236 / 999 | 267759 / 1032 | 1.3023 |
| B − T | 282882 / 945 | 295377 / 894 | 273190 / 917 | 259447 / 979 | 266021 / 950 | 1.2919 |
| B − F | 340777 / 936 | 291024 / 890 | 314786 / 914 | 259447 / 979 | 265815 / 941 | 1.3751 |
| B − U | 293727 / 936 | 299670 / 890 | 294689 / 914 | 259447 / 979 | 265815 / 941 | 1.3251 |

The elimination interval options individually carry the largest isolated effects: T changes all five conflict counts upward, with ratio 1.3705; I also increases all five, ratio 1.2781. Removing either alone from the full combined configuration does **not** recover default behavior (ratios 1.6476 and 1.8363); their effects interact with each other and the rest. F alone has ratio 1.1599, but deleting F from B or from the full combined setting gives exactly the same five conflict counts as B or combined respectively; in these trajectories F adds no observable conflict-count effect once the other options are present. U alone has ratio 1.0445 and its removal from combined changes the ratio only from 1.6492 to 1.6639; this is not evidence that U can never matter.

End-of-run elimination rounds in seed order: only I `2,2,2,1,2`; only T `2,2,2,2,2`; only F `6,6,5,5,5`; only U `5,5,5,5,5`; combined − I `2,2,2,2,2`; combined − T `4,2,4,3,4`; combined − F and combined − U both `1,1,1,1,1`. These counts support a concrete scheduling difference but do not isolate which eliminated clauses or variable order account for the changed search. The results are five-copy conflict counts, not wall-time measurements or a recommendation to change defaults.
