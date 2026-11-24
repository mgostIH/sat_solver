# ModeParity: focused/stable scheduling

## Pre-registration

Hypothesis: our doubling tick budget and Kissat's conflict-based focused windows leave the solvers in different modes at the same conflict count. Test whether changing only the window scheduler (keeping local branching, restarts, inprocessing and phase policy) changes outcomes. This is a research branch, not a default promotion.

- Compare `sat-solver-main-8b00cdd`-equivalent default and Kissat 4.0.4 on seed-11 renames of `157c7496` (multiplier-circuits, SAT), `efc0a77b` (termination-analysis, SAT; see [FpcLong](2026-11-24-FpcLong.md)), `0be1e12a` (or_randxor, UNSAT) and `d88c6afc` (battleship, UNSAT), identified by the `dev-race` manifest. Targets: 50k, 200k and 1M conflicts or solve; report switches, stable conflict share, and conflicts/search ticks for up to eight segments. Compare exact common horizons where reachable; distinguish later or earlier terminal rows instead of treating them as matched data.
- Add one opt-in policy implementing Kissat's conflict budgets and previous-focused-ticks stable budget, using local search ticks. Verify the first eight segments (where reached) on the two SAT instances. The intervention changes when an existing restart/mode transition occurs and does not change inference, proof emission, or assumptions.
- Premise: one priority-3 queue job, 13 workers, 120 s per process, default vs opt-in vs Kissat on five renames per instance. Fix the code and then generate all five seeds. Independently check SAT models with `sat-bench`; no UNSAT proof in the timing run (report `unsat_unchecked`). Measure conflicts and elapsed seconds; retain timeouts. Stop after the scheduled comparison and hand a possible broader screen to the director; this small sample is not a promotion gate.

## Rules from source

**Kissat 4.0.4** (`8af8e56f`, all C paths below relative to `tools/src/kissat/src/`). The default `stable=1` alternates; `0` and `2` stay focused and stable, respectively (`options.h:84–85,132,177`; `search.c:45–67`; `mode.c:19–43,186–199`). `start_search` runs after preprocessing and lucky attempts (`search.c:179–195`). The initial focus limit is the current conflict counter plus `modeinit=1000`; the mode-entry `statistics.search_ticks` is saved. Afterwards:

- **Focused → stable:** switch at or above the focused conflict limit. Make the new stable limit `search_ticks_at_switch + (search_ticks_at_switch − focus_entry_search_ticks)`. The stable tick budget is the **actual preceding focused segment's** tick cost, not a global alternating or exponentially growing budget. Each switch resets the mode-entry tick snapshot (`mode.c:69–115,168–199`).
- **Stable → focused:** switch at or above the stable `statistics.search_ticks` limit. Set the new focused conflict limit to the current conflict counter plus `floor(modeint × n × log10(n + 9)^4)`, where `modeint=1000`, `n=(switched + 1)/2` in integer arithmetic after incrementing `switched`, and the first return to focused is `n=1` (`mode.c:87–103,150–165,186–205`; `kimits.c:27–37`). The C expression computes the power as four repeated multiplications, scales in `double`, then truncates to `uint64_t`. The first four focused budgets are 1,000, 1,000, 2,352 and 4,069 conflicts.
- The switch check is in the no-conflict branch, after iteration, model/termination and reduction handling, before restarts and decisions (`search.c:194–223`). Consecutive conflicts can delay a switch, and stable ticks can overshoot in one propagation. The switches do not themselves force a trail backtrack (`mode.c:150–183,201–214`). There is no supported incremental reset policy: `kissat_add` and `kissat_solve` reject a solver that has entered search before (`internal.c:266–268,475–480`; first-search assertion `kimits.c:99–101`).
- The counter is **not** global `ticks` or the `stable_ticks`/`focused_ticks` propagation-only metrics: search propagation adds to `statistics.search_ticks`, and reason-side analysis, minimization and shrinking can also increment it (`propsearch.c:11–32,44–55`; `analyze.c:154–165`; `minimize.c:51–52`; `shrink.c:179–180`). Propagation counts watched-list cache lines and charges selected watch operations (`proplit.h:63–64,90–98,137–148,172–178`).

