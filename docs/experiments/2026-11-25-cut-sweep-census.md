# Cut sweeping census: are local truth-table equivalences worth a pass?

**Verdict: relevant, but for two separable reasons, and only one of them is cut sweeping.** On `dev-race`, hashing small truth-table gates finds thousands of proof-checked equivalences that our congruence closure misses and that kitten-based sweeping finds slowly or not at all. Adding them in front of the solver refutes the xor-chain gap instance `37382b66` at zero conflicts and cuts three miters by 5× to 100× in conflicts. No solver code was written; nothing here is a promotion result.

Paper: Eén, *Cut Sweeping*, 2007 ([note](../../papers/notes/2007-een-cut-sweeping.md)). Follow-ups read the same day: [clausal equivalence sweeping](../../papers/notes/2024-biere-sweeping.md), [simulation-based parallel sweeping](../../papers/notes/2025-liu-simulation-sweeping.md), [GPU+SAT heterogeneous CEC](../../papers/notes/2026-sun-heterogeneous-cec.md), [parallel SAT sweeping on CNFs](../../papers/notes/2026-rigi-luperti-parallel-sweeping.md).

## Question, method, stop criterion

Hypothesis: a meaningful share of the equivalences that SAT sweeping hunts on circuit-derived CNFs are *local* (two variables are the same function of a common cut of at most 8 variables), so a hash table of `(cut leaves, truth table)` finds them in one linear pass without SAT queries.

Method, a throwaway Python prototype in [`cut-sweep-census/`](cut-sweep-census/), run in front of unmodified solvers:

1. `census.py` recovers a gate DAG from the CNF after root unit propagation. A gate is any variable that the clauses over at most five variables define as a function of the other variables of that group (truth table by enumeration; covers AND, XOR, ITE and redundant or non-Tseitin encodings), plus Tseitin AND gates of any width. Gates are levelled so that a group defines its last unknown variable; the DAG is acyclic by construction.
2. Three numbers on that DAG:
   - **strash**: structural hashing, i.e. only a gate's own inputs are hashed (what congruence closure does, but over the semantic gate set);
   - **cut**: Eén's procedure, `k` leaves per cut, `N` cuts kept per node, redundant leaves removed, constants and aliases detected;
   - **sim**: classes of 4,096 random patterns (2,048 in the set-wide run), an upper bound on what any gate-only method can merge. Wide AND gates look constant under random patterns, so the bound is loose where "constant-looking" is large.
3. `check.py` writes a formula that is unsatisfiable iff every merge follows from the defining clauses of the chosen gates. Kissat refutes it and `sat-bench check-proof` checks the DRAT proof.
4. `addeq.py` appends the merges to the input as binary equivalences and units (implied clauses), so both solvers pick them up through substitution. This is the "prototype on a strong host first" form of the technique.

No rule was written down before the runs; this is an exploratory census. The reading used afterwards: the merges count as a prize only where they reduce conflicts on UNSAT instances for kissat as well as for us, on every renamed copy.

## Premise: counters at the root

One process at a time. `ours` is `sat-solver --conflicts 1` (default configuration, sweeping off); kissat is `kissat -s -n --conflicts=1 --sweepcomplete=true`, i.e. one complete sweeping pass at its default environment limits. `cut` is `k=8, N=8` except where noted.

| Instance | Variables | Gates defined | Ours: congruence merges + units, substituted | Kissat complete sweep: equivalences / units | strash | cut | sim bound |
|---|---:|---:|---:|---:|---:|---:|---:|
| crafted-cec `0876c518` (SAT) | 30,587 | 30,527 | 0 + 0, 12 | 15 / 0 | 12 | 3,535 | 4,092 |
| xor-chain `37382b66` | 8,756 | 8,616 | 0 + 0, 9 | 1,048 / 37 | 6,410 | 6,462 | 6,528 |
| miter `bd402997` | 11,282 | 10,749 | 0 + 5, 180 | 5,132 / 2,425 | 7,146 | 8,502 | 8,676 |
| miter `ddc0720f` | 4,640 | 4,419 | 168 + 2, 349 | not run | 353 | 1,346 | 1,353 |
| miter `8fa68e4a` | 116,886 | 110,281 | 0 + 0, 0 | not run | 0 | 5,267 | 20,228 |
| multiplier `ce4345ce` (SAT) | 13,013 | 12,617 | 67 + 6, 133 | 173 / 87 | 96 | 153 | 163 |

