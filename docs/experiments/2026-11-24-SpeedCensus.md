# Speed census — 2026-11-24

Hypothesis: differences in search work, propagation density, and cost per propagation can be separated to prioritize general mechanisms against kissat. Baseline: pinned commit 8c7d812, kissat 4.0.4; 40 dev-race instances, one per labeled family plus the unknown bucket, renamed copy seed 1. Budget: 60 seconds per solver run, one solver process at a time, 2.5 hours total. Correctness: the CLI checks SAT models; UNSAT without checked proof is explicitly unchecked. Stop when at least 30 instances have decomposition and profiles cover the eight largest and four smallest total ratios, with at most three ranked, testable mechanisms.

## Setup and definitions

The panel `/tmp/SpeedCensus/panel.tsv` (SHA-256 `a80b32cf90b3fff5e2d25c6da77d42812c416826cb1163d4567913e847cd7986`) is a convenience sample of 40 development instances, selected because both solvers solved renamed copy 1 previously; it is not representative of all formulas or an estimate of frontier performance. `unknown` is an unlabeled bucket, not a family. The complete hash-to-family/input mapping is included in the accompanying decomposition TSV. Commands below run in `/home/dennis/Desktop/Coding/sat_solver`; all scratch files are on `/tmp`. Hardware: Ryzen 9 9950X, Linux 7.3.4-300.fc45, perf 7.3.4. Runs were sequential, one solver process at a time, **without** the shared benchmark lock, while other workers could be active. Cycles and instructions are user-mode counters, not wall-time speed claims. `perf stat -e cycles:u -- true` worked on this machine.

Pinned binaries, SHA-256:

| Binary | SHA-256 |
|---|---|
| `/tmp/review-bins/sat-solver-8c7d812` | `fef59ed5ef82526feadd9b80af33dc040d3fa7b56eebb016a0109ae4d9a15272` |
| `/tmp/review-bins/sat-scramble-8c7d812` | `1d99c9a30385e326af2dd15660b7eb6dbe6ecca3b0b29c2732267e364075452c` |
| `tools/bin/kissat` 4.0.4, source `8af8e56f174b778aef3aa45af9f739b2a5f492c2` | `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c` |
| `/tmp/SpeedCensus/kissat-metrics/build/kissat` | `2a1c286fd94ac1a678296f4831999d9b5dbac93e496b911f410369daaaa9b633` |

For each row, with `H` the first field and `SHA` the second:

```sh
/tmp/review-bins/sat-scramble-8c7d812 /home/dennis/Desktop/Coding/sat_solver/.cache/sat-bench/$SHA.cnf seed=1 > /tmp/SpeedCensus/copy1/$H.cnf
timeout 60s perf stat -x, -o /tmp/SpeedCensus/stats/$H.ours.perf -e cycles:u,instructions:u,cache-misses:u -- /tmp/review-bins/sat-solver-8c7d812 -n /tmp/SpeedCensus/copy1/$H.cnf
timeout 60s perf stat -x, -o /tmp/SpeedCensus/stats/$H.kissat.perf -e cycles:u,instructions:u,cache-misses:u -- tools/bin/kissat -s /tmp/SpeedCensus/copy1/$H.cnf
```

`-q -s` is rejected by this kissat binary, so the accepted `-s` was used. The Rust CLI validates each SAT model against its input even with `-n` (`crates/sat-cli/src/main.rs:478–496`); the kissat model is checked against the generated input in a separate DIMACS clause evaluator. Neither arm emitted a proof: all UNSAT answers below are **unsat_unchecked**. This agrees with the repository's requirement not to pass unverified UNSAT off as proof-verified evidence.

Kissat's release binary omits `METRIC` counters, including `search_propagations` (`tools/src/kissat/src/statistics.h:284–304`), even with `-s`. To obtain that counter without attributing the instrumented binary's cycles to the pinned binary, copy the same source into scratch, `./configure --metrics && make -j4`, then run `timeout 60s /tmp/SpeedCensus/kissat-metrics/build/kissat -s FILE`. This is GCC `-W -Wall -O3 -DNDEBUG -DMETRICS`; the pinned build uses the same flags without `-DMETRICS`. Counter attribution requires the instrumented and pinned runs to agree on solve status, conflicts and decisions; agreement does not independently prove identical propagation traces.

