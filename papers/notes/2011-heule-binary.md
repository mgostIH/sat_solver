# Efficient CNF Simplification based on Binary Implication Graphs

## Citation

Heule, Järvisalo and Biere, SAT 2011, pp. 201–215. [PDF](https://fmv.jku.at/papers/HeuleJarvisaloBiere-SAT11.pdf).

## Problem

Repeated binary-clause reasoning can be too expensive when applied to a fixpoint during CDCL search.

## Method

The binary implication graph contains edges from each negated binary-clause literal to the other literal. Strongly connected components give equivalent literals; a path from a literal to its complement makes it failed. The paper's Unhiding algorithm uses DFS timestamps to approximate multiple binary-based simplifications and an on-the-fly Tarjan variant for equivalences (§§2, 4–6).

## Claims

The authors report that advanced stamping combined with hidden tautology and literal elimination improves Lingeling's application-instance results, while hyper-binary resolution degrades them in their experiments (§7).

## Evidence & setup

On 292 SAT Competition 2009 application instances, a 900-second limit and Core 2 Quad Q9550 hardware, their Table 1 reports 188 solved with advanced stamping without hyper-binary resolution versus 180 without Unhiding. This is the authors' result, not a measurement of this implementation.

## Limitations

Timestamping represents only a subset of implications and the reported evaluation is on an older solver and benchmark collection. Our implementation uses full SCC decomposition and propagation-based probing, not the paper's complete Unhiding algorithm.

## Relevance

The binary graph supplies the roots and equivalences used in probing and substitution. Equivalence rewrites require proof support and special care for later incremental queries.

## Reproduction idea

Compare independently toggled probing and substitution with proof checking on generated formulas and seeded industrial instances; track derived units, substitutions and search conflicts.
