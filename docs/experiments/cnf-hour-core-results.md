# Direct CNF binary minimization — 2026-11-24

**Decision:** Retain `--binary-minimize` as a narrow experimental opt-in; do not change the default. Only the selected Costas case met both [frozen confirmation cuts](2026-11-24-cnf-hour.md#arm-freeze-2248-cet). No coverage gain on either panel, and the candidate regressed on transfer and on two of the three selected confirmation cases. This is evidence on these formulas, not a family-wide recommendation.

## 3 s mixed-panel screen

The [native DIMACS panel](cnf-hour-panel.md) was frozen before timing. All 756 registered cells are present: six arms on 25 discovery and 17 disjoint transfer cases, each original plus polarity-preserving orders 2601/2602. There were 13 workers, repeat 0, one run per cell. We matched every record to the frozen case, copy, input path, dimensions and SHA-256, checked its executable/command and confirmed no parse warnings, invalid answers, crashes or claim/label disagreements. The main comparison toggles one flag on the same binary; the twin has the identical off command. `stock` is separately built; references use Kissat `-q` and CaDiCaL `--modelalllits=true -q`. The latter flag ensures a full witness for the checker.

`S/U/T` are model-verified SAT cells, proof-free UNSAT claims, and timeouts. Separate replay certified all case-orders in `U` below; it did not independently recheck each arm's proof or change the recorded verdicts/times. PAR-2 is average elapsed solver wall (launch through exit/model output, not external checks), with every timed-out cell charged 6 s. SAT/UNSAT columns stratify by the frozen curator label, including censored rows.

| Split | Arm | S / U / T | PAR-2 all / SAT / UNSAT (s) | Solver wall / CPU (worker s) |
|---|---|---:|---:|---:|
| Discovery | off | 48 / 12 / 15 | 1.330 / 1.080 / 2.121 | 54.76 / 54.45 |
| | twin | 48 / 12 / 15 | 1.328 / 1.078 / 2.121 | 54.67 / 54.36 |
| | binary | 48 / 12 / 15 | 1.324 / 1.074 / 2.114 | 54.30 / 54.00 |
| | stock | 48 / 12 / 15 | 1.328 / 1.077 / 2.122 | 54.66 / 54.39 |
| | Kissat 4.0.4 | 48 / 12 / 15 | 1.299 / 1.041 / 2.115 | 52.46 / 52.16 |
| | CaDiCaL 3.1.0 | 48 / 12 / 15 | 1.276 / 1.017 / 2.096 | 50.72 / 50.44 |
| Transfer | off | 23 / 15 / 13 | 1.702 / 1.022 / 2.468 | 47.85 / 47.64 |
| | twin | 23 / 15 / 13 | 1.702 / 1.021 / 2.467 | 47.81 / 47.56 |
| | binary | 23 / 15 / 13 | 1.715 / 1.009 / 2.509 | 48.47 / 48.24 |
| | stock | 23 / 15 / 13 | 1.703 / 1.021 / 2.470 | 47.87 / 47.64 |
| | Kissat 4.0.4 | 20 / 15 / 16 | 2.163 / 1.808 / 2.563 | 62.35 / 62.05 |
| | CaDiCaL 3.1.0 | 21 / 15 / 15 | 1.946 / 1.447 / 2.509 | 54.30 / 54.04 |

Discovery denominators per arm: 75 cells (57 SAT, 18 UNSAT); all six arms decided the same 20/25 on each order. Transfer: 51 cells (27 SAT, 24 UNSAT); on/off/twin/stock decided the same 13/13/12 across original/2601/2602. Reference counts were 11/12/12 for Kissat and 12/12/12 for CaDiCaL. The only cross-arm coverage differences were SAT `t07` original and 2601 (both references time out), and `t14` original (only Kissat times out); `t07` order 2602 times out in all arms. This is coverage on a small chosen panel, not general reference-solver superiority or equivalent runtimes.

Binary/off median paired wall on jointly decided cells was 1.011 discovery and 0.993 transfer; twin/off was 1.000 and 0.998. Discovery gains such as Costas `d18` 2601 (0.541→0.243 s) coexist with losses on its 2602 order (0.221→0.406 s). On transfer, original Hamiltonian `t07` saved 1.050 s but three same-case losses include `t14` 2601 (0.252→0.769 s), quasigroup `t10` 2601 (1.142→1.635 s) and van der Waerden `t16` original (0.084→0.283 s). The minimization counter was positive in 56/75 discovery and 43/51 transfer cells; counts reflect different search horizons, including timeouts, not speed. With 13 workers, launcher/load/scheduling noise and millisecond-scale cases limit fine time comparisons. Both copies of a source case are correlated with the original; neither instances nor copies are independent draws from a broad population.

The six locked screen batches took 57.93 s summed elapsed, distinct from 630.24 solver-worker wall s and 626.98 solver CPU s. Neither is PAR-2.

## Signed single-worker confirmation

Exactly 45 cells on the five fresh signed `sat-scramble` permutations 2611–2615 of `d18`, `d20`, `d23`, rotating arm order, same 3 s cap. No timeouts. Each family denominator is one frozen source case × five orders. The gate required **both** lower summed PAR-2 and median paired binary/off wall ≤0.90. Off and twin had identical work ticks on every order.

| Source case | Status per arm | PAR-2 sum: off / twin / binary (s) | Median wall: binary/off; twin/off | Binary faster | Gate |
|---|---|---:|---:|---:|---|
| Costas `d18` | 5 verified SAT | 1.760 / 1.763 / 1.615 | 0.796; 1.012 | 3/5 | Pass |
| Chessboard tiling `d20` | 5 UNSAT claims, all orders proof-checked | 1.600 / 1.594 / 1.900 | 1.196; 0.998 | 1/5 | Fail |
| Model RB `d23` | 5 verified SAT | 0.744 / 0.749 / 1.722 | 1.848; 1.011 | 0/5 | Fail |

For Costas the sum improved 8.2%, with median work-tick ratio 0.809 and a worst order roughly 1.92× slower. It is a search-trajectory change, not a per-operation speed gain. Across all 15 case-orders per arm the counts were 10 verified SAT and five UNSAT claims. Mean PAR-2 all/SAT/UNSAT was 0.274/0.250/0.320 s off, 0.274/0.251/0.319 s twin, and 0.349/0.334/0.380 s binary. Confirmation used 13.45 worker wall s and 13.36 CPU s; the logged first-to-last completion span was 13.00 s (not full job elapsed).

## Independent correctness and receipts

- The candidate proof run matched **all 32 timed UNSAT case-order obligations by exact path and SHA-256**: 12 discovery, 15 transfer, five signed `d20` confirmations. The harness parsed each exact CNF, wrote canonical DIMACS for DRAT checking and verified all 32. Solver deadline 15 s, checker 120 s, ten workers. 12.63 s elapsed; 9.82 solver-worker wall s and 36.00 checker-worker wall s. The replay produced no proof failures/inconclusive/timeouts; no proof time was used in race scores.
- On 29 generated development inputs (not the panel), the candidate and Kissat each produced 16 verified models, 12 verified UNSAT proofs and one timeout, with identical per-input outcomes. This is a correctness smoke, not tuning or comparative timing evidence.
- Compact raw [timings](cnf-hour-core-timings.tsv) (141 inputs, 801 cells) store each arm as `S|U|T:wall_s:user_s:system_s:work_ticks:binary_minimized_literals` with `:` delimiters and empty fields for unavailable counters or absent arms. [Proof receipts](cnf-hour-core-proofs.tsv) include separate solver/checker timings for all 32 linked and 58 generated replay cells. Full logs: `/dev/shm/cnf-hour/races/cnfh-*.jsonl`, `/dev/shm/cnf-hour/{link-proof,devproof}.jsonl`; linked replay SHA-256 `166f46a4d525ca9574ed48f7264597dd4fb28a381e3e1fc11e15546f630a616c`, generated `172042704760dceedbc52f91c2cd1fedf4eb8b5b16dd6f0fdbd45f4f9b788be4`.
- Executable SHA-256s: `minimize` `b9551b8275d40e342de28f00dd0ba8503732ed5f299641a9632248f1d031f5c9`; stock `b0ddf49250e990e00882bd1b1cf1e08924a92e9e4b3cf01b4c568f8c35d459fa`; Kissat `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c`; CaDiCaL `702e0a9bc33d5cb40df8b4c1c6979b729c33fcd3fdcc67c36258a0921f9fad04`; `sat-bench` `04c42e3fe7cf237b56d342881a03abe69f0a65b01421776418255ae73a46fefc`; `drat-trim` `b85e025e00784cce12619c02c003191ec0586c782fca9c302e2fe50fb9cd2ac4`.

## Input binding and historical throughput check

`scripts/cnf-hour-fetch.py PANEL --verify --verify-runs RUN.jsonl ...` matches
each screen record's split, order and case to its published input SHA-256;
it is a panel-specific check, not the general promotion gate. A fresh
fetch reproduced all 126 CNFs and eight blind/status manifests, and all
756 screen records matched. Independently re-running `sat-scramble` from
the published original with `flip=1`, seeds 2611–2615, reproduced the 15
signed confirmation inputs in the timing receipt.

The separate prefix/rank throughput checks use four already selected GBD
development inputs × five orders (`s11`–`s14`, `s1000`), not the linked
panel. Their [full path and SHA-256 pins](cnf-hour-throughput-inputs.tsv)
were regenerated from the four compressed source hashes in
[`dev-race.tsv`](../../benchmarks/sets/dev-race.tsv). To reproduce input
bytes, pass `.cache/sat-bench/<compressed-sha256>.cnf` as the relative
input argument to `sat-scramble seed=N flip=0`; the argument appears in
the provenance comment. The [throughput runner](cnf-hour-throughput.py)
preflights all 20 exact files before any launch and records attained
conflicts, rejecting `UNKNOWN` below 5,000.

Historical prefix/rank timing receipts lacked a separate attained-count
column; `duration_time` was zero in all 360 historical rows and is not
usable. An untimed one-worker replay verified each distinct binary/input
once (40 pairs per experiment). All returned `UNKNOWN` at exactly 5,000
conflicts, and normalized stdout digests matched every original repeat
and twin. [Replay receipt](cnf-hour-throughput-horizons.tsv): 80 cells,
13.18 s prefix and 13.11 s rank elapsed; no perf timing was repeated.
This establishes the historical fixed-horizon trajectories, not an
independent SAT/UNSAT result.

The historical median paired candidate/base wrapper-wall and user-cycle
ratios were 0.9991 / 1.0035 (prefix; twin 1.0028 / 1.0004) and
0.9831 / 0.9822 (rank; twin 0.9984 / 0.9997). Neither met the predeclared
2% improvement on both measures. The full raw receipts are
`/dev/shm/cnf-hour/prefix.jsonl` (SHA-256
`92f1cc5808b7c5b1240f237fffa686a9817791293810ffb72f2fc8e5a95f1341`)
and `/dev/shm/cnf-hour/rank.jsonl` (SHA-256
`cce5f62a553231d9f979746632d937595e60b656bf17786fe30b8c7d88288ce7`).