The chosen denominator is **search** trail entries whose watch lists were processed, including decision literals: Rust's `focused_propagations + stable_propagations` (`solver.rs:1608–1613` and `:977–983`), reference `search_propagations` (`propsearch.c:11–30,35–55`). This deliberately excludes inprocessing propagations, which are included in some printed total-propagation counters; it does not mean that total cycles contain only search work. Conflict counts are also not perfectly identical concepts: kissat can increment its counter for a new on-the-fly conflict in conflict analysis (`analyze.c:542–555`), in addition to a search propagation conflict (`proplit.h:189–195`), whereas ours increments at `solver.rs:1614–1615`. Therefore all factors are algebraic decompositions, not independent causal effects; where preprocessing, model checking, or inprocessing dominate, total cycles divided by search propagations especially is not a propagation-kernel cost. Zero search propagations or conflicts make the respective factors undefined.

For a jointly solved row with nonzero counters and a matching instrumented reference:

```text
(ours cycles / reference cycles)
  = (ours conflicts / reference conflicts)
  * ((ours search propagations / ours conflicts) / (reference search propagations / reference conflicts))
  * ((ours total cycles / ours search propagations) / (reference total cycles / reference search propagations)).
```

The product identity is exact before rounding; geometric means are calculated over the same eligible paired rows, with equal weight per family. Instrumentation mismatch, missing counters, zero denominators, status disagreement, and invalid models are flagged rather than imputed.

## Results

All 40 pairs completed within the 60 s cap: 22 SAT and 18 UNSAT per solver. All 22 kissat SAT models passed the independent checker; ours checks its own model. All 18 UNSAT pairs are **unsat_unchecked**. As a descriptive, shared-load approximation, perf's event-enabled elapsed time gives solved/40 and mean elapsed (equal to PAR-2 because there were no timeouts): ours 40 / 5.505 s, kissat 40 / 5.423 s; SAT 22 / 6.539 s vs 22 / 6.071 s; UNSAT 18 / 4.241 s vs 18 / 4.631 s. These are not locked headline timings or external wall-clock measurements.

All 40 compressed source files `benchmarks/gbd/dev-race/H.cnf.xz` matched the panel SHA-256; `xz -dc` output matched the cache file byte-for-byte. The panel `sha256` is the **compressed** file hash, not the decompressed-content hash. [Data](2026-11-24-SpeedCensus-decomposition.tsv) includes compressed, decompressed and scrambled-copy SHA-256, the per-solver counters, instructions, cache misses, elapsed approximations and flags. Generated CNF uses the absolute input path in its comment line.

Five instrumented kissat trajectories diverged in conflicts and decisions from the pinned build: diagnosis `378a11a9`, miter `8fa68e4a`, oddball-weighing `8f391f2b`, phnf `e7343148` and prime-testing `8b193463`. Their reference search-propagation count in the table is from that divergent metrics run and must **not** be used as the pinned-run value; the two propagation-based factors are omitted. Pinned conflicts and total cycles remain valid as recorded. Agreement of two counters in the other 35 is an eligibility check, not proof of bit-identical traces.

| Group | N | Total cycles × | Conflicts × | Propagations/conflict × | Total cycles/search propagation × |
|---|---:|---:|---:|---:|---:|
| Overall | 35 | 1.033 | 0.966 | 0.981 | 1.091 |
| SAT | 21 | 1.040 | 0.970 | 1.032 | 1.038 |
| UNSAT, unchecked | 14 | 1.024 | 0.958 | 0.908 | 1.176 |

Geometric-mean total-cycle factor is close to one, on this selected panel only. The largest unfavorable geometric-mean factor is total cycles per search propagation, especially on unchecked UNSAT. This does **not** establish slow propagation: the numerator covers everything and search trajectories differ. At `2dcc525c` and `5cf0eee7`, explicit inprocessing and unattributed/allocator samples are substantial; the factor is not meaningful as a search-kernel cost. `bd4d39eb` and `1ea68d00` also have unusually high whole-process/search-propagation ratios and need a phase profile before interpreting them as kernel costs. All conflict and density factors have the scope caveat above.

### Full decomposition

O = ours, K = kissat; G = billion user cycles. Search props K are from the metrics build and are not valid for the pinned trajectory when `metrics_diverged` is set. Full precision and decisions are in the TSV.

