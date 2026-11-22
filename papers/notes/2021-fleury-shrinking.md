# Efficient All-UIP Learned Clause Minimization

## Citation

Mathias Fleury and Armin Biere, SAT 2021; extended technical report FMV TR 21/3, DOI 10.35011/fmvtr.2021-3.

## Problem

Ordinary recursive minimization removes literals but cannot introduce an earlier implication point to replace multiple literals at one decision level.

## Method

Sections 3–4 process decision-level slices from low to high. Within a slice, walk reasons backwards to find a block UIP, requiring lower-level reason literals to be in the clause or recursively removable. Integrate minimization with shrinking and cache removable/poison information; successful shrinking marks replaced slice literals removable. The asserting literal remains untouched. Theorem 16 establishes trail-redundancy completeness for their algorithm, not globally minimal clauses.

## Claims

The authors report shorter clauses and improved Kissat performance, especially on planning instances. This does not establish a universal speedup.

## Evidence & setup

Section 5 and Table 1: SAT Competition 2020, Xeon E5-2620 v4, 128 GB. Kissat averages 46 vs 110 literals on the main track and 5,398 vs 13,076 on planning, shrinking vs minimization alone; main-track solved 270 vs 267. These are aggregates including unsolved runs.

## Limitations

Satch solved fewer main-track problems with shrinking (196 vs 203). Analysis cost increased; the paper reports 14.3% vs 6.3% time in minimization/shrinking on the main track. Our implementation need not inherit the full algorithm's completeness or linear complexity.

## Relevance

The diagnostic solver learns long clauses; shrinking is proof-compatible resolution using existing reasons, provided each lower-level dependency is justified.

## Reproduction idea

Compare fixed-conflict learned lengths and propagation counts with shrinking on/off, then run proof-checked suites and independent held-out performance tests.
