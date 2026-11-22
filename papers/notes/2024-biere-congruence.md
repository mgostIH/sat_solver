# Clausal Congruence Closure

## Citation
Armin Biere, Katalin Fazekas, Mathias Fleury and Nils Froleyks, SAT 2024, LIPIcs 305, article 6, [doi:10.4230/LIPIcs.SAT.2024.6](https://doi.org/10.4230/LIPIcs.SAT.2024.6). `papers/2024-biere-congruence.pdf`. The paper links archived source, data and miter benchmarks.

## Problem
CNF translation can hide duplicate circuit substructures; ordinary CDCL can struggle even on equivalence miters of identical circuits. Identical structure can also appear later during search.

## Method
Syntactically extract AND, bounded-arity XOR and ITE gate definitions from clause patterns. Normalize gate inputs and hash by operator and right-hand side; equal definitions imply equivalent output literals. Union-find representatives and an occurrence-driven queue propagate substitutions through other gates, including cyclic definitions. Derive binary equivalence clauses and substitute globally; unit consequences require propagation. The implementation can generate DRUP proofs.

## Claims
Clausal structural hashing enables scalable congruence closure and substantially improves performance on certain combinational equivalence benchmarks, especially redundant/isomorphic miters; it is not general semantic equivalence sweeping.

## Evidence & setup
Sections 4–9 describe concrete extraction and proof procedures, with source and benchmark archives identified on p. 1. Section 7 and table 13 report test02 at 1.79 s with ITE extraction versus 2023.41 s without it. The paper studies hardware miters and SAT competition benchmarks, not all possible workloads.

## Limitations / caveats
Extraction is syntactic, XOR gate matching is limited to small arity (default four inputs), and arithmetic/sequential equivalence checking are explicitly outside scope. Gates can share clauses: eagerly deleting their defining clauses is unsound; section 8 describes duplicate-aware global subsumption instead. Cost, memory and proof output must be accounted for.

## Relevance to this project
A research-stage pass for circuit-derived and bit-blasted CNFs once proof logging, equivalence substitution, original model reconstruction and incrementality are reliable. This is gate congruence, not full Gaussian elimination of XOR systems.

## Reproduction idea
On held-out isomorphic and optimized hardware miters and ordinary competition formulas, toggle AND/XOR/ITE extraction independently. Measure detection time, recovered gates/equivalences, reduction, propagation, end-to-end solve time and externally checked proofs, including regressions for shared gate clauses.