| ID | Family | Status | Conflicts O/K | Search props O/K | Cycles O/K (G) | Total × | Conflicts × | Props/conflict × | Cycles/prop × | Flags |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---|
| 7038db78 | bioinformatics | sat | 40,010/49,843 | 5,621,632/9,212,751 | 5.499/8.751 | 0.628 | 0.803 | 0.760 | 1.030 | — |
| f0895a59 | brent-equations | sat | 15,800/10,001 | 7,930,234/14,168,507 | 9.275/8.900 | 1.042 | 1.580 | 0.354 | 1.862 | — |
| 8d6d41e7 | clustered-random | unsat | 270,746/268,995 | 25,133,125/24,866,325 | 37.368/23.963 | 1.559 | 1.007 | 1.004 | 1.543 | unsat_unchecked |
| dac6f7f5 | cover | unsat | 174,851/198,931 | 6,150,970/6,299,780 | 12.076/13.361 | 0.904 | 0.879 | 1.111 | 0.926 | unsat_unchecked |
| 2dcc525c | cryptography | sat | 100/101 | 4,694,338/6,815,118 | 35.231/16.124 | 2.185 | 0.990 | 0.696 | 3.172 | cycles_per_search_prop_not_kernel_cost |
| bd4d39eb | cryptography-cbmc | unsat | 24,807/21,039 | 1,977,986/12,278,815 | 5.545/5.059 | 1.096 | 1.179 | 0.137 | 6.804 | unsat_unchecked |
| 378a11a9 | diagnosis | unsat | 1,400/7,382 | 7,589,492/31,883,546 | 14.940/12.773 | 1.170 | 0.190 | — | — | unsat_unchecked;metrics_diverged |
| 3219f951 | dining-philosophers | unsat | 80,826/62,592 | 19,308,678/15,878,428 | 9.541/8.001 | 1.193 | 1.291 | 0.942 | 0.981 | unsat_unchecked |
| ce9490fd | edge-matching | sat | 45,545/66,538 | 10,701,022/16,706,949 | 7.360/13.144 | 0.560 | 0.684 | 0.936 | 0.874 | — |
| 4c89e870 | fpga-routing | sat | 184,137/28,434 | 89,232,269/17,256,957 | 40.207/5.554 | 7.240 | 6.476 | 0.798 | 1.400 | — |
| bbfed897 | hamiltonian | sat | 336,905/474,250 | 39,625,582/42,110,729 | 78.023/60.207 | 1.296 | 0.710 | 1.325 | 1.377 | — |
| 546f8e06 | hardware-model-checking | sat | 212,290/211,430 | 66,837,611/50,030,617 | 50.139/44.352 | 1.130 | 1.004 | 1.331 | 0.846 | — |
| 072785fd | hgen | sat | 55,010/218,910 | 2,975,086/11,518,702 | 4.062/21.185 | 0.192 | 0.251 | 1.028 | 0.742 | — |
| 291709c4 | matrix-multiplication | sat | 53,714/16,381 | 9,055,449/2,978,889 | 6.940/9.136 | 0.760 | 3.279 | 0.927 | 0.250 | — |
| 5ea9d54e | minimal-superpermutation | sat | 991,591/921,358 | 118,644,056/85,814,474 | 71.535/69.246 | 1.033 | 1.076 | 1.285 | 0.747 | — |
| 8fa68e4a | miter | unsat | 7,577/10,202 | 20,102,008/40,385,058 | 20.609/30.156 | 0.683 | 0.743 | — | — | unsat_unchecked;metrics_diverged |
| dea0f4c1 | mutilated-chessboard | unsat | 584,067/397,147 | 10,941,855/7,548,276 | 37.531/20.963 | 1.790 | 1.471 | 0.986 | 1.235 | unsat_unchecked |
| 8f391f2b | oddball-weighing | unsat | 82,786/100,047 | 11,641,273/52,758,426 | 6.187/7.208 | 0.858 | 0.827 | — | — | unsat_unchecked;metrics_diverged |
| 0be1e12a | or_randxor | unsat | 549,835/654,101 | 36,801,650/34,834,218 | 43.962/43.808 | 1.004 | 0.841 | 1.257 | 0.950 | unsat_unchecked |
| c757e31f | ordering-principle | unsat | 77,634/57,415 | 2,852,908/3,017,818 | 7.427/12.490 | 0.595 | 1.352 | 0.699 | 0.629 | unsat_unchecked |
| 9962b2bc | parity-games | sat | 33,060/15,655 | 11,451,089/8,207,242 | 10.812/6.913 | 1.564 | 2.112 | 0.661 | 1.121 | — |
| e7343148 | phnf | unsat | 33,968/88,614 | 56,072,091/76,390,881 | 22.413/37.079 | 0.604 | 0.383 | — | — | unsat_unchecked;metrics_diverged |
| e5b11161 | planning | sat | 86,044/536,133 | 30,847,469/63,917,250 | 11.123/51.180 | 0.217 | 0.160 | 3.007 | 0.450 | — |
| 8b193463 | prime-testing | sat | 31,579/29,706 | 17,998,667/5,811,662 | 16.468/15.220 | 1.082 | 1.063 | — | — | metrics_diverged |
| bcb2104a | puzzle | unsat | 299,940/413,965 | 46,577,597/56,124,823 | 44.751/52.271 | 0.856 | 0.725 | 1.145 | 1.032 | unsat_unchecked |
| eab89c4c | ramseycube | unsat | 451,695/500,459 | 3,050,151/3,366,171 | 39.112/74.049 | 0.528 | 0.903 | 1.004 | 0.583 | unsat_unchecked |
| 8ae40807 | random | sat | 325,025/509,788 | 8,005,267/12,572,365 | 33.097/49.667 | 0.666 | 0.638 | 0.999 | 1.047 | — |
| f4215829 | random-graph-xorsat | sat | 252,889/101,996 | 16,641,384/7,474,002 | 24.194/7.535 | 3.211 | 2.479 | 0.898 | 1.442 | — |
| 32f9e6d8 | random-modularity | sat | 143,306/250,454 | 31,110,392/51,799,189 | 22.440/33.277 | 0.674 | 0.572 | 1.050 | 1.123 | — |
| 2a1eb785 | rbsat | sat | 356,828/523,710 | 87,038,170/92,536,008 | 41.934/71.755 | 0.584 | 0.681 | 1.380 | 0.621 | — |
| 1ea68d00 | reg-n | unsat | 4,461/6,597 | 189,747/433,573 | 36.537/36.531 | 1.000 | 0.676 | 0.647 | 2.285 | unsat_unchecked |
| 246afd75 | register-allocation | unsat | 209,638/148,578 | 5,119,764/3,992,915 | 10.240/5.795 | 1.767 | 1.411 | 0.909 | 1.378 | unsat_unchecked |
| 8932cf87 | relational-dependencies | unsat | 1,706/4,039 | 28,329/56,104 | 6.865/12.723 | 0.540 | 0.422 | 1.195 | 1.069 | unsat_unchecked |
| 829d75d6 | scheduling | sat | 122,315/101,341 | 158,998,093/135,130,325 | 97.777/58.852 | 1.661 | 1.207 | 0.975 | 1.412 | — |
| 807531fe | software-verification | sat | 3,488/7,332 | 5,498,514/6,216,044 | 12.249/9.761 | 1.255 | 0.476 | 1.859 | 1.419 | — |
| 000a41cd | sorting-networks | sat | 18,468/9,208 | 36,368,633/14,858,182 | 45.669/30.470 | 1.499 | 2.006 | 1.220 | 0.612 | — |
| 5cf0eee7 | termination-analysis | sat | 1,243/1,821 | 16,462,415/23,759,006 | 45.033/25.961 | 1.735 | 0.683 | 1.015 | 2.503 | cycles_per_search_prop_not_kernel_cost |
| 65138afd | test-configuration | unsat | 124,413/176,423 | 53,619,786/68,476,001 | 15.280/19.576 | 0.781 | 0.705 | 1.110 | 0.997 | unsat_unchecked |
| d4e5e0a5 | unknown | sat | 405,759/440,614 | 37,734,306/36,831,013 | 64.508/56.317 | 1.145 | 0.921 | 1.113 | 1.118 | — |
| 2e587b60 | xor-chain | unsat | 729,602/552,922 | 6,919,443/2,265,937 | 18.589/8.873 | 2.095 | 1.320 | 2.314 | 0.686 | unsat_unchecked |

