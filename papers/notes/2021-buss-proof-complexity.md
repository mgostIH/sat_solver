# Proof Complexity and SAT Solving

**Citation:** Buss and Nordström, Handbook of Satisfiability, second edition, chapter 7, pp. 233–350, 2021, [DOI](https://doi.org/10.3233/FAIA200990); [author preprint](../2021-buss-proof-complexity.pdf).

**Problem:** Relate SAT algorithm behavior to formal propositional proof systems and resource lower bounds.

**Method:** Survey resolution and stronger systems, proof length, width, space and connections to search and clause learning.

**Claims:** Proof complexity identifies structural limitations of specified systems; polynomial proof existence is different from an efficient algorithm to discover the proof.

**Evidence & setup:** Mathematical survey and cited formal results, not a benchmark comparing solvers.

**Limitations / caveats:** Theoretical models include assumptions about inference rules and resources; conclusions should not be transferred to practical inprocessing or solver variants without checking those assumptions.

**Relevance to this project:** Use resolution-hard families to distinguish representational limits from heuristic failures; distinguish proof size, search time, memory and checking cost.

**Reproduction idea:** Compare PHP and parity/Tseitin instances with a baseline CDCL and certified stronger-rule prototype; plot actual proof size and wall-clock cost separately.
