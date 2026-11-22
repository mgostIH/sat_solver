# Learning Shorter Redundant Clauses in SDCL Using MaxSAT

**Citation:** Oliveras, Li, Wu, Chung and Ganesh, SAT 2023, LIPIcs 271, 18:1–18:17, [DOI](https://doi.org/10.4230/LIPIcs.SAT.2023.18); [PDF](../2023-oliveras-shorter-sdcl.pdf).

**Problem:** Long redundant clauses and branching sensitivity limit satisfaction-driven learning.

**Method:** MapleSDCL uses MaxSAT to find shorter redundant clauses, followed by conflict analysis; it retains the underlying CDCL branching heuristic.

**Claims:** On tested mutilated chessboard problems it outperforms CDCL baselines without altering the branching heuristic.

**Evidence & setup:** Conference abstract and evaluation study mutilated chessboard and matching formulas; the extended [2025 article](2025-oliveras-improving-sdcl.md) reports further experiments and theory.

**Limitations / caveats:** These are structured instances, not evidence of general improvement; the journal version adds results not claimed for this conference paper.

**Relevance to this project:** MaxSAT minimization provides a concrete later SDCL experiment, with overhead and certification measured.

**Reproduction idea:** Compare MapleSDCL with and without minimization on the same instances, including all failures and subsolver time.
