# Eager learnt-clause subsumption

Hypothesis: deleting recently learnt clauses subsumed by a new learnt clause can change the search beneficially on the lost-race instances where Kissat's eager subsumption mattered. The baseline is `46edfbf`, default configuration. The candidate enables `--eager-subsume`; it tests the four latest long learnt clauses, skips live reasons, and proof-logs deletion. Default remains off. Runs were on the Ryzen 9 9950X, at `nice -n 19`, at most four solver processes, using deterministic conflict/work limits rather than wall time. The cohort comprises all 11 instances in `runs/kissat-ablation-lost81.jsonl` for which the default solved and `no-eagersubsume` timed out, and the first six distinct families in `benchmarks/sets/dev-control.tsv`. This is a selected development cohort, not a general sample.

## Mechanism at 50,000 conflicts

Commands: `sat-solver --eager-subsume --conflicts 50000 INPUT` and `kissat -s --conflicts=50000 INPUT`, seed 0. The pinned `tools/bin/kissat` was built without the optional statistic, so the same Kissat 4.0.4 source was rebuilt with `./configure --statistics` (`-O3 -DNDEBUG -DSTATISTICS`) in `/tmp/eager/kissat-src`. Kissat may overshoot the conflict limit slightly. Denominators are our `learnt_clauses + learnt_units` and Kissat's `clauses_learned`; counts include all clause sizes as subsumers.

| GBD hash | Ours subsumed / learnt | Kissat subsumed / learnt |
|---|---:|---:|
| 085b8ebc423dcbd70eceaa04229cf5cd | 3199 / 50000 | 2182 / 49312 |
| 0876c518e5653369e20fb1ee0bb8db40 | 8731 / 50000 | 4722 / 49247 |
| 22df1827e3253fc824cc7ce806d75e0a | 6132 / 50000 | 2439 / 49977 |
| 2a1eb78598e61da31a1d4765c18d026e | 6780 / 50000 | 5669 / 49895 |
| 697c96ac45534726c7dbd96faa11a86a | 4495 / 50000 | 2215 / 49968 |
| 7ca897acf9e18dee55f60a3867fd07d4 | 12467 / 50000 | 2979 / 26626 |
| 8390dca257561c53bf4eb6e158a2285f | 7497 / 50000 | 4237 / 49348 |
| 8a71b6a5e2d32f3ff3b08e91045e7875 | 1947 / 50000 | 1041 / 49099 |
| 938be7a03ff1f4ac3b09faa40f7d12b4 | 4992 / 50000 | 2476 / 48696 |
| 9e1daf592793dc458e74cc4542efd074 | 665 / 50000 | 737 / 49196 |
| c3d8096db125f4bade48cfd0dcf441f3 | 5678 / 50000 | 5177 / 49967 |

The mechanism fires at comparable rates, not far lower: ours 1.3–24.9%, Kissat 1.5–11.4%. The rates are not matched-trajectory comparisons: the solvers learn different clauses and Kissat's conflict count includes conflicts outside its reported learned-clause count. No claim about why the rates differ follows from these counts alone.

## Tick-budget comparison

Commands, with each xz input decompressed to `/tmp/eager/HASH.cnf` first: `sat-solver --tick-limit 5300000000 --seed SEED INPUT` and `sat-solver --eager-subsume --tick-limit 5300000000 --seed SEED INPUT`. Limits are polled between atomic operations, so small overshoots are expected. Table entries are status and work ticks (millions, rounded); `U` means UNKNOWN at the cap, `S` SAT (model checked by CLI), `N` UNSAT **unchecked**. Results use two seeds, not wall time. Raw output is in `/tmp/eager/`.

