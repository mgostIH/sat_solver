# Project review, 2026-11-23

Reviewer's assessment of the first working day (2026-11-22 12:30 to 2026-11-23 00:16, main at `639b3b3`), written to redirect agent effort. The stated goal is **a fast SAT solver that explores techniques that may be unexplored**. Sources: every note in `docs/experiments/`, `docs/research-directions.md`, `docs/literature/`, the code in `crates/sat-cdcl`, the raw records in `runs/`, and the fresh measurements in section 3. Reviewer extrapolation is marked `[INFERENCE]`.

## 1. Verdict

1. **The day produced a sound, well-instrumented kissat-style solver and no step toward the goal's second half.** All 33 solver commits re-implement kissat 4.0.4 features. Novel techniques, GPU work, SDCL/PR, symmetry, XOR reasoning, the IPASIR C ABI and concolic workloads received zero commits.
2. **The scoreboard overstates the remaining gap, and the default understates the solver.** `dev-race` is selected by kissat's own runtime, so kissat is the ceiling by construction (291/292). On it, CaDiCaL 3.1.0 solves 242, plain kissat 230, our default 219, and our solver with every existing flag enabled **245**. The host is already in CaDiCaL's range on coverage at 20 s. It is not on time: 1.8× slower than CaDiCaL on commonly solved SAT instances, 1.17× on UNSAT.
3. **The decision protocol cannot promote the kind of change the project was making.** 26 solved instances (+12%) and one entire family (ordering-principle, 8/8 in under 1 s instead of 3–4 timeouts) sit behind opt-in flags. Since 17:24 on day 1 exactly one default changed.
4. **Run-to-run "noise" disappears on an idle machine.** The default solver's two runs over 292 instances had 0 status flips and a 1.03–1.05 time ratio. The notes report 6 flips between two runs of one binary, taken while several agents were running solver experiments `[INFERENCE: load; neighbouring notes state a shared machine]`.
5. **Redirect:** freeze host parity after one short promotion sprint; move the majority of effort to novel techniques evaluated on instances kissat does *not* solve, on a strong host first; start the incremental/concolic workload; give the GPU one decisive kill test.

## 2. What the day consisted of

| Quantity | Value | Source |
|---|---|---|
| Elapsed | 11 h 46 min, 102 commits (82 non-merge) | `git log` |
| Non-merge commits by kind | 33 solver, 22 harness/benchmark, 27 docs/papers | commit subjects |
| Solver code | 7.8k lines in `sat-cdcl/src` (306 KB); `solver.rs` 2,583 lines | `wc` |
| Experiment notes | 34 files, 48k words | `wc -w docs/experiments/*.md` |
| Recorded solver compute | ≈155 core-hours of a possible ≈188 (16 cores × 11.75 h) | `wall_seconds` summed over `runs/*.jsonl`, `race-cache.jsonl` excluded |
| Kissat features implemented | 15: modes/target phases/rephasing/walk, subsumption, vivification, shrinking, tiers, probing, substitution, saved-position watches, BVE, sweeping ×3 + kitten, VMTF, reason bumping, kissat restarts, factoring, eager subsumption (+ AND-gate congruence on a branch) | notes, `--help` |
| Of those, on by default | 6: C1, subsumption, vivification, shrinking, tiers, reason bumping | `Config` |
| Novel / GPU / incremental work | 0 commits | `git log` |
| Wrong answers | 0 in every recorded run | `summarize`, notes |

Where the 155 core-hours went:

| Purpose | Core-hours | Decisions it produced |
|---|---:|---|
| Fixed 3-seed A/Bs on `dev` (100 s) | 53 | 2 default changes (inprocessing; shrinking + tiers), neither significant at 95% by the project's own later analysis |
| Sequential races on `dev-race` | 43 | 1 candidate that then passed confirmation (reason bumping); the other arms undecided or dropped |
| Confirmation runs (reasons, factor, kissat-factor) | 16 | 1 promoted, 1 rejected |
| Set calibration and baselines | 22 | benchmark sets |
| Kissat single-feature ablations on the lost cohort | 12 | pointed at factoring (+13 to +16 solved) |
| Progress runs, factor/elimination pilots | 9 | — |

