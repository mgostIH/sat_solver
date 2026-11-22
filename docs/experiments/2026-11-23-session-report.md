# Session report: 2026-11-22 evening to 2026-11-23

Covers the work after native factoring's review fixes, up to the stop on 2026-11-23. Main is at `150de6d` at the stop.

## Headline

- **No new default in this stretch.** The default is still the previous one with reason-side bumping (`f64b6b2`, confirmed at z = 3.34). Every candidate below stays opt-in or was dropped.
- **Against kissat on `dev-race`** (292 instances, 20 s, one run): default **219**, `--factor` **232**, kissat **284** (kissat from the earlier run). The session's starting binary scored 184. The same binary scored 204 in one run and 210 in the next, so ±6 is run-to-run noise.
- **Strongest candidate:** all opt-ins together, 50/31/211 in a tick race. A design review found it cannot be confirmed at its current effect, and its gain comes from easy instances.
- **One crash found and fixed:** `--sweep --factor` (`5ddb443`). Every opt-in combination is now in the differential tests.
- **Protocol:** new two-endpoint analysis with valid p-values, implemented in Rust as `sat-bench confirm`. Two design reviews were run. Both blocked runs that would have spent data for little expected information.

## 1. Native factoring

| Step | Result |
|---|---|
| Review fix: the scan cap discarded the best matrix (`cacb27c`) | 1,200-variable clique again removes 25,871 clauses |
| Merge `factor2` as opt-in (`ec51f51`) | 3 conflicts resolved; default trajectory identical; 117 tests |
| Pre-registration (`61cc366`), then screening race (salt 6) | 30/20/242, net +0.034 [−0.021, 0.090], log-ratio bounds [+0.042, +0.088] |
| Confirmation, dev-confirm + dev-control, 100 s, 2 seeds | 43/37 over 224 blocks, z = 0.49, **not promoted**. Solved 160 → 167 (UNSAT 96 → 104) |
| Kissat's own factoring, same 112 instances, same rule | 33/25, z = 0.90; solved 100 → 112 |

- Factoring rewrote the formula on every decisive block (80 of 80). It wins solves on register-allocation, school-timetabling, hamiltonian-cycle, or_randxor and clique families, and is a coin flip on timing elsewhere.
- Per instance, our factoring's wins and losses agree in sign with kissat's (both negative on 11 instances, both positive on 14, opposite on 8).
- **Held-out confirmation:** drafted, then withdrawn after review, before anything was downloaded. Pass probability 2–6% ([plan and review](2026-11-22-factor-heldout-confirmation.md)). The held-out split is untouched.
- **Factoring with elimination:**
  - Kissat's factoring needs elimination: on `9e1daf59` it takes 3.4 s, versus a timeout with `--eliminate=false`.
  - Ours with `--factor --eliminate` was the worst of four arms on 8 probe instances.
  - A kissat-style integration (`--factor-eliminate`) was negative: coverage B −0.049 vs +0.028 for factoring alone on dev-confirm, and 4/16 vs 8/16 probe solves inside the bundle. The code is under tag `exp/factor-eliminate`.
  - The diagnosis lists where our BVE schedule differs from kissat's ([note](2026-11-22-factor-elim.md)).

## 2. Other features

| Feature | Mechanism check | Screening race (dev-race, ticks) | Status |
|---|---|---|---|
| Restart prefix reuse (`--restart-reuse`) | Trail retained on routine restarts: focused 28% → 66%, stable 14% → 69% | 24/30/238, log-ratio bounds [−0.070, +0.002] | Not adopted; tags `exp/restart-reuse`, `exp/restart-counters` |
| Eager subsumption (`--eager-subsume`) | Fires on 1.3–25% of learnt clauses (kissat 1.5–11%) | 37/25/230, net +0.041, log-ratio bounds [+0.023, +0.080] | Merged opt-in (`3f1a537`) |
| All opt-ins together (`--eliminate --probe --substitute --sweep --factor --eager-subsume`) | — | 50/31/211, net +0.065 [−0.010, 0.140] | Opt-in; confirmation is a no-go (below) |
| Same without `--eliminate` | — | 51/35/206, net +0.055 | Opt-in |
| Congruence closure (`--congruence`, AND gates only) | Matches kissat's 98,004 AND merges on `d2b6ef`, which it then solves (1.5 B ticks; the default does not) | Not raced | Work in progress on branch `congruence` (`4320757`), not merged |

Restart measurement: kissat restarted 79,534 times over about 1.4 M conflicts on the 40-case cohort; we restarted 2,200 times. Congruence's remaining gaps: XOR/ITE gates need intermediate proof chains and are not implemented (kissat used them on 4 of the 12 target instances). It only runs at startup, and repeated rescans inflate its work.

