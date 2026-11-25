# Three alternative CNF representations: DIP, ULC and conditional autarkies

After [circuit cut transfer](2026-11-25-cut-transfer.md), test whether search can exploit structure the cut pass does not recover. Distinguish (i) a treatment effect within one executable, (ii) additional verified answers over strong Boolean references, and (iii) improvement over the project's existing proof-checked parity/counting routes. The last distinction changes which techniques are worth building.

All runs are development-only, one worker per solver, 13 concurrent workers under `scripts/queue.sh`, Ryzen 9 9950X/Fedora. Rename with polarities kept; use identical ordered input bytes across arms. Timing runs did not write proofs. `sat-bench` verified SAT models against the exact original; the separate proof lane checks canonicalized originals. Raw UNSAT figures below are explicitly `unsat_unchecked` unless separately verified. No default promotion gate or solver patch.

## Dynamic implication-point extensions (DIP)

Hypothesis: introduce and branch on a conjunction seen in conflict graphs, even when static hashing finds no reusable gate. Freeze `xMapleSAT` revision `09844e5bb8383d7a8d4366aee1f77daae785b7d6`. Compare xMapleLCM-DIP `-compute-dip`/`-no-compute-dip` and CaDiCaL-DIP 2.0 `--diplearning=1/0` (same binary within a pair), and unchanged Kissat 4.0.4. Five renamings 6741–6745, 30 s, eleven parents: smallest two each of interval/perfect/edge matching in `dev-hard`, the three hard XOR-chain cut misses, and the author's grid Tseitin 10×10/16×16 controls. The two interval matching parents are also in the author artifact; neither those nor the grids count as novel project coverage. Keep budget and branch policy identical within each toggle. For Maple only, SIGINT at 29.8 s collects termination counters and an UNKNOWN outcome without a crash. Advance only for a repeated checked win on fresh inputs past both off controls and unchanged Kissat, or a verified mechanism hit justifying a separate transfer screen.

| Arm, 55 order-cells each | SAT checked | UNSAT raw | Combined PAR-2 raw (s) |
|---|---:|---:|---:|
| Maple off | 0 | 3 | 57.46 |
| Maple on | 0 | 13 | 48.57 |
| CaDiCaL-DIP off | 1 | 5 | 54.09 |
| CaDiCaL-DIP on | 0 | 17 | 44.44 |
| Kissat | 0 | 4 | 56.02 |

- **Mechanism is real.** `1ba98bb5` goes from 0/5 in all three controls to 5/5 raw in CaDiCaL-DIP (6.25–17.78 s) and 3/5 raw in Maple-on. Original-CNF DRAT verified the first three CaDiCaL-DIP answers. In its completed cells CaDiCaL-DIP created 1,234–2,525 extensions and made 237k–495k extended-variable decisions. Maple-on had nonzero extended decisions on 54/55 runs with captured stats, and reported 65.64 aggregate CPU s computing DIPs. The 16×16 grid had the same 0/5 → 5/5 raw contrast in both on-arms; a sampled Maple proof independently verified.
- **Not new coverage for this project.** The winning XOR-chain parents have complete XOR tables in every clause and no nonlinear residual; all three are already [checked parity positives](2026-11-24-algebra-prize.md) at millisecond scale. None of these DIP results improves on that route. Matching yielded no repeated wins. The one ordinary edge-matching answer came from CaDiCaL-DIP off.
- Proof cap behavior: one Maple XOR-chain refutation hit a monitored 256 MiB budget (`unsat_proof_inconclusive`), terminated with SIGTERM, not `SIGXFSZ`; no hard file-size rlimit and no rerun of that cap. Four checked proofs / five attempted: 75.38 producer + 43.64 checker CPU s, including the inconclusive producer. Missing teardown stats on externally killed cells are not zero.

**Genuinely mixed transfer check.** Rerun no existing case: take all 22 parents in miter, hardware-model-checking, software-verification, termination-analysis, bounded-model-checking, and multiplier families in `dev-hard` with ≤600k clauses, excluding crafted-CEC and known pure parity. Same exact four artifact arms plus Kissat, five fresh parent/order sets, 30 s. Of 550 records, five were verified SAT and 545 unanswered; no raw UNSAT or invalid result. Maple on/off each answered 0/110, CaDiCaL-DIP on/off each answered 1/110 on different cases, and Kissat answered 3/110. The sole gain against the union of the controls was `c5ae0ec4` multiplier order 6741, verified SAT at 24.25 s. No parent met 3/5. Maple still generated and branched on extensions in 90/110 rows and reported 102.64 s computing DIPs. Not an idle switch, but not enough utility to port.

