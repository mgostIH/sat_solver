# Target phases and local search

## Citation
Cai, Zhang, Fleury and Biere, [Better Decision Heuristics in CDCL through Local Search and Target Phases](https://www.jair.org/index.php/jair/article/view/13666), JAIR 74 (2022), 1515–1563.

## Problem
Steer complete CDCL toward promising full models while preserving its proof-search behavior.

## Method
Keep a target assignment separate from saved phases. Before decisions, replace it if the conflict-free propagated trail is longer than the saved record. Prefer target values when branching, falling back to saved phase; reset target on rephasing. Optionally extend a promising trail while ignoring conflicts, run bounded local search, use best assignment for rephasing and conflict-frequency counts for variable scoring. Propagation always overrides phase preferences.

## Claims
Authors report improvements especially on SAT application instances, with typically small UNSAT losses; they attribute part of the 2020 competition jump to this family of mechanisms (§1).

## Evidence & setup
§2.4: SAT Competition/Race 2019–2021 and 10,000 spectrum-repacking cases; Glucose, CaDiCaL, Maple and Kissat; Xeon Platinum 8153 2 GHz, 1024 GB, 5000 s cutoff. Kissat local search is inspired by probSAT/YalSAT.

## Limitations / caveats
Our assessment: longest trail is a heuristic, not proof that the branch extends to a model. Benefits depend on solver baseline and budgets.

## Relevance to this project
Target phases are cheap CPU infrastructure and a safe receiver for asynchronous GPU suggestions.

## Reproduction idea
Implement target-only vs phase saving; paired seeds, separate SAT/UNSAT, measure solved and time, no other heuristic changes. Continue if benefit generalizes beyond tuning instances.