- Our startup sweep (`--sweep --conflicts 1`) on `0876c518`: 206 environments, 2,248 mini queries, no unit and no equivalence. SweepEvidence had 97 to 115 pairs there by 40,000 conflicts.
- `37382b66` and `bd402997` are not Tseitin circuits. Their gates are four-input functions written as one binary, four ternary and two quinary clauses (for example `v = ¬c ∧ (a⊕b) ∧ (a↔d)`). Kissat and we extract 168 and 378 XOR gates and merge nothing; everything else is left to sweeping. `37382b66` is the instance behind SweepGap, SweepParity and the G3 sweep arms.
- `0876c518` and `8fa68e4a` are plain AIGs (two binaries and a ternary per gate). Structural hashing finds nothing; the equivalences are found through cuts of two to eight leaves. Kissat's complete pass with depth-2 environments proves 15 of them, so the cones presumably reach deeper than two levels [INFERENCE: cone depth was not measured].

Proof status of the merge sets: six sets checked (`0876c518` 3,535; `37382b66` 6,461 at `k=6`; `bd402997` 8,502 at `k=6`; `ce4345ce` 153; `ddc0720f` 1,346; `8fa68e4a` 5,267), all `verified` by `sat-bench check-proof` on the `check.py` formula; the defining-clause subset is satisfiable in every case (kissat's answer, model not rechecked by our harness). The prototype also asserts every merge against the simulation signatures.

## Set-wide census

`devrace.sh` over all 292 `dev-race` instances, `k=6, N=8`, 120 s per instance, files above 25 MB skipped (4: one random-circuits, three subsumptiontest). 288 analysed. Raw: [`devrace-nofo.tsv`](cut-sweep-census/devrace-nofo.tsv) (fanout rule off), [`devrace.tsv`](cut-sweep-census/devrace.tsv) (rule on).

- 103 of 288 instances have gates on at least half of their variables; 140 have no merge at all.
- Cut sweeping adds at least `max(20, vars/200)` merges over structural hashing on **23 instances**: termination-analysis 5 of 6, miter 4 of 4, software-verification 4 of 5, crafted-cec 3 of 3, bounded-model-checking 3 of 8, fdmus 2, xor-chain 1, unlabelled 1.
- Semantic-gate structural hashing exceeds our congruence merges, units and substitutions by the same margin on **22 instances**: testpattern-generation 5, diagnosis 4, minimal-disagreement-parity 3, hardware-model-checking 2, parity-games 2, software-verification 2, and one each of miter, xor-chain, bioinformatics, cellular-automata.
- Cut merges reach 83% to 99% of the simulation bound on crafted-cec, xor-chain, the two small miters and multipliers, and 26% on miter `8fa68e4a` (5,339 of 20,228), where the rest needs SAT or wider cuts.
- Our counter is not a subset of the census: on software-verification and hardware-model-checking our substitution finds more (244,106 and 128,501 summed) than the prototype's one-orientation DAG (179,414 and 91,786). The census numbers are lower bounds for the technique and say nothing about overlap there.
- Eén's fanout rule ("a single-fanout node need not be a leaf") loses merges on CNF-derived gates: with it, 89 instances had fewer cut merges than strash merges, without it none. Fanout counts go stale when a merge adds sharing.

Named gap families from the 2026-11-24 course: random-circuits and subsumptiontest have no recoverable gates (random-circuits are 8-variable blocks of 240 clauses), equivalence-chain has none that merge, multiplier-circuits gain little (895 against our 1,197 over seven instances). Cut sweeping does not address those.

## Prize: implied equivalences in front of both solvers

Three renamed copies per instance (`sat-scramble seed=1..3`, polarities kept; equivalences computed on the original and renamed with it), 40 s limit, one solver process at a time, conflicts to the answer. `strash` and `cut` arms differ only in the appended clauses. UNSAT answers are `unsat_unchecked` (no proof requested); SAT answers of ours are model-checked by the CLI. Raw: [`prize.tsv`](cut-sweep-census/prize.tsv), [`prize2.tsv`](cut-sweep-census/prize2.tsv).

| Instance | Solver | base | + strash merges | + cut merges |
|---|---|---|---|---|
| xor-chain `37382b66` | kissat | 136,631 / 142,806 / 141,416 | 0 / 0 / 0 | 0 / 0 / 0 |
| | ours | 860,058 / 1,001,168 / 882,385 | 0 / 0 / 0 | 0 / 0 / 0 |
| miter `bd402997` | kissat | 41,377 / 30,173 / 39,265 | 8,074 / 8,253 / 7,680 | 7,814 / 6,785 / 4,510 |
| | ours | 38,538 / 32,479 / 30,503 | 9,463 / 8,745 / 8,775 | 7,043 / 8,205 / 6,526 |
| miter `ddc0720f` | kissat | 11,347 / 17,082 / 15,862 | 18,472 / 11,950 / 19,671 | 1,276 / 484 / 955 |
| | ours | 137,888 / 128,650 / 117,915 | 135,059 / 123,233 / 132,710 | 470 / 1,199 / 727 |
| miter `8fa68e4a` | kissat | 10,202 / 8,602 / 9,316 | same (no merges) | 10,211 / 11,053 / 9,149 |
| | ours | 6,674 / 5,915 / 6,844 | same (no merges) | 4,569 / 4,662 / 5,532 |
| termination `5ba5f821` | kissat | 331,209 / 368,173 / 365,027 | 294,665 / 343,886 / 350,678 | 339,304 / 356,311 / 335,670 |
| | ours | 456,955 / 436,018 / 338,980 | 461,938 / 383,116 / 419,391 | 405,383 / 368,713 / 386,866 |

Solver-reported seconds, same order: xor-chain 4.8–5.2 s (kissat) and 24.8–27.8 s (ours) against 0.01 s with the merges; `bd402997` 1.2–1.8 s against 0.13–0.22 s; `ddc0720f` ours 1.6–1.7 s against 0.02 s. These are single unlocked runs on a shared machine, not a timing claim.

Satisfiable instances, three copies, status and conflicts: crafted-cec `0876c518` base kissat SAT 97,424 / unknown / SAT 10,191 and ours SAT 153,614 / unknown / unknown; with merges kissat SAT 287,697 / 220,113 / 195,238 and ours SAT 70,645 / 430,065 / 169,051. Multiplier `ce4345ce`: kissat solves all six cells (6,874 to 96,556 conflicts), ours 2 of 3 base and 0 of 3 with merges at 40 s. Three copies of a satisfiable instance decide nothing (AGENTS.md: a search perturbation flips about 20 instances per copy); no SAT effect is claimed either way.

## What is established and what is not

Established on these instances:

- The equivalences exist, are local, and are implied by gate definitions alone (six merge sets with checked proofs).
- On `37382b66` all of the sweeping prize is structural hashing over four-input gates that neither congruence implementation recognises. The xor-chain sweep tuning of 2026-11-23/24 was chasing equivalences a truth-table gate extractor finds at the root.
- On plain AIG miters and CEC instances the gain is cut sweeping proper, and it holds for kissat as well as for us on two of three miters.
- Kissat's own complete root sweep finds 15 of the 3,535 on `0876c518`. FMCAD 2026 (Rigi-Luperti et al.) reports that optimized miters need environments of depth 7 to 9; cuts are deep but narrow, which is the shape a BFS environment handles worst.

Not established:

- Any solved-count or PAR-2 effect. Three copies, five UNSAT instances, a front-end prototype.
- Cost inside the solver. The Python pass takes from 0.1 s to a few tens of seconds per instance here; that says nothing about a Rust pass with proof emission.
- Benefit on satisfiable instances, on `dev-hard`, or on any held-out data (none was opened).
- That the one-orientation gate DAG is the right structure. Variables with several definitions, XOR systems without inputs and cyclic definitions are handled by dropping constraints.

Evidence class: neither reference solver ships this, so it is *novel* under AGENTS.md and needs the comparison against kissat and CaDiCaL on instances they do not solve before any solver work is promoted.

## Decision: continue, front-end only

1. Run the front-end (`census.py` + `addeq.py`) before kissat and CaDiCaL on the circuit families of `dev-hard` (miter, crafted-cec, hardware-model-checking, termination-analysis, software-verification, bounded-model-checking) on five renamed copies, proof-checked through the `check.py` formula. Stop if no instance that kissat fails in 60 s is solved by any arm.
2. Only if that holds: semantic gate extraction (truth tables up to four inputs) as an extension of `congruence.rs`. Proof lane: a match of two gates with equal tables over equal inputs is a case split over at most 16 input assignments, the same shape as the existing XOR chain in `congruence_pair`.
3. Then a cut pass between congruence and the first elimination (elimination removed 24,267 of 30,587 variables on `0876c518`, so the gates are gone afterwards). Two proof routes: `2^k` RUP case-split lemmas over the cut leaves and their resolution, or the cone between cut and nodes handed to the existing kitten prover as an environment whose two queries are known to be unsatisfiable.

Ideas taken from the follow-up papers for step 3, untested here: several enumeration passes with different cut priorities and similarity to the candidate partner's cuts (Liu and Young 2025); rerun after merges, since the DAG changes; simulation classes to choose pairs, cuts to prove them, SAT only for the remainder (Sun et al. 2026).

## Reproduction

Ryzen 9 9950X, Fedora, rustc 1.100.0, Python 3.15.2 via uv 0.13.7. Solver built from main `390a459` into a scratch target (`CARGO_TARGET_DIR=/tmp/cutsweep/target cargo build --release -p sat-cli -p sat-bench -p sat-testkit`), `sat-solver` sha256 `0f33e2f739cf5bcd8a91e3a248452dbb20fbafa3c4746815c8505b4aee85f326`; kissat 4.0.4 `tools/bin/kissat` sha256 `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c`. Inputs are the cached decompressed `dev-race` files, `.cache/sat-bench/<manifest sha256>.cnf`. The scripts expect `/tmp/cutsweep` as working directory with the instances linked by short name.

```sh
cd /tmp/cutsweep   # census.py check.py addeq.py devrace.py devrace.sh prize.sh prize2.sh copied here
uv run --no-project python census.py cec-0876.cnf 4,4 6,8 8,8          # per-instance table
uv run --no-project python check.py cec-0876.cnf 8 8 chk-cec-0876.cnf   # merge validation formula
(cd REPO && tools/bin/kissat -q -n /tmp/cutsweep/chk-cec-0876.cnf /tmp/cutsweep/chk.drat; \
  /tmp/cutsweep/target/release/sat-bench check-proof --timeout 1400 /tmp/cutsweep/chk-cec-0876.cnf /tmp/cutsweep/chk.drat)
awk -F'\t' 'NR>1{print $1, $2, $3}' REPO/benchmarks/sets/dev-race.tsv | CUT_NO_FANOUT_RULE=1 xargs -P 2 -L 1 ./devrace.sh > devrace-nofo.tsv
uv run --no-project python addeq.py xorchain.cnf 12 0 st-xorchain.cnf  # strash arm (N=0)
CUT_NO_FANOUT_RULE=1 uv run --no-project python addeq.py xorchain.cnf 8 8 ct-xorchain.cnf
./prize.sh > prize.tsv; ./prize2.sh > prize2.tsv
```

`prize.sh` ran with the fanout rule on (`eq` arm: `0876c518` and `ce4345ce` at `k=8`, the other two at `k=6`); `prize2.sh` with it off (`cut` arm, `k=8, N=8`). The set-wide census ran two workers; the root-counter and prize runs one solver process at a time, unlocked, while another agent's 13-job screen was partly active. Only conflict counts and proof verdicts are used as evidence.