## Self-sample phase census

The 12 instances are the eight largest and four smallest *pinned* total-cycle ratios among all 40 pairs (the five excluded decompositions are not extrema). The scratch command for each selected `H` and solver was:

```sh
timeout 60s perf record -e cycles:u -o /tmp/SpeedCensus/$H.$SOLVER.data --max-size 512M -- COMMAND
perf report -i /tmp/SpeedCensus/$H.$SOLVER.data --stdio --no-children --sort symbol --percent-limit 0 > /tmp/SpeedCensus/stats/$H.$SOLVER.report
perf script -i /tmp/SpeedCensus/$H.$SOLVER.data -F period,ip,sym > /tmp/SpeedCensus/stats/$H.$SOLVER.samples
```

`COMMAND` is the respective `-n FILE` or `-s FILE` invocation above. All 24 profiles completed with matching pinned-run conflicts and decisions; each report recorded zero lost samples. Shares use sample **period** weights rather than raw sample counts. Estimated absolute cycles are that profile's sample share times the corresponding separately measured `perf stat` user cycles; they are estimates, not exact simultaneous phase counters. The complete machine-readable table (including zero shares) is [here](2026-11-24-SpeedCensus-phases.tsv); raw samples, symbol reports, and full outputs are `/tmp/SpeedCensus/stats/` while scratch remains available.