The ablations (12 core-hours) named factoring, worth +12 to +16 solved on `dev-race`. The 112 core-hours of A/Bs, races and confirmations changed three defaults; on `dev-race` only reason bumping moved the solved count (+9), per the [progress note](2026-11-22-progress-vs-kissat.md).

## 3. Fresh measurements

Setup for all of this section: commit `639b3b3` (clean), binary sha256 `c9c67ca3…7290` (identical to `main-5ddb443`), Ryzen 9 9950X, machine otherwise idle, `sat-bench run --jobs 16 --timeout 20`, default seed, one run per instance. Set: `dev-race`, 292 instances, 69 families, **selected as kissat ≤ 20 s and used all day for our development**. SAT models verified; UNSAT unchecked unless stated. Raw records: `runs/review-2026-11-23-dev-race.jsonl`, `runs/review-2026-11-23-dev-race-2.jsonl`, `runs/review-2026-11-23-proofs.jsonl` (gitignored). Commands are in section 9.

### 3.1 Solved counts

`bundle` = `--eliminate --probe --substitute --sweep --factor --eager-subsume`. `all` = `bundle` plus `--kissat-restarts --focused-vmtf`. `kissat-plain` = `--simplify=false --preprocess=false --lucky=false`.

| Solver | Solved /292 | SAT | UNSAT | PAR-2 (s) | Run |
|---|---:|---:|---:|---:|---|
| kissat 4.0.4 | 291 | 149 | 142 | 3.18 | 1 |
| **ours, `all`** | **245** | 122 | 123 | 8.71 | 2 |
| cadical 3.1.0 | 242 | 130 | 112 | 8.59 | 1 |
| ours, `bundle` | 236 | 121 | 115 | 9.98 | 1 |
| ours, `--kissat-restarts --focused-vmtf --factor` | 235 | 115 | 120 | 10.02 | 2 |
| ours, `--factor` | 231 | 117 | 114 | 10.22 | 1 |
| kissat-plain | 230 | 120 | 110 | 10.22 | 1 |
| ours, default | 219 | 117 | 102 | 11.63 | 1 and 2 |
| ours, `--kissat-restarts --focused-vmtf` | 217 | 112 | 105 | 12.03 | 2 |

- The default arm ran in both invocations: 219 and 219, **0 status flips**, time ratio 1.03 (SAT) and 1.05 (UNSAT) on solved instances. Counts are comparable across the two runs.
- Any of our arms solves 258. The best single arm solves 245.
- Proof check of `all`: the 102 UNSAT instances it solves in under 3 s were rerun with DRAT output, and drat-trim verified 102/102. Its other 21 UNSAT answers are unchecked.
- Caveats: one seed; 20 s; we tuned on this set and CaDiCaL did not, so the comparison with CaDiCaL flatters us; kissat's 291 is by selection.

### 3.2 By kissat difficulty (kissat's time in run 1)

| Kissat time | n | kissat | cadical | kissat-plain | ours default | ours `bundle` | ours `all` |
|---|---:|---:|---:|---:|---:|---:|---:|
| < 1 s | 162 | 162 | 155 | 152 | 145 | 150 | 153 |
| 1–5 s | 65 | 65 | 55 | 51 | 48 | 53 | 56 |
| 5–20 s | 64 | 64 | 31 | 26 | 26 | 33 | 36 |

On the hardest third, another top solver solves under half of what kissat does. Chasing "kissat's 64" there is chasing the selection rule.

### 3.3 Pairwise

| A vs B | Only A solves | Only B solves | Time A/B, both solve, SAT | Time A/B, both solve, UNSAT |
|---|---:|---:|---:|---:|
| `all` vs default | 36 | 10 | 1.24 | 0.96 |
| `bundle` vs default | 23 | 6 | 1.45 | 0.99 |
| `--kissat-restarts --focused-vmtf` vs default | 12 | 14 | 1.11 | 0.97 |
| `all` vs cadical | 24 | 21 | 1.80 | 1.17 |
| `all` vs kissat-plain | 27 | 12 | 1.80 | 1.17 |
| default vs kissat-plain | 9 | 20 | 1.37 | 1.15 |