## 3. Correctness

- **Crash:** `--sweep --factor` panicked on 5 `dev-race` instances. Sweeping inserted its consequences through the public, external-literal clause API, which remaps literals once factoring creates extension variables. Fixed in `5ddb443`.
  - Regression test added, plus differential configurations combining all opt-ins (with assumptions and incremental use).
  - Afterwards, the full combination ran over all 292 `dev-race` instances: no crash, no wrong answer.
- **Proofs:** DRAT checks with drat-trim passed for factoring, eager subsumption, the factoring/elimination integration, the full bundle, and congruence (php-h7/h8 plus lost-cohort instances).
- **Default trajectory:** checked after every merge against the frozen binary on the four diagnostic instances. Identical each time.

## 4. Measurement and protocol

- **Progress run:** the numbers in the headline, with drift recorded ([progress note](2026-11-22-progress-vs-kissat.md)). Time ratios against kissat from different runs moved 1.19 → 0.96 for the same binary, so they are not comparable and are no longer reported.
- **Protocol amendment** (your choice, then corrected after review):
  - two primary endpoints over (instance, seed) blocks: A, overall block win; B, coverage (solved by one arm only);
  - one-sided family sign-flip randomization p-values, because normal z falsely promoted 16.5% of the time in a sparse-flip example;
  - promote if min(p_A, p_B) ≤ 0.0114 (Holm), plus the gates;
  - estimate power before spending fresh instances.
- **`sat-bench confirm`** (`08f7560`): Rust implementation of that analysis.
  - Replays: reasons promotes (p_A = 0.00077); factor does not (p_A = 0.31, p_B = 0.24).
  - I fixed a fail-open bug: with fewer than 2 families it would have promoted.
  - `sat-bench run` now alternates arm launch order.
- **Bundle design review** ([report](2026-11-23-bundle-design-review.md)): no-go.
  - Every feasible design passes with 2–15% probability; even a coin flip needs about 190 fresh families, and we have 68.
  - The bundle's net wins come from kissat 1–5 s instances (13 of 19); on 5–20 s instances it nets −2 over 71 blocks.
  - It found that `sat-bench confirm` pools the already-screened control slice into the primary tests, infers the seed roster from the observed rows, and does not check instance SHAs or run metadata. The follow-up fix was cancelled at the stop.

## 5. Mistakes and caveats

- I briefed FactorElim to pilot on `dev-confirm`, the confirmation cohort, so it is no longer fresh for factoring/elimination variants. The note discloses which runs used it.
- `sat-bench confirm` must not be used for a decision until the control-pooling and roster issues are fixed.
- UNSAT results in timing runs are unchecked. Proofs were verified only in the dedicated checks listed above.

## 6. State at the stop

- **Main** `150de6d`. Worktrees: main, `../sat_solver-base` (old baseline), `../sat_solver-congruence` (work in progress). Tags: `exp/restart-reuse`, `exp/restart-counters`, `exp/factor-eliminate`.
- **Frozen binaries** in `/tmp/ab-bins/`: `main-ec51f51`, `main-3f1a537`, `main-5ddb443`, `eager-a0762c9`, `restarts-30482aa`. `/tmp` does not survive a reboot.
- **Raw data** in `runs/` (gitignored):
  - `confirm-factor.jsonl`, `kissat-factor-confirmset.jsonl`, `progress-dev-race-2.jsonl`;
  - the race files `race-20261122T*.jsonl`;
  - `factor-elim/`.
- No solver processes running; all agents idle.

## 7. Suggested next steps

1. Fix `sat-bench confirm`: primary endpoints from the confirmation set only, a pinned seed roster, instance SHA checks, and run-metadata checks. Do this before any further confirmation.
2. Strategy: with the fresh families available, the protocol can only promote large effects, on the order of reason bumping's +0.19 net wins per block. Small inprocessing gains on easy instances cannot be confirmed. Two options:
   - target mechanisms expected to move hard instances;
   - make speedups that leave the search trajectory identical. Those need only an identical trajectory and fewer cycles, not an outcome test; the PGO measurement on a quiet machine is still open.
3. Congruence: XOR/ITE gates with proof chains, scheduling during search, rescan cost, then an adversarial review.
4. Align our BVE schedule with kissat's, using the differences listed in the factoring/elimination note. Kissat's `--eliminate=false` timed out on 9 of the 81 lost instances.
5. Delete losing opt-in flags after the next decision round, to avoid bloat.
