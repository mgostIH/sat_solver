# Small CNF interfaces: spectral nomination and certified free clauses

## Question and test

Can a cheap scan find a small set of variables separating two substantial CNF regions, and do clauses over those variables save global search? Test the value of the clauses first, not a new solver integration. The default solver is unchanged. Development data only, Ryzen 9 9950X, pinned production Rust auto3 and Kissat 4.0.4. One thread per solver; batched solver runs use the repository machine queue. Frozen rules, code, inputs and receipts are in the data archive.

Build the variable–clause incidence graph, use its largest connected component only when it owns at least 70% of clauses, and nominate side labels with a two-start BFS sweep, incidence METIS, or a normalized two-step random-walk spectral direction (up to 24 LOBPCG iterations, five threshold quantiles). Given a labelling, each clause containing both labels gives every left/right variable pair in it a cross edge. Cover those edges by deleting variables, not clauses. A matching of nine disjoint cross pairs rejects that labelling cheaply. On surviving candidates, a unit-capacity flow computes the exact minimum cardinality cover for those labels: source capacity 1 into left variables, infinite left→mixed-clause→right arcs, capacity 1 from right variables to sink. No primal cliques are materialized. Accept width 1–8 only if after the cut each side retains at least 64 clauses and 15% of the original component's clauses. The min-cover is exact for its labelling; the search over labellings is not.

The frozen `dev` + `dev-wide` union has 125 unique parents: 90 examined, 34 size-capped (160k declared vars, 320k clauses, or 1.3M literal entries), one already fragmented. None of the three nominators found a usable cut. Every one of 450 raw BFS and 450 raw spectral thresholds had a matching lower bound above eight; METIS had 89 such misses and one thin but unbalanced miss.

Before opening supplemental outcomes, register a broader development-only union (`dev`, `dev-wide`, `dev-race`, `dev-hard`) and the same scan after root unit propagation. Add an exact one-variable test using incidence low-links and subtree clause counts. No failed-literal probing, elimination, clause learning or held-out cases. The root probe reuses the original reason clauses for fixed literals on both sides of each selected split; both local inputs therefore remain verbatim-subsets of the original. Root contradictions in the shape probe are not scored UNSAT answers.

## What was found

| Probe | Parents examined | BFS | METIS | Exact one-variable cut | Spectral |
|---|---:|---:|---:|---:|---:|
| Initial raw | 90 | 0 | 0 | — | 0 |
| Broader raw | 487 | 0 | 0 | 0 | 3 |
| Root residual with assignments | 204 | 0 | 0 | 0 | 1 |

The broader union has **644 distinct parents**, not 125 + 644. It skips 146 for size; 6 raw inputs were already fragmented and 5 too small. The root scan had no assignments on 283, a propagation contradiction on 6, fragmentation on 4, and 1 too small. Raw and residual spectral paths found four distinct candidates; all had **width eight**, our cap. Raw: XOR-chain `7ca897ac` (282/64 clauses), random-graph XORSAT `a5455ab7` (256/64), and genurq `c3cc6d7d` (74/76). After 42 root assignments: dining philosophers `137ce786` (429/98, out of 528 clauses in the main residual component). Width-one exact found none under the stated balance. This is evidence of scarcity under the examined representation, cut budget and masks, not a lower bound on the true separator width of these graphs.

Summed nomination time on the 487 raw cases: BFS 1.684 s, exact articulation 1.645 s wall including helper startup, spectral 5.011 s, METIS 14.294 s. Flow checks/exports added less than 0.5 s to any method. The spectral cap reports iteration warnings on 363 raw and 185 residual cases: these are approximate directions, not converged eigensolves. Cut validity is independent of their residual because it is checked by the exact flow and clause scan. The data do not show that a stronger eigensolve, more split quantiles or another balance objective would have the same reach.

## Does an exact interface remove search?