- All 10 instances `all` loses against the default are SAT. Its 36 gains are 21 UNSAT and 15 SAT: or_randxor 6, multiplier-circuits 4, ordering-principle 4, register-allocation 3, battleship 3.
- **The SAT side is now the weak side.** Of the 46 instances kissat solves and `all` does not, 27 are SAT. Every inprocessing flag costs 1.2–1.45× on SAT instances that were already solved.
- Of those 46, CaDiCaL solves 20 (random-circuits 4 of 5, hardware-model-checking 3 of 3). The other 26 are lost by CaDiCaL too, led by puzzle 8/8 and reg-n 4/4.
- 9 instances are solved by kissat in under 1 s and not by `all` in 20 s: hardware-model-checking ×3 (UNSAT, 0.04–0.15 s; kissat-plain fails them, CaDiCaL solves them), reg-n ×2, edge-matching ×2 (SAT, 0.03 s), subgraph-isomorphism (SAT, 0.03 s), one unlabelled. These are the cheapest diagnosis targets in the repository: the reference run takes under a second.

### 3.4 Three mechanism probes, each under a minute

**Ordering-principle family (8 instances, UNSAT), 20 s limit, 16 concurrent:**

| Arm | Solved | Times |
|---|---:|---|
| kissat / kissat-plain / cadical | 8 / 8 / 8 | 0.03–2.2 s |
| ours default | 5 | 0.1, 1.7, 1.7, 4.3 and 19.5 s; 3 timeouts (4 timeouts in run 1 of section 3.1) |
| ours `--kissat-restarts` | 4 | no better |
| ours `--kissat-restarts --focused-vmtf` | **8** | 0.0–0.9 s (kissat needs 2.2 s on the largest) |

In the day's races `--focused-vmtf` alone scored −0.034 and `--kissat-restarts` alone +0.010 net wins per block ("showed nothing", [reasons confirmation](2026-11-22-reasons-confirmation.md)). The pair was never raced without reason bumping. Together they are a ≥ 20× effect on a whole family, and neutral in the pooled count (217 vs 219).

**Chronological backtracking** (absent in our solver), miter instance `8fa68e4a` (116,886 variables, UNSAT), jobs 1:

| Solver | Time (s) | Conflicts | Decisions / conflict | Propagations / conflict |
|---|---:|---:|---:|---:|
| kissat-plain | 0.85 | 9,293 | 26 | 3,611 |
| kissat-plain `--chrono=false` | 1.91 | 11,389 | 88 | 6,028 |
| ours `--no-subsume --no-vivify` | 3.02 | 9,445 | 160 | 8,071 |

Our solver undoes 180 decision levels and 8,220 trail literals per focused conflict here. Switching chrono off in kissat reproduces more than half of our per-conflict excess. One instance, one seed. The [target-phase cost note](2026-11-22-target-phase-cost.md) saw the same symptom on ce4345 and set chrono aside without this test.

**Engine cost at jobs 1**, 10 UNSAT instances from 10 families that both engines solve in 1–12 s, ours `--no-subsume --no-vivify` against kissat-plain: time 1.02× (geometric mean), conflicts 0.81×, time per conflict 1.25×. Excluding the miter outlier above, time per conflict is 1.11×. On mid-size UNSAT the core is at plain-kissat speed. The sample is conditioned on both solving.

## 4. What went well (keep)

- **Correctness discipline.** No wrong answer in any recorded run, DRAT for every inference rule, 31 differential configurations, a crash in `--sweep --factor` found by running the combination and fixed with a regression test.
- **Diagnosis against the reference.** The kissat ablation notes ([gap diagnosis](2026-11-22-gap-diagnosis.md), [lost attribution](2026-11-22-lost-attribution.md)) named factoring as the largest lever, and factoring delivered the largest post-C1 gain.
- **Transfer experiments with external tools.** SBVA in front of the unchanged solver ([factor transfer](2026-11-22-factor-transfer.md)) answered "is this technique worth building" before any solver code. This is the right pattern for novel techniques.
- **Deterministic ticks and trajectory-identity checks.** Useful, finished tools.
- **Self-correction and negative results.** Notes retract their own errors (kissat has no failed-literal probing; "plain" had disabled shrinking), and failed ideas are recorded.
- **Throughput.** 15 features with proofs in 12 hours.

## 5. What went wrong

### 5.1 Goal substitution

`docs/research-directions.md` item 1 ("make the CPU solver a credible host") had no stop criterion and absorbed everything. Items 2–5 (GPU primitive, stronger reasoning, incremental, resource-matched hybrids) and all five "next milestones" beyond inprocessing were not started. The user's own top pick (C4, SDCL/PR) has no experiment. A Rust re-implementation of kissat is, by the project's own positioning table, the "very high crowding: use, don't compete" row.