Equal-work diagnosis on order 6741, direct CaDiCaL-DIP with `-c 50000` (actual 50,000–50,004 conflicts): the on-arm made 3,882/99,528 extended-variable decisions on pure `1ba98bb5`, 824/294,263 on 16×16 grid, 4/91,755 on `c5ae0ec4` and 2/103,774 on nonlinear multiplier equivalence `418b8aa4`. On/off CPU at that horizon was 0.36/0.21, 0.21/0.15, 0.88/1.04 and 1.74/1.70 s, respectively. These are named same-work mechanisms, not full-solve ratios or general predictions.

## Aligned unique-literal-clause encoding (ULC)

An exactly-one choice with suitable negated occurrences can be replaced by prefix variables without losing satisfiability. Test coherent grouping versus the same rewrite with each row's literal order shuffled, not just whether extra variables perturb CDCL. Authors' `ulc-cadical` `4e5bd09fbccd61bd6befaf7b7f24649104a8f384` (CaDiCaL 2.1): `--ulc=0`, or `--ulc=1 --ulctype=1 --ulcaligntype=1 --ulcalign=1 --ulcelim=0 --ulcres=0`; only the shuffled arm adds `--ulcshuff=1`. Five renamings 6751–6755, 20 s. Nine real exposed parents from the preceding `dev-wide` ≤50k-clause census, four lowest-hash zero-census controls, and generated PHP(9,8)/(15,14). Record actual dispatch; neither early abort nor alignment failure is a positive application.

| Arm, 75 order-cells each | SAT checked | UNSAT raw | Combined PAR-2 raw (s) |
|---|---:|---:|---:|
| Off | 7 | 10 | 31.95 |
| Aligned | 7 | 25 | 24.67 |
| Shuffled | 7 | 10 | 31.83 |

- FPGA `1890f49a` and register allocation `246afd75` each gained 5/5 over both same-binary controls. All ten independently DRAT-checked. Aligned ordinary solve walls: 0.087–0.217 s and 1.012–1.341 s, respectively. The real cases reencoded 22 rows / 198 auxiliary variables and 16 rows / 160 variables. In separate preprocess-only traces for both parents and PHP(15,14), all 15 aligned/shuffled pairs had identical literal-set rows and auxiliary counts but different literal orders. On PHP(15,14), the aligned arm reported five raw answers while both controls timed out; one aligned proof checked. The positive effect is more than the number of added variables.
- **A faster existing explanation for both real gains:** `scripts/cnf-hint.py --discover` proved all ten same-order inputs by capacity certificates. The first FPGA case took about 0.05 s producer + 0.03 s checker; the other nine each took about 0.10 s total measured with 25 ms polling. Prefer the stronger checked route, not a port based on this gap against older CDCL. A 14-parent extension census on FPGA/register allocation found positive ULC dispatch on all 14; nine already have checked capacity proofs, including the two [known hard register-allocation positives](cnf-plus-allocation.md). Exposure plus successful rewrites is not evidence of speed or added coverage on its own.
- Eleven ULC answer proofs independently verified (ten real, one PHP): 19.85 producer + 25.45 checker CPU s. The follow-up exposure/preprocess/capacity check took 5.63 wall s (4.14 process CPU s), cheaper than farming every eligible family through five full races.

**Compare against current hosts where capacity misses.** On the five remaining FPGA parents, all three old ULC modes plus modern Kissat, modern CaDiCaL and our Rust host returned 5/5 at 20 s. SAT models checked; `34aebb93` UNSAT is `unsat_unchecked` in this follow-up. No additional answer or matched timing cell reached the registered 1.5× and 50 ms improvement over the fastest modern reference. For example aligned ULC took median 2.293 s on `4c89e870`, against 1.327 s for current CaDiCaL; `f257e048` was 7 ms versus Rust's 6 ms. Keep the reencoding insight, but do not port it against this portfolio.

## Conditional autarkies and propagation redundancy (PR)

Test if a small repair-based prepass buys search over both off and probe-only variants. CautiCaL `280f055a0b3361136c874d419b026454ac642ea8`; `--globalpreprocess=0`, `--globalpreprocess=1 --globallearn=0`, `--globalpreprocess=1 --globallearn=1`. Common `--globaltimelim=2 --globalseed=1 --globaltouch=0 --globalrecord=0`. Turn on learning only in the third arm; ordinary propagation conflicts during probing can still be learnt and alter search. Five orders 6761–6765, 20 s internal time, 22 s watchdog; two artifact chessboards, two non-artifact chessboards, two perfect-matching, one edge-matching, one binary PHP and two generated ordinary PHP controls. This is one-shot CNF, not an inference rule under incremental assumptions.

