# Pipatsrisawat and Darwiche — Clause Learning as Resolution (2011)

## Citation
Knot Pipatsrisawat and Adnan Darwiche, “On the Power of Clause-Learning SAT Solvers as Resolution Engines,” Artificial Intelligence 175 (2011). [PDF](../2011-pipatsrisawat-resolution.pdf).

## Problem
Determine whether practically shaped conflict-driven clause learning can match general resolution in refutation proof size, without introducing auxiliary variables or allowing decisions on implied variables or past conflicts (§§1, 3).

## Method
- The CLR model uses unit propagation to saturation, conflict learning, non-chronological backtracking and restarts. Decisions select unassigned, non-implied literals; an extended branching sequence specifies decisions and restarts. Learned clauses remain in the knowledge base (§§3.1–3.4).
- For an entailed clause C, absorption means that for each literal l, falsifying all other literals already causes unit propagation either to conflict or to imply l. Thus C need not actually be learned to provide its unit-propagation power. A 1-provable clause yields a unit-propagation conflict when all its literals are falsified; a 1-empowering clause has some literal for which absorption fails (§4, Definitions 7–8).
- Starting from a given resolution refutation, choose a clause that is both 1-provable and 1-empowering. Guide decisions to force conflicts, retain asserting learned clauses, and restart until the clause is absorbed. Repeat on the original refutation until unit propagation refutes the accumulated database; no obligation to learn each original proof clause (§§4–5).

## Claims
- **Claim 3 verdict: theorem supported with model qualifications; “so the gap is heuristics” is an overstatement.** Theorem 1 and Corollary 1 prove that CLR with *any* asserting learning scheme, including first-UIP, p-simulates general resolution. For n variables and a given resolution refutation π, the constructed proof has size O(n⁴|π|); Theorem 2 constructs the required branching sequence in polynomial time *given π* (§5). The paper permits the bound to depend on input size (§2.1).
- The baseline construction restarts after each conflict, once cascading conflicts have been handled (§6.2). Theorem 3 extends the result to fixed k-bounded-asserting schemes with O(n^(k+3)|π|) proof size; Theorem 4 allows restart intervals bounded by a polynomial in the restart number, including stated arithmetic and Luby policies (§6). These results quantify over allowed decision sequences, not arbitrary practical branching heuristics.
- [INFERENCE] The result rules out a proof-size separation from general resolution for this idealized model, not practical runtime gaps caused solely by heuristics. Finding the short proof, propagation and memory costs, clause deletion, preprocessing, and proof checking remain separate issues; the theorem does not supply a polynomial-time method from the formula alone.

## Evidence & setup
This is a mathematical proof, not a solver benchmark. Proposition 3 bounds absorption of one eligible clause by O(n⁴) proof steps, Proposition 4 relates relevant conflict clauses to trivial resolution, and Theorems 1–2 establish the stated simulation and construction (§§4–5). The given general-resolution proof is an input to the construction, not an efficiently available oracle-free starting point.

Atserias, Fichte and Thurley (JAIR 2011, §§1–2) independently use absorption, dual to 1-empowerment for entailed clauses. Their concrete random-decision, frequent-restart solver gives a high-probability bound for width-k resolution, O(k² ln(kn)n^(2k+1)) conflicts/restarts at probability at least 1/2, rather than an existential polynomial simulation in the length of an arbitrary general-resolution proof. The archived related paper is [here](../2011-atserias-clause-learning.pdf); the referenced `2011-atserias-clause-learning.md` note is not present in this checkout.

## Limitations / caveats
The construction retains accumulated learned clauses and depends on proof-guided decisions; it is not a guarantee for a particular implementation, fixed decision heuristic, clause-deletion policy, or no-restart solver. The theorem concerns UNSAT refutations and resolution proof size, not SAT search, wall-clock performance, or stronger proof systems. Polynomial overhead can still be large (§§3–6).

## Relevance to this project
[INFERENCE] Keep the proof-power claim separate from performance engineering: a correct first-UIP CDCL core with restarts can support the model's ingredients, but practical search and memory policies must be evaluated empirically. Independently check UNSAT certificates and validate SAT models; do not infer that a solver implementation attains the proof-guided bound.

## Reproduction idea
[INFERENCE] For small UNSAT CNFs with independently supplied resolution refutations, implement the paper's proof-guided absorption sequence and retain learned clauses. Check each learned clause and final refutation, count conflicts, restarts and proof steps, and compare with ordinary branching under the same formula; this illustrates the construction rather than establishing the asymptotic theorem empirically.
