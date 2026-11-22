# Inprocessing Rules

## Citation
Matti Järvisalo, Marijn J. H. Heule and Armin Biere, IJCAR 2012, LNCS 7364, 355–370. [Author manuscript](https://fmv.jku.at/papers/JarvisaloHeuleBiere-IJCAR12.pdf); `papers/2012-jarvisalo-inprocessing.pdf`.

## Problem
Combining simplification, learning and deletion during search is subtle: satisfiability-preserving rules need not preserve every model, and treating learned clauses as interchangeable with irredundant clauses can be unsound.

## Method
A transition system tracks irredundant clauses, redundant clauses, and a reconstruction stack. LEARN, FORGET, STRENGTHEN and WEAKEN preserve a satisfiability invariant. Instantiate their conditions with resolution asymmetric tautology (RAT); reverse replay of literal–clause pairs reconstructs a model. Variable elimination, blocked clause operations, resolution and extension are expressible in the framework.

## Claims
The framework provides sound combined inprocessing and linear-time reconstruction under its RAT instantiation; it exposes incorrect shortcuts in blocked clause addition and elimination.

## Evidence & setup
Propositions 1, 5 and 6 provide formal arguments; section 7 gives counterexamples. Table 1 compares Lingeling 587f variants on 2009/2011 application instances: 196/164 solved with inprocessing, 184/159 with preprocessing alone, 170/156 with neither, 900 seconds and 7 GB. Figure 1 studies incremental bounded model checking.

## Limitations / caveats
Generic rule preconditions are semantic, not a cheap implementation algorithm; concrete redundancy tests and their interaction must be justified. The empirical comparison is an old single-solver ablation, not a universal benefit. A removable learned clause cannot casually justify removing an irredundant clause.

## Relevance to this project
Use the state and reconstruction invariants to design correct transformations, clause lifetimes and independently checkable UNSAT proofs before interleaving them with search.

## Reproduction idea
Encode the paper's section 7 incorrect-rule counterexamples as small regressions. Compare root-only simplification against inprocessing using verified results, proof checking and identical scheduling budgets.