This is flat **self-symbol** attribution, not a complete exclusive time-by-phase profile: `prop` is Rust `Solver::propagate` (also callable by inprocessing), versus kissat `kissat_search_propagate`; `anal` includes identifiable analyze/deduce/minimize/shrink/learn and Rust bump-analysis symbols; `gc` includes identifiable reduction/collect/compaction. The pass groups are symbols named probe, eliminate, subsume, vivify, sweep, kitten (shared), backbone, transitive reduction, congruence, factor, substitute, walk and the shared Rust simplification driver. `parse` is identifiable parsing code, `mixed` is Rust `Solver::search` including inlined conflict work, and `other` retains shared allocators, memory routines, backtracking and unknown symbols. Inlined helpers and allocation costs can land in other groups; zero does not mean a pass did no work. In particular, this setup cannot separate the part of Rust propagation called by preprocessing or all inlined analysis from search. No children are counted, preventing double-counting; rows sum to approximately 100%, modulo rounding.

Each cell below is `group percent / estimated billion user cycles`; groups under 0.005% are omitted. `simplify` is the shared simplification driver, not all preprocessing.

| ID | Family | Selection | Solver | RC | Group: % / Gcycles (zeros omitted) |
|---|---|---|---|---:|---|
| 072785fd | hgen | smallest | ours | 10 | prop 74.09/3.010; anal 6.91/0.281; gc 0.33/0.013; probe 0.03/0.001; elim 0.13/0.005; viv 0.03/0.001; fact 0.03/0.001; walk 0.37/0.015; mixed 14.09/0.573; other 3.99/0.162 |
| 072785fd | hgen | smallest | kissat | 10 | prop 70.56/14.948; anal 15.51/3.286; gc 1.26/0.266; probe 3.59/0.761; viv 1.45/0.307; sweep 0.05/0.011; kitten 2.32/0.492; trans 0.02/0.004; cong 0.01/0.001; fact 0.01/0.001; subst 0.22/0.047; walk 0.53/0.113; other 4.47/0.947 |
| e5b11161 | planning | smallest | ours | 10 | prop 60.84/6.767; anal 2.67/0.297; gc 0.61/0.068; probe 0.12/0.013; elim 0.12/0.013; subs 0.03/0.003; viv 0.02/0.002; sweep 0.06/0.007; cong 0.38/0.042; fact 3.56/0.396; subst 0.26/0.029; walk 0.17/0.019; simplify 2.33/0.260; parse 0.12/0.013; mixed 7.42/0.825; other 21.29/2.369 |
| e5b11161 | planning | smallest | kissat | 10 | prop 49.74/25.456; anal 9.86/5.047; gc 1.41/0.720; probe 6.37/3.259; elim 0.13/0.066; subs 0.86/0.439; viv 2.24/1.146; sweep 0.45/0.232; kitten 6.56/3.356; backbone 0.31/0.158; trans 0.34/0.172; cong 0.15/0.075; fact 2.90/1.484; subst 1.74/0.890; walk 0.12/0.063; parse 0.03/0.017; other 16.81/8.601 |
| eab89c4c | ramseycube | smallest | ours | 20 | prop 85.69/33.515; anal 2.38/0.930; gc 3.48/1.359; probe 0.02/0.009; elim 0.03/0.013; viv 0.02/0.007; fact 0.01/0.002; subst 0.01/0.004; walk 0.10/0.041; simplify 0.06/0.022; parse 0.01/0.003; mixed 6.83/2.671; other 1.37/0.536 |
| eab89c4c | ramseycube | smallest | kissat | 20 | prop 78.12/57.845; anal 4.70/3.480; gc 1.91/1.414; probe 6.91/5.120; subs 2.25/1.666; viv 1.76/1.301; sweep 0.02/0.012; kitten 1.90/1.406; trans 0.01/0.009; fact 0.01/0.006; subst 0.27/0.202; walk 0.07/0.053; other 2.06/1.528 |
| 8932cf87 | relational-dependencies | smallest | ours | 20 | prop 71.98/4.941; gc 4.05/0.278; probe 0.17/0.012; elim 0.79/0.054; subs 0.86/0.059; sweep 0.97/0.067; cong 0.36/0.025; fact 0.16/0.011; subst 0.18/0.013; simplify 4.71/0.323; parse 2.42/0.166; mixed 0.14/0.010; other 13.21/0.907 |
| 8932cf87 | relational-dependencies | smallest | kissat | 20 | prop 76.54/9.738; anal 0.24/0.030; gc 0.02/0.003; probe 9.91/1.261; subs 0.01/0.001; viv 1.24/0.158; backbone 0.03/0.004; trans 0.10/0.013; cong 0.29/0.037; fact 0.33/0.042; subst 2.09/0.266; walk 0.80/0.101; parse 0.79/0.100; other 7.61/0.969 |
| 4c89e870 | fpga-routing | largest | ours | 10 | prop 67.50/27.139; anal 9.37/3.769; gc 0.30/0.119; probe 0.06/0.025; elim 0.11/0.043; viv 0.02/0.007; sweep 0.02/0.008; cong 0.06/0.025; fact 1.95/0.783; subst 0.06/0.023; walk 0.26/0.106; simplify 0.16/0.066; parse 0.03/0.013; mixed 13.48/5.420; other 6.62/2.662 |
| 4c89e870 | fpga-routing | largest | kissat | 10 | prop 51.00/2.833; anal 17.57/0.976; gc 0.67/0.037; probe 3.94/0.219; elim 0.19/0.010; subs 0.10/0.006; viv 1.30/0.072; sweep 0.56/0.031; kitten 3.65/0.203; backbone 1.35/0.075; trans 0.71/0.039; cong 0.19/0.011; fact 4.67/0.259; subst 1.02/0.057; walk 0.61/0.034; parse 0.09/0.005; other 12.39/0.688 |
| f4215829 | random-graph-xorsat | largest | ours | 10 | prop 77.93/18.855; anal 5.95/1.440; gc 0.67/0.161; probe 0.01/0.001; elim 0.08/0.019; viv 0.01/0.002; fact 0.03/0.006; subst 0.01/0.004; walk 0.35/0.085; simplify 0.02/0.005; mixed 11.93/2.885; other 3.01/0.729 |
| f4215829 | random-graph-xorsat | largest | kissat | 10 | prop 57.24/4.313; anal 21.16/1.595; gc 0.59/0.045; probe 5.42/0.408; elim 0.02/0.001; subs 0.09/0.007; viv 1.60/0.120; sweep 0.37/0.028; kitten 7.16/0.539; trans 0.02/0.001; cong 0.02/0.001; fact 0.22/0.017; subst 0.31/0.023; walk 0.39/0.030; parse 0.01/0.001; other 5.39/0.406 |
| 2dcc525c | cryptography | largest | ours | 10 | prop 25.28/8.905; anal 1.88/0.663; gc 0.34/0.119; probe 0.07/0.025; elim 5.44/1.916; subs 0.12/0.041; sweep 0.18/0.065; cong 6.25/2.203; fact 16.55/5.830; subst 0.30/0.104; simplify 7.10/2.500; parse 0.38/0.133; mixed 5.23/1.843; other 30.89/10.885 |
| 2dcc525c | cryptography | largest | kissat | 10 | prop 50.80/8.191; anal 13.83/2.229; gc 1.10/0.177; probe 0.67/0.108; subs 0.36/0.058; sweep 0.14/0.023; kitten 0.33/0.054; backbone 0.16/0.026; cong 3.54/0.571; subst 4.78/0.771; parse 0.89/0.143; other 23.40/3.774 |
| 2e587b60 | xor-chain | largest | ours | 20 | prop 71.85/13.357; anal 4.73/0.880; gc 4.88/0.907; probe 0.03/0.005; elim 0.02/0.004; viv 0.02/0.004; cong 0.01/0.002; subst 0.02/0.004; walk 0.23/0.042; mixed 14.87/2.765; other 3.33/0.620 |
| 2e587b60 | xor-chain | largest | kissat | 20 | prop 56.19/4.986; anal 24.21/2.148; gc 4.53/0.402; probe 3.52/0.312; subs 0.32/0.029; viv 2.91/0.258; sweep 0.01/0.001; kitten 1.30/0.115; fact 0.03/0.003; subst 0.38/0.034; walk 0.18/0.016; other 6.41/0.569 |
| dea0f4c1 | mutilated-chessboard | largest | ours | 20 | prop 80.77/30.315; anal 3.71/1.391; gc 2.17/0.816; probe 0.01/0.005; elim 0.08/0.029; viv 0.04/0.016; walk 0.34/0.128; mixed 10.26/3.852; other 2.60/0.975 |
| dea0f4c1 | mutilated-chessboard | largest | kissat | 20 | prop 71.21/14.928; anal 15.48/3.245; gc 1.85/0.389; probe 3.99/0.836; elim 0.01/0.001; subs 0.05/0.010; viv 1.40/0.292; sweep 0.03/0.006; kitten 0.84/0.176; backbone 0.01/0.001; trans 0.02/0.004; fact 0.05/0.010; subst 0.25/0.052; walk 0.46/0.095; other 4.37/0.916 |
| 246afd75 | register-allocation | largest | ours | 20 | prop 62.85/6.436; anal 10.12/1.036; gc 1.74/0.178; probe 0.04/0.004; elim 0.01/0.001; viv 0.02/0.003; fact 0.02/0.002; subst 0.03/0.003; walk 0.31/0.032; mixed 21.21/2.172; other 3.65/0.374 |
| 246afd75 | register-allocation | largest | kissat | 20 | prop 58.49/3.389; anal 26.07/1.511; gc 2.16/0.125; probe 2.92/0.169; subs 0.04/0.002; viv 1.52/0.088; sweep 0.17/0.010; kitten 3.10/0.180; backbone 0.04/0.002; fact 0.02/0.001; subst 0.21/0.012; walk 0.28/0.016; other 4.98/0.288 |
| 5cf0eee7 | termination-analysis | largest | ours | 10 | prop 37.52/16.897; anal 0.30/0.136; gc 0.43/0.194; probe 0.24/0.108; elim 1.36/0.611; subs 0.18/0.083; sweep 0.13/0.060; cong 5.65/2.545; fact 16.55/7.452; subst 0.87/0.392; simplify 7.29/3.282; parse 0.25/0.110; mixed 1.17/0.529; other 28.06/12.635 |
| 5cf0eee7 | termination-analysis | largest | kissat | 10 | prop 58.24/15.121; anal 3.38/0.878; gc 0.61/0.158; probe 1.70/0.441; elim 0.01/0.003; subs 0.26/0.067; sweep 0.11/0.029; kitten 0.22/0.058; backbone 0.18/0.045; cong 3.12/0.809; subst 6.41/1.663; parse 0.57/0.148; other 25.20/6.541 |
| 829d75d6 | scheduling | largest | ours | 10 | prop 61.14/59.780; anal 8.83/8.634; gc 0.19/0.187; probe 0.13/0.127; elim 0.91/0.887; subs 0.03/0.025; sweep 0.02/0.020; cong 0.58/0.563; fact 2.09/2.041; subst 0.78/0.759; walk 0.19/0.187; simplify 0.94/0.915; parse 0.03/0.027; mixed 9.94/9.722; other 14.22/13.901 |
| 829d75d6 | scheduling | largest | kissat | 10 | prop 53.77/31.642; anal 5.89/3.468; gc 0.38/0.226; probe 5.87/3.457; elim 0.37/0.215; subs 0.98/0.576; viv 0.68/0.400; sweep 0.24/0.141; kitten 2.51/1.480; backbone 3.52/2.074; trans 1.36/0.798; cong 0.62/0.366; fact 2.26/1.327; subst 4.38/2.580; walk 0.34/0.202; parse 0.08/0.049; other 16.74/9.850 |