**Our default** (pinned `8b00cdd`; Rust source below refers to the pre-registration base `b83d05f`, identical solver/harness source). `crates/sat-cli/src/main.rs:100–102,115–117,308–312` selects alternating mode and `mode_init=1000`; `crates/sat-cdcl/src/config.rs:228` is the library baseline's limit. Initial focused mode starts with a zero tick snapshot, then switches at or above `mode_init` **lifetime** conflicts. S1's tick budget is `max(1, search_ticks_at_first_switch)`. Every later switch doubles the previous **budget** with saturation, regardless of mode or window overshoot, and resets the tick origin (`solver.rs:298,364–365,2011–2031`). The subsequent budgets are thus A, 2A, 4A, …, each tested relative to window entry.

`solver.rs:2002–2008` defines the local currency as `stats.ticks − vivify_ticks − probe_ticks − substitute_ticks` (saturating); watch propagation increments `ticks` once per propagated literal and once per unblocked long watch actually reached (`solver.rs:995–1027`). The separate general work counter includes watch visits and analysis costs and is not used by the scheduler (`solver.rs:1104–1105,1165,1239`). Sweep restores the main `ticks` snapshot (`solver/sweep.rs:770,888–891`); default's initial zero origin can include ordinary root propagation outside the main loop. The two currencies are not a constant rescaling.

The local check also waits for a conflict-free propagation, but a due switch drives a forced root restart and is performed by `on_restart` at decision level zero; `RestartPolicy::Never` disables scheduled mode changes. The conflict cap is checked immediately after learning, before the no-conflict switch path, and can cut a window at its nominal boundary (`solver.rs:1632–1709,1916–1933`). Incremental solves retain mode, tick origin, budget and lifetime conflict counter, resetting only the rephase schedule at entry (`solver.rs:807–820,848–861`).

**Intervention.** `--mode kissat` changes only mode window budgeting (`--mode-init` and `--mode-int` default to 1,000): initialize at first entry to search, use absolute conflict limits in focus, then give stable exactly the observed local search ticks from the preceding focused window. Preserve the host's safe switch/restart placement and its state across incremental calls; the reference has no incremental search to imitate. This does not copy Kissat's tick charges, absence of a switch-induced backtrack, or any other search heuristic. Consequently the budget invariants are the parity check, not identical realized stable conflicts, ticks or switch endpoints across different search trajectories.

Scratch diff: `20de5ee45b` (`git show 20de5ee45b`). `RUST_TEST_THREADS=1 cargo test --workspace` passed, including the new scheduler threshold/carry-over unit test and the differential configuration that uses one-conflict budgets.

