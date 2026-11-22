# Encoding Redundancy for Satisfaction-Driven Clause Learning

**Citation:** Heule, Kiesl and Biere, TACAS 2019, LNCS 11427, pp. 41–58, [DOI](https://doi.org/10.1007/978-3-030-17462-0_3); [PDF](../2019-heule-encoding.pdf).

**Problem:** The original positive reduct fails to expose useful pruning on certain Tseitin and mutilated-chessboard instances.

**Method:** The filtered positive reduct omits constraints justified by unit propagation and exactly characterizes set-propagation redundancy (SPR). A larger PR reduct exactly characterizes PR; its presented encoding can be exponential in clause width. SaDiCaL uses the filtered version, not the full PR encoding.

**Claims:** Filtering allows more pruning at added construction cost; benchmark proofs go through PR-to-DRAT, DRAT-to-LRAT, and an ACL2 verified checker.

**Evidence & setup:** Section 7 Tables 1–3: on selected Urquhart-s5 instances, filtered SaDiCaL reports 0.58–2.91 s versus timeouts at 3600 s for the compared configurations; proof checking takes additional time. Filtering costs about 3–4 times the ordinary positive reduct on the pigeonhole examples.

**Limitations / caveats:** Selected structured UNSAT families, specialized heuristics and old baselines; full PR reduct is theoretical and not evaluated. Checking overhead is not free, and DRAT alone cannot directly represent arbitrary PR additions without translation.

**Relevance to this project:** Practical proof format and formula-state semantics must be chosen alongside any stronger inprocessing rule.

**Reproduction idea:** Compare ordinary and filtered reducts, recording construction, SAT subsolver, proof translation and independent verification separately on the provided benchmark families.