## Ranked mechanisms and confirming tests

These are [INFERENCE] priorities, not established causes or promotion claims. One renamed copy per family cannot establish generality; follow the project's five-renamed-copy premise checks and ablate kissat before building. Include SAT model checks and label UNSAT unchecked until proof checked.

1. **Avoid costly unproductive inprocessing work.** The whole-process/search-propagation factor is 3.172 on cryptography and 2.503 on termination-analysis, although ours performs fewer search propagations. Rust factor symbols alone are 16.55% / 5.830 G and 16.55% / 7.452 G respectively; kissat's identifiable factor symbol is absent in those profiles. Ours reports `factor_variables` 0 and 7 while removing 7,632 and 9,302 clauses, respectively; that does not establish that factoring had no beneficial effects. Shared `try_simplify_round` and allocator samples are substantial but cannot be assigned solely to factoring. Source: Rust `solver/factor.rs`, `solver.rs` simplification call site; kissat `factor.c` and its scheduling/options. **Cheap test:** on five new renamed copies of each, ablate one pass at a time from each full default (`--no-factor` ours, `--factor=0` kissat, then analogous elimination/congruence options); compare conflicts, decisions, search propagations, pass work/effects, user cycles and symbols. Include a fixed-conflict snapshot as well as solved runs. If omitted factoring changes search, distinguish changed search from saved pass time and avoid assuming equal trajectories.