The phase-sensitive interpretation of `efc0a77b` comes from [FamilyGap's five-copy `--focused-phase-cycle` intervention](2026-11-24-FamilyGap.md#our-interventions): two of five copies solved in 2,184 and 2,696 conflicts, versus time-censored defaults. This experiment leaves that flag **off** in both local arms; it does not test an interaction with constant phases.

## Reproduction

Host: AMD Ryzen 9 9950X (16 physical cores), Linux x86-64, `rustc 1.100.0 (0ef1bc386 2026-11-09)`. The counter traces were run serially (one unlocked solver at a time); the premise timed 13 concurrent workers under the machine queue, so those wall times are exploratory rather than idle-machine benchmarks.

| Executable | SHA-256 |
| --- | --- |
| `/tmp/review-bins/sat-solver-main-8b00cdd` | `269f59eb2f385bd28b2e3cedea2910e2441fa09d957cc45a75e4e8106c39294d` |
| `/tmp/ModeParity/sat-solver-mode-parity` | `912594b7b0effc36fd779422979e5d1fd6b970b3b36b8e176e507d5c26047016` |
| `tools/bin/kissat` (stock, no scratch patch) | `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c` |
| `/tmp/review-bins/sat-scramble-8c7d812` | `1d99c9a30385e326af2dd15660b7eb6dbe6ecca3b0b29c2732267e364075452c` |
| `/tmp/FpcLong/sat-bench-conflicts` | `f3e591c331bfd142c153ca6210517410728b7c58196e26a117802dc35a6904f0` |

`sat-bench-conflicts` is the pre-existing [FpcLong harness build](2026-11-24-FpcLong-premise-sources.patch): the only harness change is to parse the final `c conflicts ` / `c conflicts:` statistic into a JSONL field. A hard timeout may have no final statistic. The rest of the timeout/model-checking path is unchanged.

Commands from the `ModeParity` worktree:

```sh
scratch=/tmp/ModeParity
mkdir -p "$scratch"/{originals,copies,inputs,trace}
cargo build --release -p sat-cli
cp target/release/sat-solver "$scratch/sat-solver-mode-parity"
awk '$1 ~ /^(157c7496|efc0a77b|0be1e12a|d88c6afc)/' \
    benchmarks/sets/dev-race.tsv > "$scratch/input-map.tsv"
while IFS=$'\t' read -r id xz_sha rest; do
  file="benchmarks/gbd/dev-race/$id.cnf.xz"
  test "$(sha256sum "$file" | cut -d' ' -f1)" = "$xz_sha" || exit 1
  xz -dc "$file" > "$scratch/originals/$id.cnf"
  for seed in 24111 24112 24113 24114 24115; do
    name="${id:0:8}-s$seed.cnf"
    /tmp/review-bins/sat-scramble-8c7d812 "$scratch/originals/$id.cnf" "seed=$seed" \
      > "$scratch/copies/$name"
    ln -s "../copies/$name" "$scratch/inputs/$name"
  done
done < "$scratch/input-map.tsv"
sha256sum "$scratch"/copies/*.cnf > "$scratch/copy-shas.txt"

scripts/queue.sh add 3 ModeParity-premise /tmp/FpcLong/sat-bench-conflicts run \
  --solver 'default=/tmp/review-bins/sat-solver-main-8b00cdd {input}' \
  --solver 'mode-kissat=/tmp/ModeParity/sat-solver-mode-parity --mode kissat {input}' \
  --solver "kissat=$PWD/tools/bin/kissat {input}" \
  --instances "$scratch/inputs" --timeout 120 --jobs 13 \
  --out "$scratch/premise.jsonl" --tag ModeParity-premise
```

For the counters, use `file=/tmp/sat-bench-scr/s11/$id.cnf`; `id` is the full dev-race manifest ID. All four files were reproduced byte for byte with `sat-scramble-8c7d812 ".cache/sat-bench/$xz_sha.cnf" seed=11` after confirming that the cached file matched the decompressed manifest input (the scramble header includes the source path). Commands were executed serially with a 300 s backstop per invocation:

```sh
tools/bin/kissat -v -v -s --conflicts="$target" "$file"
"$scratch/sat-solver-mode-parity" --conflicts "$actual" --trace-modes "$file"
"$scratch/sat-solver-mode-parity" --conflicts "$actual" --trace-modes --mode kissat "$file"
/tmp/review-bins/sat-solver-main-8b00cdd --conflicts "$actual" "$file"
```

`target` is the requested reference conflict horizon, `actual` is the count it reports. Stock Kissat's conflict cap can overshoot because it is polled in the no-conflict branch (`search.c:194–219`), and analysis can encounter additional conflicts internally (`analyze.c:542–558`). For equal comparisons use the measured count, not the nominal cap. If local search solves before that count, match near the earlier endpoint with a reduced reference cap; record later terminal counts separately. `-v -v` exposes every completed mode window in the reference's native log (`mode.c:112–144`); `-s` exposes native `search_ticks`, `switched` and `conflicts`. Recover the final partial window by subtraction. The local trace prints cumulative `(conflicts, search ticks)` at boundaries and the endpoint; take successive differences, starting in focus. In the tables, S share is the stable-window conflict count divided by the endpoint's total conflicts. As a control, the traced default was checked against the pinned default's verdict, conflicts and `work-ticks` at the first horizon of each instance.

## Matched conflict horizons

The rows compare mode exposure at the same **actual** conflict count. `C/T` is window conflicts/search ticks in each solver's own units, chronologically F, S, F, S, … . If there are fewer than eight completed windows, the last shown is the partial window at the endpoint. `U` is a conflict-capped UNKNOWN; an unchecked UNSAT claim is not a verified proof. The first horizon controls compare default instrumentation against the pinned binary.

| Instance | Actual C | Solver | Result | Switches | Stable conflicts | First eight windows C/T |
| --- | ---: | --- | --- | ---: | ---: | --- |
| `157c7496` | 10,004 | default | U | 5 | 4,675 (46.7%) | `1001/3643700 1182/3660386 1181/7287868 1314/14595348 3147/29164637 2179/33493340` |
| | 10,004 | Kissat | SAT | 6 | 2,322 (23.2%) | `1002/1400187 1370/1409246 1001/2119210 423/2129305 2352/5739672 529/5753369 3327/16254747` |
| | 10,004 | `--mode kissat` | U | 6 | 4,393 (43.9%) | `1001/3643466 1182/3660386 1001/3386417 554/3419498 2353/42722595 2657/42743973 1256/23339342` |
| `efc0a77b` | 50,000 | default | U | 6 | 19,575 (39.2%) | `1001/10446700 1067/10452555 1778/20895253 4542/41799993 9143/83576942 13966/167155860 18503/217545919` |
| | 50,000 | Kissat | U | 10 | 28,036 (56.1%) | `1001/46197658 1115/46219632 1000/27547052 1025/27665223 2352/76138961 3333/76160574 4070/255931919 12085/255935433` |
| | 50,000 | `--mode kissat` | U | 12 | 26,436 (52.9%) | `1001/10440170 1066/10440215 1000/11521418 1110/11525360 2352/24944811 2505/24944936 4069/51367391 4789/51370351` |
| | 111,560 | default | U | 7 | 70,384 (63.1%) | `1001/10446700 1067/10452555 1778/20895253 4542/41799993 9143/83576942 13966/167155860 29254/334298427 50809/535872890` |
| | 111,560 | Kissat | SAT | 15 | 62,155 (55.7%) | `1001/46197658 1115/46219632 1000/27547052 1025/27665223 2352/76138961 3333/76160574 4070/255931919 12085/255935433` |
| | 111,560 | `--mode kissat` | U | 15 | 62,156 (55.7%) | `1001/10440170 1066/10440215 1000/11521418 1110/11525360 2352/24944811 2505/24944936 4069/51367391 4789/51370351` |
| `0be1e12a` | 50,001 | default | U | 6 | 15,067 (30.1%) | `1001/429933 1069/430882 2182/860440 2149/1720986 5474/3440289 11849/6879588 26277/12997721` |
| | 50,001 | Kissat | U | 12 | 23,073 (46.1%) | `1000/688993 443/691583 1002/1634521 920/1636709 2352/3558933 2208/3560593 4069/7957094 3941/7957417` |
| | 200,000 | default | U | 8 | 75,567 (37.8%) | `1001/429933 1069/430882 2182/860440 2149/1720986 5474/3440289 11849/6879588 27806/13758337 60500/27516276` |
| | 200,000 | Kissat | U | 20 | 92,633 (46.3%) | `1000/688993 443/691583 1002/1634521 920/1636709 2352/3558933 2208/3560593 4069/7957094 3941/7957417` |
| | 609,740 | default | U | 10 | 235,080 (38.6%) | `1001/429933 1069/430882 2182/860440 2149/1720986 5474/3440289 11849/6879588 27806/13758337 60500/27516276` |
| | 609,740 | Kissat | U | 30 | 289,082 (47.4%) | `1000/688993 443/691583 1002/1634521 920/1636709 2352/3558933 2208/3560593 4069/7957094 3941/7957417` |
| `d88c6afc` | 50,001 | default | U | 7 | 15,935 (31.9%) | `1002/157675 703/157830 1698/315491 2676/630738 6385/1262114 11681/2523001 24981/5046141 875/172378` |
| | 50,001 | Kissat | U | 11 | 26,785 (53.6%) | `1000/264612 743/264845 1000/282307 854/282344 2354/919728 2129/920477 4071/9527488 12065/9527499` |
| | 200,000 | default | U | 8 | 53,690 (26.8%) | `1002/157675 703/157830 1698/315491 2676/630738 6385/1262114 11681/2523001 24981/5046141 38630/10091332` |
| | 200,000 | Kissat | U | 20 | 93,291 (46.6%) | `1000/264612 743/264845 1000/282307 854/282344 2354/919728 2129/920477 4071/9527488 12065/9527499` |
| | 993,797 | default | U | 11 | 424,127 (42.7%) | `1002/157675 703/157830 1698/315491 2676/630738 6385/1262114 11681/2523001 24981/5046141 38630/10091332` |
| | 993,797 | Kissat | `unsat_unchecked` | 34 | 561,890 (56.5%) | `1000/264612 743/264845 1000/282307 854/282344 2354/919728 2129/920477 4071/9527488 12065/9527499` |

`0be1e12a` terminal claims were `unsat_unchecked`: default at 609,742 and Kissat at 677,116. The near-earliest-terminal exact comparison uses 609,740 because Kissat overshot the two closer limits. Battleship default still had 11 switches and was UNKNOWN at 1,000,000 conflicts.

Kissat switched more often than our default at every matched horizon here. Stable conflict share was higher in Kissat on both UNSAT instances but **not** consistently on the SAT instances. More frequent stable windows do not imply a larger fraction of conflicts in stable mode.

[Complete extracted trace table](2026-11-24-ModeParity-horizons.tsv) · [Native counter lines and endpoints](2026-11-24-ModeParity-native-counters.txt) · [Input SHA-256s](2026-11-24-ModeParity-inputs.sha256).

### Does the schedule port match?

| Instance / policy | First completed F windows (conflicts) | Excess S ticks over previous F ticks, by pair |
| --- | --- | --- |
| `157c7496` / Kissat | 1,002 / 1,001 / 2,352 / — | 0.65% / 0.48% / 0.24% / — |
| `157c7496` / port | 1,001 / 1,001 / 2,353 / 4,070 | 0.46% / 0.98% / 0.05% / 0.07% |
| `efc0a77b` / Kissat | 1,001 / 1,000 / 2,352 / 4,070 | 0.05% / 0.43% / 0.03% / <0.01% |
| `efc0a77b` / port | 1,001 / 1,000 / 2,352 / 4,069 | <0.01% / 0.03% / <0.01% / 0.01% |

All completed focused windows above meet their common conflict budgets with at most two extra conflicts, and all completed stable windows finish at or just above their preceding focused window's tick count in the host's units. The fourth multiplier focus window is cut short by Kissat finding a model. The default's fourth focus window, by contrast, took 9,171 conflicts on `157c7496` and 29,254 on `efc0a77b`. The port closed much of the gap in aggregate stable exposure on `efc0a77b` (at 111,560 conflicts, 15 switches and 62,156 stable conflicts versus Kissat's 15 and 62,155), but it did not find the model at that horizon. This aggregate match does not imply aligned individual switch points.

