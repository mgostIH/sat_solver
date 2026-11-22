# 2026-11-22: which kissat features do our lost instances depend on?

## Question

The 81 `dev-race` instances that kissat solves within 20 s and our default (`abd5dc3`) does not (44 UNSAT, 37 SAT, 36 families; see [progress note](2026-11-22-progress-vs-kissat.md)): which kissat 4.0.4 features are they sensitive to?

## Method

Kissat default plus 17 single-feature ablations on each instance (`/tmp/lost81`), 100 s timeout (5× the selection threshold), 16 jobs on a machine shared with tick-mode races, one seed. Raw records: `runs/kissat-ablation-lost81.jsonl` (not in git). The default solved all 81 in this run. Counted: ablation timeouts, and runs at least 3× (+1 s) slower than the default. UNSAT unchecked; SAT models checked. Single runs perturb whole trajectories, especially on SAT; treat counts as sensitivity, not necessity. `--probe=false` also disables factoring and preprocessing (`probe.c:26–42`, `preprocess.c:14–26`), so it is not independent of `--factor=false`. `--extract=false` only removes gate use in elimination, not congruence/XOR detection (`gates.c:34–58`).

## Results

| Ablation | Timeouts | ≥ 3× slower | Families of the timeouts |
|---|---:|---:|---|
| `--probe=false` | 37 | 10 | puzzle 7, or_randxor 6, reg-n 4, register-allocation 3, hardware-model-checking 3, crafted-cec 2 |
| `--factor=false` | 30 | 9 | puzzle 7, or_randxor 6, reg-n 4, register-allocation 3, bioinformatics 1, summle 1 |
| `--minimize=false` (also disables shrinking) | 23 | 7 | puzzle 6, hamiltonian 3, crafted-cec 2, battleship 2, argumentation 2, register-allocation 2 |
| `--stable=0` (focused only) | 15 | 3 | battleship 3, others 1 each |
| `--congruence=false` | 12 | 7 | scattered |
| `--eagersubsume=0` | 11 | 4 | crafted-cec 2, hamiltonian 2, others 1 each |
| `--target=0` | 10 | 4 | scattered |
| `--substitute=false` | 9 | 9 | puzzle 4, others 1 each |
| `--shrink=0` | 9 | 13 | scattered |
| `--eliminate=false` | 9 | 4 | crafted-cec 2, argumentation 2, others |
| `--bumpreasons=false` | 8 | 5 | scattered |
| `--vivify=false` | 7 | 7 | argumentation 2, others |
| `--sweep=false` | 6 | 2 | crafted-cec 2, others |
| `--otfs=false` | 5 | 6 | scattered |
| `--chrono=false`, `--backbone=0` | 4 each | 2 / 5 | scattered |
| `--extract=false` | 3 | 3 | scattered |

## Interpretation

- **Factoring is the largest single sensitivity** (30 of 81), concentrated in four families we lose almost entirely: puzzle, or_randxor, reg-n and register-allocation. This is the first structural experiment: [factor transfer](2026-11-22-factor-transfer.md) (branch `factor`) tests whether an external proof-producing factoring preprocessor transfers to our unchanged solver.
- **Learnt-clause minimization plus shrinking is second** (23). In kissat, `--minimize=false` also switches off shrinking, which is nested under it (`analyze.c:560–565`), so this counts the bundle; `--shrink=0` alone gave 9 timeouts and 13 slowdowns. We already minimize (recursive, MiniSat-style) and shrink, so the question is whether ours is as effective as kissat's on these families: compare raw/minimized/shrunk learnt lengths and removed literals per conflict on the puzzle and hamiltonian instances before writing code (branch `minimize`).
- Gate extraction for elimination (3), sweeping (6), chronological backtracking and backbone (4 each) matter on few lost instances. A general gate extractor is not the next step; congruence (12) remains a family-specific bet.
- Eager subsumption of recent learnt clauses (11) and OTFS (5) are cheap core features we lack; candidates for a small factorial later.