2. **Propagation memory traffic: binary watch density, cursor and prefetch.** Ours stores two u32 words per watch, even binary (`solver.rs:41–74`); kissat packs a binary watch in one u32 and a long watch in two (`watch.h:18–44`, `proplit.h:71–99`). Both use blocker literals and a word arena; ours uses a two-word header (`clause_db.rs:1,36,87–110`), kissat's long clause has metadata, searched position and size before literals (`clause.h:19–36`). Kissat prefetches the newly assigned literal's watch list (`inlineassign.h:15–20`); our assignment path has no corresponding prefetch (`solver.rs:897–905`). Kissat scans from a saved cursor (`proplit.h:114–145`); our optional cursor is default off and only applies at length 16+ (`config.rs:258`, `clause_db.rs:38–39`, `solver.rs:1016–1049`). On fpga-routing, random-graph-xorsat and scheduling, identifiable propagation accounts for 67.50%, 77.93% and 61.14% of ours respectively, and whole-process/search-propagation ratios are 1.400, 1.442 and 1.412. Different work and shared/inlined functions prevent attributing those ratios to any one layout. **Cheap tests:** first compare pinned default with existing `--watch-saved-position` on five renamed copies, tracking `watch_replacement_probes`, counts, cycles and profiles; then a small proof/trajectory-identical binary-watch or prefetch experiment on fixed-conflict runs, using user instructions, cycles, cache misses and matching decisions/conflicts/proof bytes. Prior [PropSpeed](2026-11-23-PropSpeed.md) discarded two other layout/reuse tweaks; this is not evidence those tweaks work.

