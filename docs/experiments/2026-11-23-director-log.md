# Director log, 2026-11-23

What the directing agent did after the [project review](2026-11-23-project-review.md), in order, with the reason for each step. Times are local. Raw records are in `runs/` (gitignored). All wall-clock runs: commit and binary as stated, Ryzen 9 9950X, `flock /tmp/sat-machine.lock`, `--jobs 16`, one seed.

## 13:18–13:55 Review

- Wrote and committed the review (`ab96f7a`) and the rule changes it proposed, which the user approved (`1d3c050`): promotion of parity features by non-inferiority, machine lock, leave-one-out screening, director plus at most two task subagents, reviewer before every code commit.

## 13:55 Host sprint starts

**Question 1: where do the gains and the SAT-side cost of the everything-on configuration come from?** Leave-one-out run from everything-on on `dev-race` (`runs/loo-2026-11-23-dev-race.jsonl`), started 13:52.

**Question 2: what do the 46 instances have in common that kissat solves and everything-on does not?** Re-read the existing kissat ablation records (`runs/kissat-ablation-lost81.jsonl`, 100 s, 17 single-feature ablations) for the 37 of those 46 it covers. No new compute.

| Group | Instances | Kissat ablations that time out | CaDiCaL / plain kissat solve it? | Reading |
|---|---:|---|---|---|
| puzzle (8), reg-n (4), UNSAT | 12 | `--factor=false` and `--probe=false` on 11 of 12; puzzle also `--minimize=false` (6) and `--substitute=false` (4) | no / no | Kissat's factoring works where ours does not. One mechanism, a quarter of the remaining gap |
| hardware-model-checking, UNSAT, kissat 0.04–0.15 s | 3 | `--probe=false` only (one also `--congruence=false`) | yes / no | Solved by equivalence reasoning before search; either congruence or sweeping suffices in kissat |
| random-circuits, SAT | 4 | none | yes / no | No single kissat feature; unexplained |
| argumentation, cryptography, fermat, summle, crafted-cec, SAT | 5 | 7–15 different ablations each | mixed | Fragile SAT trajectories, no mechanism to copy |
| other | 13 | scattered | mixed | — |

Decision: subagent `FactorDepth` (branch `factor3`) compares our factoring with kissat's on the 12 named instances, counters first, then closes the gap.

**Question 3: why do three sub-second SAT instances time out?** Probes of 1–10 s each:

| Instance | kissat-plain | kissat-plain `--phase=false` | ours (default, focused, stable, target phases off, seed 1) |
|---|---|---|---|
| subgraph-isomorphism `34edff0f` | 0.01 s | timeout (10 s) | timeout in every variant |
| edge-matching `ab0853db` | 3.8 s | 2.2 s | 8.3 / 2.9 / 3.3 / 3.5 / 0.8 s |
| edge-matching `edfce5a5` | timeout | timeout | timeout except target phases off (5.6 s) |

Kissat and CaDiCaL try `true` first for a variable with no saved phase; our `Config::initial_phase` is `false`. On the subgraph-isomorphism instance that is the whole difference for kissat. The edge-matching pair is a seed lottery for both solvers. Next: a CLI switch for the initial phase (branch `host`) and one `dev-race` run of both values.

**Novel groundwork.** Subagent `HardSet` (branch `hardset`) builds `dev-hard` (the 294 kissat 60 s timeouts in pool v2 dev) and runs a first strong-host transfer experiment: symmetry breaking and SBVA in front of kissat on the matching and counting families, 120 s.

## 14:20 Leave-one-out result

`runs/loo-2026-11-23-dev-race.jsonl`, binary `c9c67ca3…`, nine arms in one invocation. Two subagents were doing single-process diagnostics during the run, so absolute times are a few percent high; comparisons are within the run. The `all` arm had 1 status flip against the earlier idle run (an instance at 18.7 s that now took 20.0 s).

| Arm | Solved | SAT | UNSAT | Only arm / only `all` | Time arm/`all` SAT | UNSAT | Families with net change ≥ 2 |
|---|---:|---:|---:|---:|---:|---:|---|
| `all` | 244 | 122 | 122 | — | — | — | — |
| without `--factor` | 224 | 117 | 107 | 6 / 26 | 0.88 | 1.05 | or_randxor −6, register-allocation −3, battleship −3, hamiltonian −2, sorting-networks −2, bioinformatics −2, edge-matching +2 |
| without `--focused-vmtf` | 228 | 112 | 116 | 3 / 19 | 1.10 | 1.02 | ordering-principle −4, multiplier-circuits −3, brent-equations −2 |
| without `--eager-subsume` | 229 | 109 | 120 | 2 / 17 | 1.12 | 0.99 | brent-equations −3, hamiltonian −2 |
| without `--eliminate` | 233 | 114 | 119 | 6 / 17 | 1.07 | 0.99 | random-modularity −2 |
| without `--kissat-restarts` | 233 | 113 | 120 | 3 / 14 | 1.02 | 1.06 | hamiltonian −2 |
| without `--probe` | 234 | 114 | 120 | 5 / 15 | 1.10 | 1.01 | — |
| without `--sweep` | 238 | 117 | 121 | 5 / 11 | 0.94 | 0.93 | — |
| without `--substitute` | 240 | 118 | 122 | 1 / 5 | 1.01 | 1.00 | multiplier-circuits −2 |

What this says:

- **UNSAT is where the flags act, and the picture there is stable.** Factoring is worth 15 UNSAT instances, focused VMTF 6. The others are worth 0–3 each, which one seed cannot resolve.
- **SAT counts are a lottery with a standard deviation of about 4.** The nine arms' SAT counts are 109–122 with mean 115; the default (no flag at all) has 117. Removing any one flag "loses" 5–15 SAT instances and "gains" only 1–6, which cannot be eight separate real effects: `all`'s 122 is the top draw of nine. Machine noise is zero (review 3.1); trajectory noise is not. SAT-side conclusions need several seeds.
- **Cost.** Factoring makes commonly solved SAT instances 12% slower and sweeping makes everything 6–7% slower. Sweeping contributes one UNSAT instance. Every other flag makes commonly solved SAT instances faster.

Decision: candidate default is everything except sweeping ("lean"). A three-seed run (default, `all`, lean, each with both initial phases) decides; started 14:25.

## 14:20 FactorDepth, first report (branch `factor3`, `5da013f`)

The counter table against kissat ([note on the branch](2026-11-23-factor3.md)) split the 12 instances into two different problems:

| Family | Kissat's factoring | Ours | Reading |
|---|---|---|---|
| reg-n | 294–318 new variables in one pass at conflict 0; 5,863 clauses left of 474,496; needs clauses longer than binary (`--factorsize=2` cripples it) | 2–9 new variables; stops at its 100M-tick cap | Ours is budget-starved or far less efficient on large matrices |
| puzzle | 889 new variables after sweeping and substitution; solves in 110k conflicts | 1,819 new variables, similar elimination and substitution; no solution in 700k conflicts | Factoring volume is not the explanation; either what is factored or the search on the result |

A first change (dynamic candidate ordering) moved neither family. The agent was sent back with sharper questions: for reg-n, budget versus algorithm, with a profile; for puzzle, cross-solver transfers of the simplified formula to separate preprocessing from search.

## 14:55 Status

**Machine lock.** The harness's built-in `flock` holds the lock until the whole shell job ends, so one agent's four chunks starved the three-seed run for 30 minutes. AGENTS.md now says `/usr/bin/flock`. The three-seed run started at 14:50.

**FactorDepth, second and third reports (branch `factor3`, `da446b3`, `4329298`).** Both families are solved, each by a different cause found from counters, not from races:

| Family | Cause | Evidence | Fix | Result (single-threaded, shared machine) |
|---|---|---|---|---|
| reg-n | Budget and cost of the pass, not the algorithm | With an unlimited budget our pass reaches kissat's exact reduction (294 variables, 5,863 clauses left of 474,496) but needs 1.4 G ticks and 3–4 s; the profile shows cloned remainders and nested B-trees | Mark-and-count quotient search in reusable arrays, occurrence-list compaction, 5 G-tick budget | 4/4 in 0.8–1.8 s; factoring pass 0.74 s; DRAT verified on two |
| puzzle | Order of passes | Kissat's formula after its first round (4,298 clauses) is solved by our solver in 97k–377k conflicts; our own preprocessed formula (11,306 clauses) is solved by neither solver. Substitution leaves 31k–32k duplicate binary clauses, which kissat removes before factoring; we factored first | Factor after substitution and sweeping; delete duplicate binaries (proof-logged) before choosing matrices | 8/8 within 20 s; DRAT verified on two |

That is 12 of the 46 instances kissat solved and everything-on did not. `FactorReview` (adversarial) is reading the first two commits; the third gets its own review. The agent moved on to the equivalence-reasoning instances (three hardware-model-checking instances kissat solves in 0.04–0.15 s; branch `equiv`).

**HardSet, interim.** Satsuma in front of kissat solves coloring-clique 5/5 at 120 s where kissat alone solves 0/5 (UNSAT, unchecked). Full table pending.

**Where the time per conflict goes on SAT instances (question from the review, 3.3).** 56 SAT instances that both our old default and plain kissat solve, run with statistics, three processes at a time:

| | Conflicts ours/kissat-plain | Propagations per conflict | Time per conflict |
|---|---:|---:|---:|
| old default | 1.03 | 1.05 | 1.55 (median 1.27) |
| new default candidate | 0.81 | 0.99 | 1.95 |

Search quality is at parity; the cost per conflict is not, and the mean is driven by a few families. Profiles of the worst ones named three concrete costs, none of them propagation:

| Cost | Evidence | Change (branch `host`) |
|---|---|---|
| `simplify` scans the whole clause arena every time level 0 gains a unit | prime-testing `a50b6407`: 1,257 scans, 21% of run time | One scan per arena-size worth of propagation ticks (`049c62c`): 1,183 → 30 scans |
| The focused VMTF queue keeps eliminated, substituted and root-fixed variables | Same instance: 151M queue steps for 323k decisions, 104M of them over dead entries (74,725 of 120,900 variables eliminated); `Vmtf::pick` 19% of run time | Unlink dead entries when met, unlink root-fixed variables, relink on restore (`87290f0`). Decisions/propagations/conflicts identical on five instances |
| The first subsumption round has no effective budget | ramseycube `44215159` (55 variables, 277,200 clauses): 1.04 s in subsumption for a 36-conflict solve | not yet addressed |

On `a50b6407` the two changes together take the new default from 4.9 s to 2.3 s with an identical search. A locked `dev-race` run of the three host commits follows the seed run.

**Default flip (branch `host`, `f8f8d7d`).** `Config::default()` enables the seven promoted techniques; `Config::baseline()` is the old default and the tests build on it; the CLI has `--no-…` switches and `--baseline`. The new binary with `--baseline` and the old binary have identical conflicts/decisions/propagations on four instances, as do the new default and the old binary with the flags. Not merged until the seed run and a review are in.