### 5.2 The benchmark defines success as "be kissat"

- Every timed set (`dev`, `dev-quick`, `dev-race`, `dev-confirm`, `dev-control`) is a kissat runtime window. Section 3.2 shows what that does to any other solver.
- No set can reward a technique kissat lacks. The 294 `pool-v2` dev instances kissat fails at 60 s (70 families, 150 UNSAT / 144 SAT) are on disk and were never run with anything. Seventeen families with at least four instances are entirely or all but one in that set, among them rooks 8/8, sgen 8/8, interval-matching 8/8, circuit-multiplier 8/8, multiplier-equivalence-checking 8/8, station-repacking 8/8, cryptography-ascon 8/8, perfect-matching 7/8, independent-set 7/8, scheduling 7/8, cellular-automata 7/8, rubikcube 6/6, coloring-clique 5/5, tournament 5/5 and tree-decomposition 4/4.
- 20 s timeouts reward cheap preprocessing and hide anything that pays off late.

### 5.3 The decision rule tests the wrong hypothesis for parity work

- The rule is a superiority test (family sign-flip, p ≤ 0.0114) on a win/loss/tie sign with a 10% tie band, over 43–69 families. By the project's own power analysis it passes only effects near +0.2 net wins per block.
- **Kissat's own factoring failed the original sign rule** (z = 0.90 on the same 112 instances) while adding 12 solves. A coverage endpoint was added afterwards; the power problem remained. A rule that rejects the reference solver's shipped features cannot be the gate for re-implementing them.
- The sign statistic counts a 100× family-wide win and a 1.2× win the same, then averages over families where the feature is inert. Section 3.4's ordering-principle result is invisible to it.
- Features were tested one at a time against the default, but they interact: restarts need VMTF, kissat's factoring needs elimination ([factor/elimination note](2026-11-22-factor-elim.md)). Kissat's ablations are leave-one-out from a full configuration; ours were add-one to a bare one.
- Result: nine experimental feature flags, a default that stopped improving at 17:24 (one change after that), and the best configuration known only because this review ran it.

### 5.4 Load was treated as statistics

The session report gives "±6 is run-to-run noise" and a time ratio against kissat drifting from 1.19 to 0.96 for one binary. Notes from the same hours state a shared machine ([lost attribution](2026-11-22-lost-attribution.md), [engine parity](2026-11-22-engine-parity.md)), and [tick budgets](2026-11-22-tick-budgets.md) records 10 incumbent runs hitting a 120 s wall limit under 48 processes. Idle, the same measurement has 0 flips. The response was sign statistics, tie bands, capping bounds and randomization tests. A machine lock for wall-clock runs removes the cause `[INFERENCE that load explains the 6 flips; not re-measured under load]`. Seed variance of the solver is real and separate; it needs more instances, as the [efficiency note](2026-11-22-experiment-efficiency.md) says, not more protection against load.

### 5.5 Breadth before depth, then statistics on half-depth features

Each feature was written in about an hour and raced. The notes then diagnose exactly why it underperforms the reference, and the next action was another feature:

| Feature | Diagnosed shortfall (from the notes) | Fixed? |
|---|---|---|
| Sweeping | 250 substitutions by 30k conflicts; kissat 750 by 19k. First round is 68–100% of sweep cost | no |
| BVE | no gate extraction; score `pos*neg` without neighbour updates; one round; bound +1 instead of doubling; times out tseitin-unsat-100 that the baseline solves in 34.5 s | no |
| Factoring | runs once at startup; kissat factors every probe round, gated by elimination, and gets +0.107 coverage where ours gets +0.031 | no |
| Restarts | 2,200 restarts where kissat makes 79,534 | flag exists, off |
| Vivification | learnt clauses only; kissat also vivifies irredundant clauses | no |
| Chrono backtracking, lucky phases, warmup, OTFS, dynamic tiers | absent | — |