After Kissat had solved the multiplier, the two local arms alone reached 50k (8 vs 12 switches, 50.8% vs 30.7% stable) and 200k (10 vs 21, 49.1% vs 41.6% stable). Default eventually found a checked model at 406,266 conflicts and the port at 646,811. On `efc0a77b`, the port found a checked model at 152,897 conflicts while default was still UNKNOWN at 200k. These post-reference rows are not paired with Kissat's early terminal statistics and are not the five-copy premise.

The default `efc0a77b` 1M-conflict attempt hit the 300 s trace backstop before emitting terminal counters. This does not affect the matched results at 50,000 and 111,560.

## Five-copy premise: 120 s cap

Job `3-1795539865175339665-ModeParity-premise` produced [all 60 raw JSONL records](2026-11-24-ModeParity-premise.jsonl). The 20 copy hashes and three solver hashes matched their recorded inputs. `sat-bench-conflicts summarize /tmp/ModeParity/premise.jsonl` found no wrong results, crashes, or disagreements. All SAT rows below are `sat_verified`; all UNSAT rows are `unsat_unchecked` (no proof requested). Each cell is **conflicts / elapsed seconds**; `T` means timeout, with the last reported conflict count, not a solve count. The harness's timeout observation and shutdown can carry elapsed time just above 120 s.