For each side, try all assignments on the separator with a per-query cap (120 ms wall) and per-case mining cap (8 s); unknown is not blocked. A local refutation of a row is converted into a proof of its blocking clause by guarding each RUP addition with the negation of the row and ignoring deletions. Independently check the entire guarded prefix in a selector challenge against the original CNF plus “at least one of these boundary clauses is false”, using the SAT-bench canonical parser and forward RUP-only drat-trim (`-U`). Only certified clauses may be preloaded. Rotate original clauses, projected clauses and the checked proof prefix under one variable bijection, with fresh clause order and no polarity flips. For checked host UNSAT, compose that prefix with the solver suffix and check against the original, not the augmented input. SAT models are also checked against the original.

Two manufactured controls make the mechanism observable. Each eight-pigeons/seven-holes block is guarded by a binary assignment to two shared variables. In the first CNF all four assignments are impossible; in the second one remains. Projection certifies four and three boundary clauses respectively, including all local rows. The spectral finder recovers the exact 2-variable interface on the contradictory control. Across five renamed orders per control, all original-CNF refutations and models checked for both hosts with and without the hints. Rust's summed conflicts on the ten orders dropped from 69,505 to zero; Kissat's from 84,151 to zero. That establishes the mechanism, not a deployment gain. The control was deliberately built to have an informative boundary.

### Real parents

| Parent | Certified boundary clauses | Of those, not found by original-CNF unit propagation under the same row | Mining + independent check |
|---|---:|---:|---:|
| genurq `c3cc6d7d` | 224 | 224 | 5.46 s |
| dining philosophers `137ce786` | 254 | 12 | 6.23 s |
| XOR-chain `7ca897ac` | 56 | 56 | 8.04 s |
| random-graph XORSAT `a5455ab7` | none published | — | 38.01 s, checker cap |

The three certified results were preloaded on five fresh orders each, no mining charge, 12 s per arm, 13 locked workers. Both hosts checked models on all ten SAT cells with or without hints. Condensing genurq and dining philosophers into many whole-row clauses did not produce a practical win: both SAT parents were already easy, and Rust's counted work grew on both. The mining cap classified only 170/512 local side-rows on `7ca897ac`; publish 56 proved clauses, not a complete projection. On `a5455ab7`, 35 candidate rows led to a 26.17 MB guarded prefix and the collective RUP check timed out at 30 s. No hint or solve claim on that parent. The first run's regional conflict fields were missing because of a whitespace-sensitive parser; they are not zero evidence. The separate unit-propagation audit and host counters do not use that field.

Only `7ca897ac` gave a meaningful free-clause lead. Kissat moved from **1/5 to 4/5** in timed UNSAT assertions, three gains and no losses; Rust moved **1/5 to 1/5**, on different orders (+1/−1). The timed assertions are explicitly `unsat_unchecked`. Separate 30 s producing / 120 s checking replays verified the three Kissat gains on the exact original inputs, with proof-producing times 6.54, 8.71 and 12.07 s; the last is just above the proof-free limit. One other Kissat hint proof was inconclusive, not rejected. The longer Rust proof lane had 3/5 original-CNF off checks and 1/5 with the hints, so the lead was not a robust improvement across hosts.

### Charge the useful side and compare its exact output for free

In the original projection on `7ca897ac`, 6.600 of 6.720 s regional solver wall went to the 282-clause side; it contributed no clause. All 56 came from the 64-clause side. Without retuning the finder, it recovered the **same eight variables and same two clause subsets** (up to swapping sides) on all five renamed inputs. Thus routing this named case was both cheap and order-stable; routing alone wasn't the reason the gain vanished.

In a registered follow-up, pass in that known split, mine only the smaller side, and charge the actual per-order discovery, checking, and Kissat solve inside one 12 s allowance. Each ran all 256 regional rows. This cut the projection charge to 3.41–3.81 s and checked 128 clauses per order. Off, its exact twin, and charged projection each decided **1/5** (timing assertions unchecked); pooled PAR-2 was 20.39, 20.42 and 21.02 s, respectively. No candidate-only charged answer. Recognition was measured independently, not charged to this known-split comparison.

