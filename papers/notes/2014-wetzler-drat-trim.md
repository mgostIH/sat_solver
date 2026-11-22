# DRAT-trim: Efficient Checking and Trimming Using Expressive Clausal Proofs

**Citation:** Wetzler, Heule and Hunt, SAT 2014, [DOI](https://doi.org/10.1007/978-3-319-09284-3_31); [PDF](../2014-wetzler-drat-trim.pdf).

**Problem:** Efficiently verify and trim UNSAT certificates including stronger redundancy steps than reverse unit propagation (RUP).

**Method:** Check clause additions by RUP or RAT on a pivot; deletion records update the active formula. Backward checking marks needed clauses and can output trimmed formula, optimized proof and dependency graph.

**Claims:** RAT additions preserve satisfiability, not necessarily models. Proofs end with the empty clause. DRAT checking is separate from validating a SAT model.

**Evidence & setup:** Section 6 reports one example taking 91 seconds to check versus 95 seconds solving, and comparison on the SAT Competition 2009 application suite; these are historical measurements, not a runtime guarantee.

**Limitations / caveats:** Standard DRAT checks RAT, not arbitrary PR steps directly; use an appropriate translator/checker. Deletion order, pivot and active database matter.

**Relevance to this project:** Emit a simple RUP/DRAT proof from the initial CDCL solver and validate it externally against the exact original CNF.

**Reproduction idea:** For small UNSAT instances record proof and check it; deliberately corrupt a learned addition and confirm rejection, also measuring proof size and checking time.
