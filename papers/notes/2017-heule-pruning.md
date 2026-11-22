# PRuning Through Satisfaction

**Citation:** Heule, Kiesl, Seidl and Biere, HVC 2017, pp. 179–194, [DOI](https://doi.org/10.1007/978-3-319-70389-3_12); [PDF](../2017-heule-pruning.pdf).

**Problem:** Resolution-based CDCL has exponential proof lower bounds on pigeonhole families; can search find short stronger proofs without new variables?

**Method:** SDCL tests a positive reduct at nonconflicting trails with a secondary SAT solver; a witness justifies adding a propagation-redundant (PR) blocking clause and backjumping. Reduct satisfiability characterizes set-blocked clauses. Unit-propagated literals can be removed from the blocking clause using the witness argument (sections 3 and 5).

**Claims:** A PR clause need not be entailed: it preserves satisfiability, not all models. Deciding whether a given clause is PR is NP-complete. The prototype automatically produces cubic-size PR proofs for the studied pigeonhole encodings.

**Evidence & setup:** Section 7 and Table 1 compare SDCL Lingeling, GlucosER and Ebddres on standard, sequential-counter and minimal encodings; two Xeon E5-2620 v4 CPUs, 128 GB, 9000-second limit. PHP50 standard: 41,649 SDCL lemmas, while the comparison tools overflow or time out.

**Limitations / caveats:** A narrow synthetic family, specialized autarky decision heuristic and no preprocessing/inprocessing; constructing reducts is expensive. Exponential resolution lower bounds concern the specified families and proof systems, not every CDCL variant with richer transformations.

**Relevance to this project:** Distinguish entailed learned clauses from equisatisfiability-preserving clauses, particularly for assumptions and incremental queries.

**Reproduction idea:** Generate small PHP families and multiple encodings; compare proof length, construction and subsolver time, and independently check PR certificates.