3. **Search trajectory, clause retention and restarts.** The largest ratio, fpga-routing 7.240, includes 6.476× as many conflicts and 5.171× as many search propagations; random-graph-xorsat has 2.479× conflicts. Conversely hgen and planning have conflict ratios 0.251 and 0.160, so a single favored heuristic is not established. Our `reduce_db` permanently protects tier-1 clauses and deletes half of eligible candidates (`solver.rs:2240–2282`); kissat ages `used`, uses dynamically selected tiers and a varying deletion fraction (`reduce.c:62–85,102–115`, `tiers.c:7–32`). Both implement restart trail reuse (`solver.rs:2205` and `restart.c:53–105`); claiming ours lacks it would be wrong. **Cheap test:** on five renamed copies of the two outliers and the two counterexamples, ablate kissat reduction and restart separately (`--reduce=0`, `--restart=0`), then compare trajectories at common conflict milestones: decisions, search propagations/conflict, retained/deleted learnt clauses, restarts, watch traffic and solve status. Check other mechanisms if neither reproduces the gap; a changed outcome alone is not causal proof.

## Decision and limitations

Continue with counter-guided pass ablation and propagation-layout microbenchmarks, not a default change. The stop criterion is met for numerical coverage (35 valid decompositions, 12 paired profiles), but the symbol census is only a lower-bound attribution by phase, and five reference metrics trajectories diverged. No solver code or inference rule was changed, no proof verification was done, and no held-out set or multi-copy generalization was claimed.