| Instance | Seed | Default | `--mode kissat` | Kissat |
| --- | ---: | ---: | ---: | ---: |
| `0be1e12a` (UNSAT) | 24111 | 849,321 / 8.89 | 1,081,865 / 12.45 | 701,001 / 8.92 |
| | 24112 | 738,801 / 9.62 | 815,407 / 10.09 | 505,258 / 6.40 |
| | 24113 | 829,052 / 11.53 | 1,297,318 / 19.21 | 738,875 / 9.64 |
| | 24114 | 865,788 / 10.21 | 602,037 / 9.55 | 681,257 / 8.35 |
| | 24115 | 631,956 / 7.76 | 916,582 / 10.87 | 465,548 / 6.19 |
| `157c7496` (SAT) | 24111 | 67,022 / 36.39 | 15,224 / 9.50 | 32,597 / 2.73 |
| | 24112 | T 240,768 / 120.01 | T 286,824 / 120.01 | 119,886 / 9.97 |
| | 24113 | T 193,459 / 120.01 | T 296,844 / 120.01 | 10,165 / 0.64 |
| | 24114 | T 420,013 / 120.01 | T 267,640 / 120.01 | 32,692 / 2.97 |
| | 24115 | T 198,691 / 120.01 | 382,525 / 112.67 | 77,407 / 9.09 |
| `d88c6afc` (UNSAT) | 24111 | 1,285,899 / 10.59 | 1,750,136 / 13.71 | 969,849 / 17.44 |
| | 24112 | 1,163,624 / 9.39 | 1,577,644 / 12.53 | 1,118,944 / 19.52 |
| | 24113 | 1,379,160 / 11.29 | 1,425,011 / 11.41 | 968,749 / 16.65 |
| | 24114 | 1,274,256 / 10.61 | 1,345,289 / 10.41 | 1,002,905 / 16.98 |
| | 24115 | 1,353,605 / 10.85 | 1,552,664 / 12.35 | 849,785 / 14.27 |
| `efc0a77b` (SAT) | 24111 | T 130,007 / 120.06 | T 123,163 / 120.06 | 11,151 / 14.45 |
| | 24112 | T 132,011 / 120.05 | T 140,588 / 120.04 | 82,803 / 71.11 |
| | 24113 | T 136,845 / 120.05 | T 169,267 / 120.05 | 4,656 / 5.11 |
| | 24114 | 81,431 / 87.34 | T 139,487 / 120.04 | 4,407 / 6.93 |
| | 24115 | T 130,960 / 120.03 | T 145,195 / 120.04 | 15,373 / 23.46 |

