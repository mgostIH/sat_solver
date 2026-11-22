# An Extensible SAT-solver

## Citation
Niklas Eén and Niklas Sörensson, SAT 2003, LNCS 2919, pp. 502–518 (published 2004), doi:10.1007/978-3-540-24605-3_37. [Extended version PDF](../2003-een-minisat.pdf); [publisher](https://doi.org/10.1007/978-3-540-24605-3_37).

## Problem
Describe a small, complete CDCL solver in sufficient implementation detail to make extensions and incremental applications practical.

## Method
Maintain assignments on a trail with decision levels and reason clauses, propagate with two watched literals, analyze conflicts to learn asserting clauses, backjump, and use activity-based decisions and restarts. The incremental interface uses assumptions to pose related queries without reconstructing the entire solver.

## Claims
A compact solver can be efficient and extensible; its design provides a concrete basis for embedding SAT in larger systems. These are engineering and empirical claims, not a claim that this historical solver matches modern competition solvers.

## Evidence & setup
The archived document is the extended 1.2 version, not necessarily the proceedings pagination. Its PDF has custom fonts that the local PDF text extractor failed to decode reliably; implementation details above are corroborated by the [publication abstract](https://research.chalmers.se/en/publication/74325) and the discussion of MiniSat in Biere and Fröhlich (2015), sections 1–2. Numerical results are deliberately not transcribed from the garbled extraction.

## Limitations / caveats
Historical benchmark results and the precise implementation reflect the early 2000s. Incrementality must not be confused with unrestricted preprocessing or with assuming a failed query proves the base formula unsatisfiable.

## Relevance to this project
Use as the baseline for a small auditable CPU engine: explicit trail, reasons, propagation queue, watches, first-UIP learning and assumptions. Independently check models and later proofs.

## Reproduction idea
Implement basic nonchronological CDCL; compare decisions, propagations, conflicts and query results against MiniSat on fixed DIMACS inputs and sequences of assumptions, including contradictory assumptions and repeated queries. Check SAT models against the original input.