Charge wasn't the entire explanation. Preloading the **exact same 128-clause files** with discovery free also left off and Kissat-hint at **1/5** in the 12 s timing lane. The 128 clauses exclude precisely the even values of the eight-bit interface, encoding one parity relation as individual forbidden rows. The stronger full set did not preserve the partial set's search effect. The prior [exact GF(2) proof route](2026-11-24-algebra-prize.md), with the pinned PGPBS backend, proved all five originals instead: 0.136–0.160 s producer, **0.245–0.338 s producer plus independent DRAT check**. It extracted 87 equations, rank 86. For this family, solving the algebra beats partial boundary preloads.

## Decision and work ledger

**Do not port a balanced-separator pass from this result.** The mechanism works on modular controls, and a cheap spectral nominee found thin interfaces the tested graph controls missed. But usable cuts were rare in the bounded census, and the one real free-clause win did not transfer to the charged pipeline or beat the established algebraic path. The more informative next test would start with genuine non-parity modules (e.g. modular verification encodings) or small *unbalanced* regions, and ask whether a few short, checked interface consequences help the host at zero discovery cost. That is different from spending more eigensolver iterations to improve a graph cut score. Open: wider or nested separators, root transformations beyond unit propagation, and replacement of full row enumeration by smaller reasons or compact relations.

| Phase | Cells | Measured elapsed or completion span | Summed solver CPU | Summed independent checker wall |
|---|---:|---:|---:|---:|
| Initial, extended raw, and root censuses | 1,413 scan cells | 61.82 s elapsed | — | — |
| Projection, two controls + four real parents | 6 cases | 58.73 s elapsed | see projection receipts | included, separated in receipts |
| Proof-free and checked control solves | 80 | 1.64 s incl. rotation and queue | 1.85 s | 2.15 s |
| Real free comparison | 60 | 24.01 s completion span | 216.00 s | — |
| XOR composed original-CNF replays | 20 | 128.02 s completion span | 370.20 s | 526.09 s |
| Charged known-split run | 15 | 18 s batch elapsed | 164.75 s | projection checks inside charged workers |
| Equal 128-clause free ablation | 10 | 12.13 s incl. queue | 106.59 s | — |
| Prior algebraic control | 5 | 0.09 s completion span | 0.71 s | 0.65 s |

Elapsed, completion spans and worker sums are distinct. In the charged arm the smaller region's SAT calls took only 0.25–0.27 s per order; separate **per-row proof checking** took 3.01–3.41 s, though the final collective checker took only 0.053–0.064 s. In a future miner, test keeping the collective original-input RUP verification and dropping the redundant per-row checker, plus a persistent regional solver instead of subprocesses. Neither change makes the 128-clause search effect better, and neither was shipped. The largest confirmed verification cost came from full replay proof suffixes (173–256 MB each on the three timed gains), not constructing the separator.

## Reproduction

[Protocols, scratch source, raw records and selected artifacts](2026-11-25-separator-pilot-data.tar.xz), SHA-256 `0429e6dc305a0ed5055def854c4f58fe194a5d4e9e3b1fdb85d6b750fc59bb62`. Use Python 3.13 via `uv`, NumPy `2.5.5`, SciPy `1.18.1` and PyMETIS `2025.2.2`; set `OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1`. Compile `art-cut.cc` with `g++ -std=c++20 -O3` into scratch `bin/art-cut`. Place pinned helper binaries listed in `binaries.sha256` in `bin/`. Start with `find.py --repo REPO` and then `--cohorts dev dev-wide dev-race dev-hard --probe raw|root --articulation` for the supplement. `prep.py` creates controls, materializes exact subset regions and rotates certified inputs with `seeds.txt`; `project.py` mines and checks them. `race.sh` is the matched free and composed-proof lane; `charged.sh run` is the separate known-split charge. Queue commands and logs are archived. The first replay driver returned nonzero because its reporter treated an inconclusive proof as a hard error; the complete receipts were retained, and the corrected reporter classifies that cell as inconclusive, without a solver rerun. Raw multi-hundred-MB host proof streams are not archived.

From a clean archive extraction, the raw/residual census, paired real/replay, free-128, exact split-stability, and charged summaries reproduced byte-for-byte. Bulk solver proofs were discarded after checking.