| Cohort / hash | seed 0 base | seed 0 eager | seed 1 base | seed 1 eager |
|---|---:|---:|---:|---:|
| lost 085b8ebc423dcbd70eceaa04229cf5cd | U 5300 | S 2472 | S 4952 | U 5300 |
| lost 0876c518e5653369e20fb1ee0bb8db40 | U 5300 | U 5300 | U 5300 | U 5300 |
| lost 22df1827e3253fc824cc7ce806d75e0a | U 5300 | U 5300 | U 5300 | S 244 |
| lost 2a1eb78598e61da31a1d4765c18d026e | S 470 | U 5300 | U 5300 | S 1213 |
| lost 697c96ac45534726c7dbd96faa11a86a | U 5300 | U 5300 | U 5300 | S 2319 |
| lost 7ca897acf9e18dee55f60a3867fd07d4 | U 5300 | U 5300 | U 5300 | U 5300 |
| lost 8390dca257561c53bf4eb6e158a2285f | U 5300 | U 5300 | U 5300 | U 5300 |
| lost 8a71b6a5e2d32f3ff3b08e91045e7875 | S 1925 | U 5300 | U 5300 | S 4753 |
| lost 938be7a03ff1f4ac3b09faa40f7d12b4 | S 4218 | U 5300 | U 5300 | S 4324 |
| lost 9e1daf592793dc458e74cc4542efd074 | U 5300 | U 5300 | S 514 | U 5300 |
| lost c3d8096db125f4bade48cfd0dcf441f3 | U 5300 | U 5300 | U 5300 | U 5300 |
| control battleship d89c0f6742978220b2ef27f104913931 | N 6.11 | N 5.22 | N 6.11 | N 5.22 |
| control bounded-model-checking a2c261d05e11ef8a6a53ee5cac718c81 | N 0.286 | N 0.288 | N 0.286 | N 0.288 |
| control brent-equations f0895a5904fb97278b7b54733ee1dabb | S 29.6 | S 873.9 | S 29.6 | S 933.5 |
| control clique-formulas cb2e8b7fada420c5046f587ea754d052 | U 5300 | U 5300 | U 5300 | U 5300 |
| control clustered-random 8d6d41e75736856c5743c56dca635daf | N 1179.5 | N 1050.2 | N 986.8 | N 981.5 |
| control coloring f98c70f0e223de2aefb98a348fa73c44 | N 12.2 | N 8.58 | N 12.2 | N 8.58 |

Lost cohort solved 5/22 baseline versus 6/22 eager; six controls solved 10/12 in each arm. On the controls, brent-equations demonstrates a substantial tick regression despite equal solved counts. Tick accounting includes eager literal scans and deleted-watch cleanup; ticks do not measure wall-clock speed. These small selected-cohort results do not justify changing the default.

## Gates

For seed 13 and `--conflicts 5000`, comparison against `/tmp/ab-bins/main-ec51f51` matched conflicts, decisions, propagations exactly: `65138afdf7eb054be5131f2b0de84369` 5000/17273/2927644; `02066c116dbacc40ec5cca2067db26c0` 5000/36198/782367; `2d0c041c0fe72dc32527bfbf34f63e61` 5000/6375/274044; `a38affaa741c958fc32769d5fe89b06c` 5000/8299/464235.

`target/release/sat-gen php holes=7` and `holes=8`, solved with `--eager-subsume` and binary DRAT output, were both `s VERIFIED` by `tools/bin/drat-trim`; eager deleted 1771 and 7803 clauses respectively. Differential configurations include eager subsumption plus reduction stress, and a unit test exercises the locked-reason exception.

Race arm: `<bin> -q --eager-subsume --tick-limit {ticks} --seed {seed} {input}`. Decision: retain as an opt-in experiment; no promotion based on this cohort.

## Screening race

Tick race on `dev-race` (salt 8, 292 blocks, 69 families, binary `eager-a0762c9`, default vs `--eager-subsume`): 37 wins / 25 losses / 230 ties, net +0.041 per block [−0.005, 0.088], undecided; mean log-ratio bounds [+0.023, +0.080]; 211 vs 214 solved (capped arm counts). Merged opt-in (`3f1a537`) as a candidate for a combined confirmation with other positive-leaning opt-ins.