A race lost by a half-depth implementation is evidence about the implementation, not the technique. Mechanism parity (do our counters match kissat's on the same instance?) is cheaper and decides more: the probes in 3.4 took 5–60 s each.

### 5.6 Review cost exceeded experiment cost

Two design reviews (51 KB, [held-out factor](2026-11-22-factor-heldout-review.md) and [bundle](2026-11-23-bundle-design-review.md)) concluded "do not run". The bundle review's own budget table prices the experiment at 0.47–0.68 machine-hours. Protecting the held-out split was right. Proposing held-out confirmation for a parity feature was the mistake: held-out families are for milestone and novelty claims.

### 5.7 Architecture now resists novel work

From the code read (file references in section 9):

- No pass framework. Each inprocessing pass has its own occurrence index, budget fields, scheduling branch in `on_restart` and proof emission.
- Three overlapping variable maps (`representatives`, BVE's extension stack, factoring's `external_to_internal`). The one crash of the day came from this.
- A second, slow CDCL (`kitten.rs`: `Vec<Vec<usize>>` watches, a fresh `vec![false; vars]` per conflict) inside sweeping.
- **No extension point any novel track needs:** no propagator hook on assign/backtrack/decide, reasons must be arena clauses, no clause import with a RUP check, no clause IDs (so no LRAT), proof writer limited to DRAT add/delete, no IPASIR C ABI.
- Factoring's RAT lines are skipped by the in-crate checker; they rest on external drat-trim runs only.

### 5.8 Steering documents are stale

`README.md` still says "MiniSat/Glucose class" and omits BVE, sweeping, factoring and the race tooling. `research-directions.md` §0 and §8 describe the state at 18:18 on day 1.

## 6. How to spend time instead

Proposed split of agent effort until the next review: **novel techniques 50%, host 30% (time-boxed, then frozen), incremental/concolic 15%, protocol and infrastructure ≤ 5%.**

### 6.1 Host: one promotion sprint, then freeze

Stop criterion for "credible host": default ≥ CaDiCaL 3.1.0 in solved count on `dev-race` at 20 s and on `dev-confirm` at 100 s, with a SAT-side time ratio ≤ 1.3 against kissat-plain. Section 3 says the first half is one configuration change away.

1. **Make `all` the default.** Gate: proof-checked sweep over every UNSAT it solves (102/102 so far), full differential suite with the combination as a configuration, and the non-inferiority rule in 7.2. Then delete the flags, keeping only `--no-X` switches needed for ablation.
2. **Recover the SAT-side cost** (1.24× and 10 lost SAT instances). Candidates in order of evidence: inprocessing effort tied to search ticks and skipped while it finds nothing; lucky phases and warmup (absent; 3 of the 9 sub-second losses are SAT at 0.03 s); chronological backtracking (3.4).
3. **Close diagnosed shortfalls, not new features.** Work the table in 5.5 top-down, each against kissat's counters on named instances. Use the 9 sub-second losses (3.3) as the worklist.
4. **Trajectory-preserving speed.** Binary clauses out of the arena with 4-byte watches, one 16-byte per-variable record instead of three arrays, PGO. Accept on identical conflict/decision/propagation counts plus fewer cycles at jobs 1. No outcome statistics needed.
5. **One refactor before any further pass:** shared occurrence lists, one reconstruction/renaming layer, one scheduler with tick budgets, proof emission in one place.

After this sprint, parity work stops unless a novel track needs a specific feature.

### 6.2 Novel techniques: change the benchmark and the host first

1. **Build `dev-hard`.** The 294 kissat-60 s timeouts in `pool-v2` dev, calibrated once with kissat and CaDiCaL at 300 s. Score = instances solved that kissat does not solve, plus a `dev-race` control for regressions. This is the only scoreboard on which an unexplored technique can show anything.
2. **Prove a technique on a strong host before building it natively.** Three routes exist today: a CNF-to-CNF preprocessor with a composed proof (the SBVA script is the template), CaDiCaL's IPASIR-UP external propagator, or a patch to `tools/src/kissat`. A technique that does not help kissat or CaDiCaL on `dev-hard` is not a result, and one that does is a result regardless of our Rust host. Port winners into `sat-cdcl` afterwards.
3. **Candidate bets, ranked by the evidence available in this repository:**

| Bet | Evidence | First experiment (≤ 1 day, no solver changes) | Stop if |
|---|---|---|---|
| Structure-level reasoning on resolution-hard combinatorial families: symmetry, cardinality detection with native cardinality/PB propagation, PR clauses | Satsuma + kissat won the SC2026 main track by 21 instances (literature report). Our largest lever was factoring, a re-encoding of at-most-one structure. `dev-hard` is dominated by matching and counting families (rooks, perfect-matching, interval-matching, tournament, coloring-clique, cardinality-constraints) `[INFERENCE from family names]` | Run satsuma + kissat and one pseudo-Boolean solver on those families at 300 s. Whichever solves whole families names the reasoning to make proof-producing and incremental | neither flips a family kissat fails |
| Incremental / concolic query streams | The stated end use; under-weighted by competitions (research directions §5); nothing measured | C ABI for our solver; a trace corpus in an incremental CNF format; CaDiCaL as baseline; measure queries per second and the share decided by cached models or propagation alone | — (this is the target workload) |
| GPU as an exact candidate filter | GPAP's batched propagation is the one resource-matched-plausible GPU result. Validation on the CPU costs as much as derivation per *hit*, so a GPU pays only where candidates far outnumber hits (failed literals, equivalence and backbone candidates, sibling-query screening) `[INFERENCE]` | Throughput kill test: batched propagation of B assumption sets on the RX 9070 XT (GPAP's OpenCL back end) against our CPU `propagate` on the same sets, 5 dev instances, transfers included | under 10× one CPU core on most instances |
| Multi-trajectory search on the 16 idle cores | Measured complementarity: any of our arms 258 vs best arm 245; SAT instances are seed lotteries (the day's own finding). Not novel, but it is the k-thread baseline any GPU sharing claim (GpuShareSat-style) needs, and the largest wall-clock gain on this machine `[INFERENCE]` | Virtual portfolio from existing JSONL: best of k configurations/seeds per instance, k = 2…16 | virtual best gains under 10 instances at k = 16 |
| SDCL / PR | Exponential separations on pigeonhole-like families; low crowding; the user's pick | Existing SDCL prototypes on the php/matching families of `dev-hard`, proofs checked with dpr-trim | reduct checks dominate and no family flips |

### 6.3 Incremental

Milestone 4 of `research-directions.md` (IPASIR C ABI, incremental fuzzing at scale) is a prerequisite for the end use and for measuring anything concolic. It is small, well specified, and was skipped.

## 7. Proposed rule changes (for AGENTS.md; not applied by this review)

1. **Two evidence classes.**
   - *Parity* (a technique shipped in kissat or CaDiCaL): accept on mechanism parity with the reference on named instances, verified proofs, and non-inferiority (7.2). No superiority test, no held-out data.
   - *Novel* (a claim about something the references lack): full protocol, and the comparison is against kissat/CaDiCaL on `dev-hard`, not against our default.
2. **Non-inferiority gate for defaults.** One idle-machine run on `dev-race` (20 s) and `dev-confirm` (100 s): solved count not lower, no family loses more than one instance net, time ratio on commonly solved instances ≤ 1.10 for SAT and for UNSAT separately.
3. **Report family flips.** Every comparison lists families whose solved count changes by ≥ 3. A whole-family flip with no family lost passes screening whatever the pooled statistic says.
4. **Ablate from the full configuration.** Screen a feature as leave-one-out from everything-on, alongside add-one.
5. **Wall-clock runs take a machine lock** (`flock` on one file in `scripts/race.sh` and `scripts/ab.sh`). Each run duplicates the incumbent arm; any status flip between the duplicates invalidates the run.
6. **Mechanism before race.** A feature note starts with a counter table against the reference on at least three instances. No race until the counters are within 2×.
7. **No design review for an experiment that costs under one machine-hour on dev data.** Run it. Held-out sets are opened only at milestones, with one rule stated beforehand.
8. **Fix `summarize`:** per-status PAR-2 is computed from the answers present in the file, so the SAT and UNSAT columns change with the set of solvers (10.74/12.55 and 7.44/8.37 for the identical default runs in section 3). Use the manifest's `result` column.

## 8. Work queue

1. Promote `all` to default behind the gates in 6.1; delete losing flags. (host)
2. Add the machine lock and the duplicated-incumbent check. (infrastructure, small)
3. Build `dev-hard` and calibrate kissat and CaDiCaL at 300 s. (benchmark)
4. Satsuma and a PB solver on the matching/counting families of `dev-hard`. (novel)
5. GPU throughput kill test. (novel)
6. IPASIR C ABI and a first incremental trace corpus with a CaDiCaL baseline. (incremental)
7. SAT-side recovery: tick-scheduled inprocessing, lucky phases, warmup, chrono. (host)
8. Pass-framework refactor, then extension points: propagator hook, RUP-checked clause import, clause IDs. (host, enables 4–6 natively)
9. Finish or drop the `congruence` branch after items 1 and 8; three of the 9 sub-second losses are hardware-model-checking instances that kissat-plain also fails. (host)
10. Update `README.md` and `research-directions.md` to the state above.

## 9. Reproduction and limits

```sh
cargo build --release && cp target/release/sat-solver /tmp/review-bins/ours
B=/tmp/review-bins/ours
BUNDLE='--eliminate --probe --substitute --sweep --factor --eager-subsume'
# run 1
target/release/sat-bench run \
  --solver 'kissat=tools/bin/kissat -q {input}' \
  --solver 'kissat-plain=tools/bin/kissat -q --simplify=false --preprocess=false --lucky=false {input}' \
  --solver 'cadical=tools/bin/cadical -q --modelalllits=true {input}' \
  --solver "ours=$B -q {input}" --solver "ours-factor=$B -q --factor {input}" \
  --solver "ours-bundle=$B -q $BUNDLE {input}" \
  --instances benchmarks/gbd/dev-race --timeout 20 --jobs 16 --cache-dir /tmp/sat-bench-cache \
  --out runs/review-2026-11-23-dev-race.jsonl --tag review-dev-race
# run 2
target/release/sat-bench run \
  --solver "ours=$B -q {input}" --solver "ours-kv=$B -q --kissat-restarts --focused-vmtf {input}" \
  --solver "ours-all=$B -q --kissat-restarts --focused-vmtf $BUNDLE {input}" \
  --solver "ours-kv-factor=$B -q --kissat-restarts --focused-vmtf --factor {input}" \
  --instances benchmarks/gbd/dev-race --timeout 20 --jobs 16 --cache-dir /tmp/sat-bench-cache \
  --out runs/review-2026-11-23-dev-race-2.jsonl --tag review-dev-race-2
# proofs: the 102 UNSAT instances ours-all solved in < 3 s, same command plus {proof}
target/release/sat-bench run --solver "ours-all=$B -q --kissat-restarts --focused-vmtf $BUNDLE {input} {proof}" \
  --instances <102 files> --timeout 30 --jobs 8 --proof-check --proof-timeout 300 \
  --out runs/review-2026-11-23-proofs.jsonl --tag review-proofs
```

- Section 3.4 probes: `ours -n [--no-subsume --no-vivify] FILE` and `kissat -n --simplify=false --preprocess=false --lucky=false [--chrono=false] FILE`, statistics read from the solver output. Ordering-principle arms used `--time-limit 20`, 16 concurrent.
- `cargo test --workspace` passes at `639b3b3` (122 tests).
- Code observations in 5.7 come from a read of `crates/sat-cdcl/src` (`solver.rs` `on_restart`, `add_clause` / `add_internal_clause`; `solver/kitten.rs`; `solver/factor.rs`; `proof.rs`; `tests/differential.rs`), not from measurements.
- Limits of this review: every timing table is one seed at 16 jobs and 20 s on a kissat-selected development set; held-out sets were not touched; `all` was not run at 100 s or on `dev-confirm`; the candidate ranking in 6.2 is judgment, and the satsuma, PB-solver, SDCL and GPAP tools named there were not run or checked for availability here.

## 10. User decisions after this review (2026-11-23)

- **Target.** Single-thread performance is the main experimental measure. Multi-threading is worth showing to scale but is not a priority. A GPU track is welcome if it yields real improvements; the final solver uses one GPU, experiments may use both.
- **Promotion rule.** Parity features are promoted by non-inferiority (section 7, rules 1–2). The full protocol stays for novel claims and held-out sets.
- **Host for novel techniques.** Prototype on kissat/CaDiCaL first when that is cheaper; port winners into the Rust solver.
- **Order.** A short host sprint (6.1), then the majority of effort on novel techniques measured on instances kissat does not solve.
- **Compute.** CPU time is a resource for gaining understanding, not for making one benchmark number move immediately. "Improvements will come from understanding."
- **Process.** One directing agent, at most two task subagents, a reviewer pass before any code commit or complex approach; feature worktrees merged to main by the director; periodic progress reports in `docs/experiments/`.