No PR proposals recorded in 100 active cells; no new PR-enabled answers. All three arms reported the same five PHP(9,8) cases as UNSAT (`unsat_unchecked`). Probe-only solved one verified SAT edge-matching order, not a PR effect. CautiCaL's alarm sets a termination flag; the 134 raw `inconsistent` records are narrowly identified native `-t 20` censors (exit 0, no `s` line, no signal and approximately 20 s), not producer crashes or disagreements. Keep the raw records and score them as unanswered. Eight direct preprocessing-only diagnostics used `--globalrecord=1` on four named inputs, under the registered mode and a separately sorted/chronology-off mode; again zero witnessed proposals. This finite test did not exercise PR installation, so it does **not** reject conditional autarkies in general or reproduce the paper's scranfilized-PHP result. Stop without a port. The pinned `dpr-trim` (`2dff40530dbc6ac78e52bfe917f872cb16780418`) verified the artifact's provided hole20 certificate (2,652 PR lemmas) through `sat-bench` canonicalization, not a newly produced proof from the negative screen.

The paper's 30 s preprocessing setting also yielded zero proposals on the supplied hole20 formula and two fresh signed orders (6766/6767), using `-c 0` to isolate production. The prepasses ended in 6.53/9.66/9.76 s rather than timing out. The artifact's shrink implementation never reached an accepted proposal in this lane; a longer general performance run would not establish the paper's mechanism here.

## Time ledger and protocol improvements

| Completed phase | Elapsed | Measured CPU or worker occupancy |
|---|---:|---:|
| Alternative binary builds (two-way make) | 90.48 s | 172.91 process CPU s |
| Initial DIP, 275 solver cells | 618.03 s | 6,456 worker-wall s; 4,677 recorded CPU s is a lower bound |
| Mixed DIP, 550 solver cells | 1,347.71 s | 16,391 worker-wall s; 8,694 recorded CPU s is a lower bound |
| Initial ULC, 225 solver cells | 300.12 s | 3,455 worker-wall s; 278 recorded CPU s is a lower bound |
| Conditional autarkies, 150 solver cells | 285.84 s | 2,749 process CPU s; CPUs drained at the internal timer |
| Additional ULC exposure and capacity checks | 5.63 s | 4.14 CPU s |
| Further ULC vs current hosts, 150 cells | 26.05 s | 83.5 worker-wall / 83.2 recorded CPU s; all returned an answer |

A shell that filters solver stdout is **not** a reliable wait4 accounting endpoint if the watchdog kills the whole process group: it may exit before reaping its solver. CaDiCaL-DIP and ULC raw CPU fields are therefore censored for timeout-heavy arms. Keep worker wall and separate proof/feature CPU measurements; prefer direct launcher `exec` with bounded raw logs and postprocess counters, rather than another pipeline. One DIP queue shell returned exit 2 after a later PR branch edit raced with shell parsing; all its 55 intended solver cells and timings had already been written and were valid, so no rerun. Freeze launcher files for each batch. Another improvement: before queueing a novelty pursuit, compare against existing exact parity/capacity *coverage*, not just native CDCL; then do a cheap actual-dispatch probe. Both would have shortened these screens.

## Reproduction

Root `/tmp/sat-alt-transfer.WypoW6`. `dip-protocol.md`, `ulc-protocol.md`, `pr-protocol.md`, and `ulc-exposure-protocol.md` contain the freezes; per-lane `manifest.tsv` carries original hashes. Source and timer wrappers live in `source/`, receipts in `dip/`, `ulc/`, `pr/`, `ulc-exposure.jsonl`, `dip-proofs.jsonl`, `ulc-proofs-{early,late}.jsonl`, `pr-diagnostics/`. GCC 16.2.1, `./configure && make -j2` on each pinned CaDiCaL branch; Maple reused the pinned prior build. Use `source/materialize.py LANE REPO`, `scripts/queue.sh add 2 LANE-SEED bash ROOT/source/copy.sh ROOT LANE SEED` for each registered order, and `uv run --no-project python ROOT/source/analyze.py LANE` to score existing receipts, not rerun them. `source/prove_alt.py LANE SEED PARENT ARM` produces and independently checks bounded proofs. `source/ulc_exposure.py REPO` reproduces the prepared overlap inspection (depends on the two registered winning inputs).

The mixed screen used `mixed/dip/` and the same original on/off launcher commands; the further FPGA comparison used `source/ulc_modern.sh` and `source/ulc_follow_score.py`. The Rust host in the latter was the `390a459` build pinned in the cut report. The repository was at `f39614f507cc81a9ede5836e84442e17018816ce` at setup; the intervening cut-evidence commit changed only documentation/data. Including the cut lanes, the campaign completed 2,000 screening cells. Proof and diagnostic subprocess counts are separate.

[Compact source and receipts](2026-11-25-unorthodox-cnf-data.tar.xz), SHA-256 `48d66dcbe29e4c4d96b0f675219f25ccb32185162991e0a04955922bfc7575ce`. `BINARIES.sha256` pins the alternative executables; `late-cut/` contains the matched-depth follow-up. The archive excludes bulk CNFs, binaries and proofs. The archived score scripts were exercised on an extracted copy; they do not need to rerun any solver.
