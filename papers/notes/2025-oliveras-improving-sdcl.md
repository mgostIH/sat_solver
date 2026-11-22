# Improving and Understanding the Power of Satisfaction-Driven Clause Learning

**Citation:** Oliveras, Li, Wu, Chung and Ganesh, JAIR 83, article 30, 2025, [DOI](https://doi.org/10.1613/jair.1.18286); [PDF](../2025-oliveras-improving-sdcl.pdf). Preliminary version SAT 2023, [DOI](https://doi.org/10.4230/LIPIcs.SAT.2023.18), [PDF](../2023-oliveras-shorter-sdcl.pdf).

**Problem:** SDCL clauses can be long and its empirical success sensitive to branching; how powerful is SDCL theoretically?

**Method:** MapleSDCL uses partial MaxSAT to minimize a trail subset with satisfiable reduct, then conflict analysis to obtain an asserting redundant clause. It uses an adaptive decision-level schedule and keeps only redundant clauses of length at most three in the reported implementation.

**Claims:** The purely positive reduct recognizes blocked clauses in polynomial time, but finding a smallest blocked subclause is NP-hard. With no clause deletion and the matching reduct, an SDCL execution polynomially simulates resolution plus the specified blocked, set-blocked, SPR or PR additions; this existence result is not a practical search-time guarantee.

**Evidence & setup:** Sections 5–6, Table 1: MapleSDCL positive-reduct minimization reports mchess20 at 301 seconds over 10 successful runs versus 7200-second timeouts for listed Kissat and SaDiCaL configurations. Ten executions are reported as average of successful runs, so success count matters; MaxSAT calls reach almost 30% of runtime. Cases include MCB and bipartite matching.

**Limitations / caveats:** The paper reports poor performance on Tseitin and need for specialized branching on PHP; results do not imply general superiority. Executions vary due to MaxSAT internal timeouts. Its checker is modified to account for the formula subset used for PR testing. Section 3 gives a counterexample showing individually redundant additions relative to the original formula need not be jointly safe: later checks must reflect earlier non-entailed additions.

**Relevance to this project:** Keep a precise, versioned clause database and proof dependencies; never reuse PR clauses as globally entailed facts across different assumptions.

**Reproduction idea:** Run the open MapleSDCL configurations on chessboard sizes and randomized/scrambled encodings, include unsolved runs, per-stage time, proof size and independently checked proof results.
