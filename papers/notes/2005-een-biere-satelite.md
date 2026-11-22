# Effective Preprocessing in SAT through Variable and Clause Elimination

## Citation
Niklas Eén and Armin Biere, SAT 2005, LNCS 3569, 61–75. [Author manuscript](https://fmv.jku.at/papers/EenBiere-SAT05.pdf); archived at `papers/2005-een-biere-satelite.pdf`.

## Problem
CNF from circuit verification can be much larger than necessary; unrestricted Davis–Putnam elimination can generate exponentially many clauses.

## Method
Replace clauses containing either polarity of a variable with all non-tautological cross-resolvents, only when the implementation's clause-count criterion improves. Alternate with subsumption and self-subsuming resolution, root propagation and, when a gate definition is available, definitional substitution. Track touched variables and added/strengthened clauses; use occurrence lists and 64-bit signatures to filter subsumption candidates.

## Claims
Combined reductions can substantially improve industrial verification solving; definitional substitution shrinks formulas further but is not consistently faster than ordinary distribution.

## Evidence & setup
Sections 5 and figures 1–3: 355 selected IBM BMC instances and an industrial mix of 115, MiniSat 1.13, zChaff and BerkMin, 1800-second timeout, with preprocessing included in solve-time plots. Table 2 gives a small incremental k-induction example. The paper explicitly removed Velev instances because some exhausted memory and the others were already efficiently encoded.

## Limitations / caveats
Equisatisfiability is not full model equivalence: retain eliminated clauses for reverse reconstruction. Later clauses or assumptions referring to eliminated variables require freezing or sound restoration. Occurrence lists cost memory, and reductions do not guarantee faster solving; benchmark excludes some instances.

## Relevance to this project
A foundational post-correctness pass after original-model checking and a clear incremental-variable policy. Maintain proof-compatible resolvent additions and deletion records.

## Reproduction idea
Compare no simplification, BVE, BVE plus subsumption, and full substitution on family-separated verification CNFs. Include preprocessing time, peak memory, reconstruction and original-CNF model checks, proof checking, and incremental queries with frozen variables.
