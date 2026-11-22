# Predicting Learnt Clauses Quality in Modern SAT Solvers

## Citation
Gilles Audemard and Laurent Simon, IJCAI 2009, pp. 399–404. [PDF](../2009-audemard-glucose.pdf), [proceedings](https://ijcai.org/proceedings/2009/74).

## Problem
Learned clauses accumulate and make propagation expensive; naive aggressive deletion risks removing useful constraints. The question is how to predict a learned clause's future usefulness cheaply.

## Method
Literal block distance (LBD) is the number of distinct decision levels represented among a clause's literals under the current assignment. The initial score is measured at learning; the Glucose implementation can lower the stored score when a clause later serves as a propagation reason. First-UIP clauses with LBD 2 are called glue clauses. The paper combines LBD-based retention with aggressive database reduction, Luby restarts and phase saving.

## Claims
Low LBD correlates with subsequent participation in propagation and conflict analysis on the studied benchmarks; using LBD permits effective aggressive reduction. LBD is a heuristic, not a logical proof of usefulness or a property fixed independently of the trail.

## Evidence & setup
Section 3 and Figure 2 report approximately 40% of learned-clause propagations attributed to glue clauses, on SAT Race 2006 runs with 1000 s cutoff. Section 4, Table 3: on 200 SAT Race 2006 instances the MiniSat baseline solved 70 versus 82 with aggressive reduction and LBD. Section 5, Table 4: Glucose solved 176 versus PicoSAT's 153 of 234 SAT 2007 industrial instances, with 10000 s / 1 GB limits, SATELITE preprocessing and Xeon 3.2 GHz machines. The Glucose comparison includes multiple changes, so does not isolate LBD alone.

## Limitations / caveats
The work's decision-level trend observations do not hold uniformly: its mizh cryptographic family was an exception. Benchmarks and solvers are historical; aggregate solved counts do not imply a universal speedup. Clause locks/reasons and proof logging constrain safe deletion.

## Relevance to this project
After the CDCL core works, add LBD as an experimentally isolated learned-clause retention policy, retaining clauses currently used as reasons. Record propagation and memory cost as well as solved counts.

## Reproduction idea
Compare identical solver builds with activity-based versus LBD-based clause ranking, with and without aggressive reduction; hold restart and branching policies fixed. Record SAT/UNSAT separately, database size, learned-clause use and wall time under fixed budgets, validating models and UNSAT proofs independently.