| Group | Default solved / PAR-2 (s) | Port solved / PAR-2 (s) | Kissat solved / PAR-2 (s) |
| --- | ---: | ---: | ---: |
| SAT (10) | 2 / 204.37 | 2 / 204.22 | 10 / 14.65 |
| UNSAT (10, unchecked) | 10 / 10.07 | 10 / 12.26 | 10 / 12.44 |
| Combined (20) | 12 / 107.22 | 12 / 108.24 | 20 / 13.54 |

PAR-2 uses the manifest's expected SAT/UNSAT group and a 240 s penalty per timeout. Across the ten common UNSAT conclusions, port/default geometric mean ratios were **1.18× conflicts** and **1.20× wall time**. The only common SAT solve was multiplier seed 24111: the port used **0.23× conflicts** and **0.26× wall time**. These are exploratory parallel timings.

## Conclusion

**Measured.** The default's exponentially expanding tick budgets give materially fewer mode switches than Kissat (8 vs 20 by 200k on each UNSAT trace). The opt-in schedule matches Kissat's focused conflict budgets and the following stable/preceding focused tick ratios on both SAT traces. Changing that rule changes outcomes, not just counters: on fresh renames it gains multiplier seed 24115, loses termination-analysis seed 24114, and ties overall. Kissat retains the full eight-copy SAT advantage. The port used more conflicts than default on nine of the ten UNSAT copies.

**[INFERENCE]** The schedule is a genuine mechanism difference but does not by itself explain Kissat's SAT advantage here. Matching aggregate exposure can leave individual mode boundaries, the live trail and the resulting search trajectory different. The mixed SAT results and UNSAT regression on these copies do not justify promotion; leave any broad screen to the director. This experiment did not vary forced phases or copy Kissat's no-backtrack switch placement.
