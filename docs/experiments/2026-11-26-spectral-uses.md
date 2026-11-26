# What a spectral embedding of the formula is worth to the solver

2026-11-26. Follow-up to the [separator pilot](2026-11-25-separator-pilot.md), which asked one question of the eigenvectors (do they find small balanced cuts) and got "rarely". This note asks the others: does the variable graph's low spectrum carry information that the search could use for ordering, branching, clause retention or phases? Each use gets a premise check that costs minutes before anything is built, in the order "what would the solver gain if the information were free".

Hardware: Ryzen 9 9950X. Baseline binaries: commit `2b2f04a`, copied to `/tmp/review-bins/` (`sat-solver-2b2f04a` sha256 `044abb18…`, `sat-bench-2b2f04a` `11bf9a1b…`, `sat-scramble-2b2f04a` `c8063388…`); kissat 4.0.4 (`tools/bin/kissat`). Development data only: the pool is the 658 dev-split candidates of pool v2 (`dev-race` ∪ `dev-confirm` ∪ `dev-hard`), which is not selected by solving time, so it has no bias towards the original variable order.

## Plan, written before any result

### O. Is there information in the order, and does a structure-derived order recover it?

A scramble (`sat-scramble`) renames variables and shuffles clauses and literals. The project has measured that this costs solved instances (255 against 242 and 251 of 292 on `dev-race`, 2026-11-23), but `dev-race` was selected by kissat's time on the original order, so the size of the effect is unknown. If the encoder's order is worth something, an order computed from the formula alone could give it back to inputs that lack it, and that is the cheapest thing a spectral embedding can do: sort the variables along the Fiedler vector.

Variants of every pool instance, built by `scripts/spectral/variants.py`:

| Variant | Content |
|---|---|
| `orig` | the input as distributed |
| `scr2611`, `scr2612` | `sat-scramble seed=N flip=0` (seeds fixed after the order code was frozen) |
| `spec` | from `scr2611`: variables sorted along the Fiedler vector of the variable graph (per component, LOBPCG with algebraic multigrid, residuals recorded), clauses sorted by the mean position of their variables, literals ascending |
| `specrev` | the reverse of `spec`; an eigenvector's sign is arbitrary, so this is a second draw of the same structure |
| `rcm` | from `scr2611`: reverse Cuthill–McKee order, same clause sort. The control for "is the eigen-solve needed" |

The structured variants see only the scrambled copy, never the encoder's order. All are the same formula up to renaming (checked by mapping clause multisets back).

Arms: our default at `--tick-limit 5300000000` on all six variants (deterministic, so run at 28 jobs; wall timeout 100 s as a safety limit, expirations counted as unsolved and reported); kissat at 20 s wall, 13 jobs, on `orig`, `scr2611`, `spec`, `rcm`. Kissat numbers variables by first occurrence in the clause stream (`tumble`, `import.c`), so it cannot see variable names at all: its arms measure clause and literal order only.

Criteria, per host:

- **O1, the prize.** `orig` against each scrambled copy: solved counts, one-sided sign test on discordant instances, and the geometric-mean cost ratio (ticks for us, seconds for kissat) on instances both solve. The encoder's order is worth something if `orig` beats both copies at p < 0.10, or the cost ratio is above 1.10 against both. Reported also for the instances whose original order has locality at all (mean log2 clause span at least one bit below a random renaming).
- **O2, recovery.** `spec`, `specrev` and `rcm` against `scr2611`, same statistics. A structured order helps if it gains at p < 0.10 or has a cost ratio below 0.91; a gain of `spec` with a loss of `specrev` is direction noise, not a result.
- One order of an instance is one draw. With about 20 to 30 status flips between two orders of the pool, a net difference under about 10 instances is not distinguishable from zero here; the cost ratio on the several hundred commonly solved instances is the more sensitive number.
- Stop: neither O1 nor O2 means no order pass is built. O2 for `rcm` as well as `spec` means the eigen-solve is unnecessary. O2 for `spec` only motivates an approximate eigen-solve inside the solver, to be gated like any other default.

### S. Are the solver's own signals smooth on the graph?

The proposals that put an embedding inside the search (a low-rank activity added to the branching score, clause retention by spectral dispersion, phases from a sign pattern) all assume that some solver signal is concentrated in the low modes. That is measurable on traces before anything is built. A scratch `--conflict-trace` (branch `spectral`) records, per conflict, the variables bumped, the learnt clause with its glue, and the learnt clauses used as antecedents.

- **S1, compressibility.** Per instance: the fraction of variance of the bump counts (whole run and per 2,000-conflict window, raw and `log1p`) explained by the first 16 and 64 eigenvectors, against three controls of the same dimension: a random subspace, degree-quantile buckets, and contiguous blocks of the RCM order (a partition that costs one breadth-first search).
- **S2, prediction.** What a branching score needs is not compression but foresight: does adding the low-rank projection of the recent bump counts to the counts themselves predict the next window's bumps better than the counts alone? Measured as the share of the next window's bump mass on the top 1% of variables by score, with the mixing weight chosen per instance in the embedding's favour, against the same construction with a one-hop neighbour average instead of the projection.
- **S3, clause dispersion.** In runs with learnt-clause reduction off (so that every clause's later use is observed): does the spectral dispersion of a learnt clause predict whether it is used as an antecedent later, among clauses of the same glue and size class? Reported as the within-stratum AUC (0.5 is no information) next to the count of RCM blocks the clause touches.
- **S4, phases.** For satisfiable instances: the number of clauses falsified by sign patterns of a signed embedding, against all-false (our initial phase), the Jeroslow–Wang polarity and what the solver's own local search reaches from them.

Stop per item: no premise, no build. A use whose control of equal cost (degree buckets, RCM blocks, one-hop average, Jeroslow–Wang) does as well is credited to the control.

## Amendments

Made while the runs were going, each before the result it affects was read:

- **Budget.** The first arm (`orig`) ran at 5.3·10⁹ work ticks; every later arm ran at 2.65·10⁹ to halve the machine time, and all arms are read at 2.65·10⁹. The solver is deterministic in work ticks, so a run with a larger limit read at a smaller one is exact.
- **Wall limit.** 100 s was too short under 28 jobs plus analysis load: 15, 49 and 3 runs of `orig`, `scr2611` and `spec` hit it before the tick budget. All 67 were rerun with a 900 s limit; none of them solves within the budget, so the first numbers stand. Later arms used 300 s and 16 jobs and had no wall timeouts.
- **One instance** (`354c2088…`, 367k variables) is missing from the structured variants: the multigrid setup of its eigen-solve reached 13 GB and did not finish in 15 minutes. Arms are compared on the 657 instances present in all.
- **Arms dropped:** `specrev` (after `spec` showed nothing), kissat on `rcm`. **Arms added** to find out why (sections "Why" below): variants that change one aspect of the original order at a time, a decision-prior counter, partial correlations in the bump traces, phase hints run in the solver, and kissat's `reorder` with our port of it.
- **Convergence records.** The driver logged in submission order and was killed while one instance hung, so only 76 of the 657 Fiedler solves had their residuals recorded. Residuals and the rank correlation with the file's numbering were therefore computed in a second pass with the same code and seed on the original files (`fiedler.jsonl`): that is the eigen-solve behind the `specnames` variant, and the same graph as the `spec` variant's up to renaming and the ring order of long clauses. The orders used in the arms come from the first run.
- **S2's "top 1%"** is 1% of the variables but at least 32, which is more than 1% on 11 of the 37 traced instances (at most 6%).
- **S3 does not observe every clause's later use**, as its plan assumed: with reduction off, clauses are still deleted by eager subsumption and rewritten by inprocessing, and a clause is identified by a hash of its literals. The test is reported on the clauses that survive their observation window and on all of them (S3 below).

## Results in one table

| Use of the embedding | Premise or prize | Verdict |
|---|---|---|
| Variable and clause order (O) | Fiedler order 242 solved, scrambles 244 and 244, original 256 of 657 at equal work | no gain; the original order's gain is real but small, and is not locality |
| Low-rank conflict activity (S1, S2) | adds +0.0000 (median) to the share of next-window bumps caught; partial correlation −0.005 | no premise |
| Clause retention by dispersion (S3) | within-class AUC 0.508, sign differs by family | no premise |
| Phases from eigenvector sign patterns (S4) | 51–52% agreement with a model, chance level | no premise |
| Phases from the polarity field spread over the signed graph, no eigenvectors (S4) | in place of the constant start and targets: 473 against 474 on four copies, families trade. Beside the all-false target: +32 on three exploratory copies, then +9 on two confirmation copies (p = 0.32, rule asked for 0.10) | not confirmed; positive on five of five copies (+4 to +15 of 327); nothing merged |
| Degree prior, kissat's `reorder` (found through S1) | kissat with and without: 297 and 296 of 658; ours 250 and 244 | no prize in either solver |
| Order as memory layout (M) | a full scramble runs the 48 largest instances at 0.5 to 0.7 of the original's rate in all three solvers; a breadth-first numbering gets most of it back there; no structured order is reliably faster than the encoder's | no gain on inputs as distributed; renamed copies are slow copies |
| Not spectral, found on the way: huge pages (M) | 0.93 to 0.94 of the wall time at an identical search | applied in `sat-solver` and `sat-bench` (commit `d180476`) |

## Why there is no speed-up from the embedding

Each check gave the embedding to the solver for free: computed offline, with its cost not charged. None found a gain, so the question is not how to make the eigen-solve cheap. The reasons differ by use; the sections below hold the evidence, and for each reason the line says how far the evidence goes.

1. **For branching, the solver's own per-variable history is the better signal, and the neighbourhood adds nothing measurable to it** (S1, S2; measured). A variable's recency-weighted bump count correlates 0.86 with its bumps in the next 2,000 conflicts; a neighbour average, a projection on 16 or 64 eigenvectors and a block average reach 0.2 to 0.3 and, given the own score, a partial correlation whose median is within ±0.01. Added to the score with the best of five weights they move the share of next-window bumps caught by at most 0.008. Conflict participation is concentrated (1% of the variables take 29% of a window's bumps) and follows the degree more than the spectral position; a smooth low-rank field represents neither.
2. **For clause retention, glue and size already say most of what dispersion says** (S3; measured, on clauses identified by hash). Dispersion separates used from unused clauses at AUC 0.69 on its own and 0.52 inside a class of equal glue, size and recent use, with a sign that differs between instances.
3. **For phases, sign patterns of a truncated eigenbasis are far from a model, and a static hint competes with targets the solver already has** (S4; the first measured against one model per instance, the second observed). Sign patterns of the top eigenvector and of a 16-mode projection agree with the recorded model on 51% to 52% of the variables, the plain polarity field on 72%. The full-spectrum version of the same idea needs no eigenvectors (twelve conjugate-gradient steps). Put in place of the constant start and both constant targets it changes which families are solved without changing how many (which of the three replacements does it was not isolated). Kept beside the all-false target it gained on each of five copies, but in the pre-registered run by +5 and +4 of 327, with 35 and 32 instance-copies changing status: p = 0.32.
4. **For the order as a search heuristic, the differences between orders are mostly a lottery, and what is systematic is a few percent** (O; measured). Ten orders of the pool differ pairwise in the status of 35 to 58 of 657 instances and solve 242 to 256; the same order can lead by 12 at one budget and by none at half of it. The two Fiedler orders are at the low end of that spread (242 and 244), inside its noise. Kissat's degree-based reordering, the cheap relative of a structural prior, is worth nothing in kissat or in our port.
5. **For the order as memory layout there is a large effect, and the encoder has already collected it** (M; measured as rates on two panels, not as time to solution). On the largest instances a full scramble runs at 0.5 to 0.7 of the original's rate, in our solver and in both references. A numbering derived from the structure gets most of that back for a scrambled input; no structured order is reliably faster than the numbering the files come with.
6. **The eigen-solve itself is not small beside a 20 s budget**: median 0.14 s, 90th percentile 7 s, up to 210 s for one Fiedler vector per component with multigrid-preconditioned LOBPCG on the CPU. A GPU would shorten that; points 1 to 5 say there is nothing to buy with it.

What the work found that is worth something is not spectral: huge pages (6% to 7% of wall time at identical search, section M, now applied), the cost of fully renamed copies in wall-clock runs and a cheaper kind of copy (section M), a phase hint that keeps the all-false target and takes the place of the all-true one (an unconfirmed lead of a few instances per copy, section S4), and two things about the present code that the phase runs brought up: probing overwrites the saved phases, and tick-limited runs skip the lucky phases (section "Observations").

## O. Order

### Locality of the orders

Mean log2 clause span (highest minus lowest variable number in a clause, plus one), in bits below the scrambled copy, over the 657 instances ([`spans.jsonl`](2026-11-26-spectral-uses/spans.jsonl)):

| Order | Median | At least 1 bit | At least 4 bits |
|---|---:|---:|---:|
| original | 1.21 | 52% | 25% |
| first occurrence in the original clause stream (kissat's numbering) | 1.46 | 60% | 26% |
| RCM | 1.54 | 70% | 15% |
| Fiedler | 2.53 | 82% | 27% |

- The Fiedler order is the most local order measured. Counting only differences of half a bit or more, it is more local than RCM on 417 instances and less on 10, more local than the original on 343 and less on 137 (449 and 204 without the margin).
- **The pool splits in two.** 340 originals have locality (median 3.9 bits; the Fiedler order reaches 3.6 on them, RCM 2.2). 317 have none (median 0.02 bits). On 116 of those this Fiedler order is under one bit below the scramble as well (RCM finds a bit or more on 11 of the 116). On 128 of the 317 (150 of all 657) the Fiedler order is two bits or more below the original file.
- **The structured orders are outputs of one construction on one copy**, not invariants of the formula: the variable graph (`order.py`) joins the variables of a clause of up to 12 literals pairwise and those of a longer clause in a ring in the order the file lists them, so a different literal order in the copy gives a slightly different graph.
- **The Fiedler order of a file is not its encoder's order.** Rank correlation of the Fiedler position, computed on the original file (the numbering of `specnames`), with the file's variable number, as absolute value: median 0.31 on the 340 local originals (above 0.8 on 40, above 0.5 on 124), 0.04 on the rest ([`fiedler.jsonl`](2026-11-26-spectral-uses/fiedler.jsonl)). Two numberings of similar aggregate locality, mostly unrelated.
- Eigen-solves (second pass, original files): 2,072 components of 64 or more variables. Relative residual ‖Lu − λu‖/λ: median 1.4·10⁻⁷, 99th percentile 0.008, above 0.01 on 20 components and above 0.1 on 4 (largest 0.19). Median 0.14 s per instance, 90th percentile 7 s, largest 210 s (six workers, machine busy); one instance did not finish (Amendments). An order needs no more accuracy than this, but as a load-time step in the solver this stack is too slow on the tail.

### Solved at equal work

Our default, 2.65·10⁹ work ticks, 657 instances. "Gained" and "lost" are against `scr2611`; the cost ratio is the geometric mean of work ticks on instances both solve.

| Arm | Solved | SAT | UNSAT | Gained | Lost | Sign test p (two-sided) | Tick ratio (95%) |
|---|---:|---:|---:|---:|---:|---:|---|
| `orig` | 256 | 121 | 135 | 31 | 19 | 0.12 | 0.915 (0.839 to 0.999) |
| `scr2611` | 244 | 118 | 126 | | | | |
| `scr2612` | 244 | 119 | 125 | 18 | 18 | 1.00 | 0.969 (0.897 to 1.046) |
| `spec` (Fiedler, from `scr2611`) | 242 | 115 | 127 | 25 | 27 | 0.89 | 0.966 (0.870 to 1.073) |
| `rcm` (from `scr2611`) | 248 | 116 | 132 | 26 | 22 | 0.67 | 0.943 (0.856 to 1.040) |

- **Noise floor:** two scrambles of the same pool agree on the count and differ on 36 instances; their tick ratio is 0.97 with ±8%.
- **O1 passes its line at the registered budget, and only there.** The original order solves 12 more than either scramble (one-sided p = 0.06 against `scr2611`, 0.04 against `scr2612`, where it gains 26 and loses 14) with 6% to 9% fewer ticks (ratios 0.915 and 0.941, the second with an interval that includes 1). On the 340 originals with locality it is +11 and 0.890 (0.802 to 0.988); on the 317 without it is +1 and 0.942 (0.819 to 1.083). Read at half and at a quarter of the budget (exact, the runs are deterministic), the same arms give 216 against 216 and 217, and 194 against 194 and 192: 0 and −1, then 0 and +2 solved, with the tick ratio against `scr2611` unchanged (0.930 and 0.906). What repeats across budgets is a few percent of work, not a solved count ("The lottery between orders" below).
- **O2 fails.** Neither structured order is distinguishable from a scramble: −2 and +4 solved, intervals that include 1. On the local half the tick ratios lean the right way (`rcm` 0.899, `spec` 0.936, original 0.890) without reaching significance or the solved count (126 and 121 against 133). On the 128 instances without original locality where the Fiedler order is two bits or more below the original file, it is 1.31 (0.93 to 1.82) in ticks against `scr2611` on 43 common instances: no sign of a gain where a gain would be new.
- No arm contradicts another or the GBD label on any instance.

### What the single-aspect variants show

Variants that change one aspect of the original file, same solver and budget; gained and lost against `orig`:

| Variant of the original | Solved | Gained | Lost | p | Tick ratio to `orig` (95%) |
|---|---:|---:|---:|---:|---|
| `orig` | 256 | | | | |
| variable numbers reversed | 254 | 19 | 21 | 0.88 | 0.967 (0.905 to 1.033) |
| literal order within clauses shuffled | same runs as `orig` (see 2; not run on the pool) | | | | |
| clause order shuffled | 247 | 14 | 23 | 0.19 | 1.039 (0.969 to 1.115) |
| random variable numbers | 245 | 20 | 31 | 0.16 | 1.022 (0.950 to 1.099) |
| Fiedler variable numbers, original clause order | 244 | 17 | 29 | 0.10 | 1.050 (0.950 to 1.160) |
| RCM variable numbers, original clause order | 253 | 16 | 19 | 0.74 | 1.041 (0.940 to 1.153) |
| everything (`scr2611`) | 244 | 19 | 31 | 0.12 | 1.093 (1.001 to 1.192) |

1. **Reversal costs nothing measurable at the full budget** (−2 solved, 3% fewer ticks), so the arms give no sign that the direction of the numbering matters; at half and a quarter of the budget the reversed order solves 12 more than the original (below).
2. **Literal order cannot matter in this solver, by construction.** `add_internal_clause` sorts every clause's literals by variable number (`solver.rs`, `clause.sort_unstable()`), so the input's literal order never reaches the search: three instances checked run to the same decisions, conflicts and ticks, and the two variants that differ only in literal order (`shuffle1`, `shufflec1`) have identical records on all 657 instances. The first two literals of an original clause as stored, and so its first watches, are its two lowest-numbered unassigned variables. Kissat does not sort (`kissat_sort_literals` only moves assigned literals back).
3. **The Fiedler numbering does not reproduce the original's result, at similar aggregate locality.** With the original clause order and Fiedler variable numbers the solver performs like with random numbers (244 and 245), not like with the encoder's (256); on the local half 125 against 133, ticks 1.045. The two numberings have a similar median span there (3.7 against 3.9 bits) but differ by more than a bit on 144 of the 340 instances, so this does not show that locality is irrelevant: it shows that this locality order is not a substitute. The RCM numbering, less local by span, keeps the count (253) but not the ticks; against random numbers that is +8 at p = 0.31 with 6% more ticks on common instances.
4. **Every alteration except reversal costs something, none of it significant.** Random numbers, Fiedler numbers and a shuffled clause order each cost 9 to 12 solved instances (p from 0.10 to 0.19) and 2% to 5% in ticks, RCM numbers 3 and 4%; all together cost 12 and 9%. The arms do not attribute the original's advantage to one aspect.
5. **A hypothesis, not a finding:** the encoder's numbering places variables that belong together next to each other at a grain (the bits of a word, the clauses of one gate) that an eigenvector's coarse coordinate does not reproduce, and it reaches the search through tie-breaking (which literals are watched first, the order in which inprocessing visits variables). Rows 1 to 4 are compatible with it and do not isolate it.

### The lottery between orders

Ten orders of the same 657 formulas, same solver, same work budget (`scripts/spectral/lottery.py`): the original, its five single-aspect variants, two scrambles and the two structured orders.

| | Instances |
|---|---:|
| solved in every order | 204 |
| solved in none | 333 |
| solved in some | 120 |
| a single order solves | 242 to 256 (mean 247.7) |
| the best order per instance would solve | 324 |

- **The order changes a lot per instance.** 120 instances, 18% of the pool, change status with the order; an unstable instance is solved by a median of three of the ten orders. On the 204 instances every order solves, the standard deviation of the log work across the ten orders has a median of 0.16 (a factor of 1.17) and a 90th percentile of 0.86 (2.4); the root-mean-square difference between two orders is 0.23 (1.26) at the median.
- **Which order is ahead depends on the budget.** Shares of the 120 unstable instances at the full budget: original 0.43, reversed 0.42, RCM numbers 0.41, `rcm` 0.37, clause shuffle 0.36, random numbers 0.34, both scrambles and Fiedler numbers 0.33, `spec` 0.32. At half and at a quarter of the budget the reversed original leads the original by 12 each time (19 gained and 7 lost, nominal two-sided p = 0.03; 20 and 8, p = 0.04; twelve gained instances in common), at the full budget it trails by 2. Seven of the 19 gains at half budget are in randomly generated families, three of them uniform random k-SAT, where the file's order is arbitrary by construction. These looks are exploratory and correlated, and their p-values nominal; so is the original's lead over the scrambles, +12 at the full budget, 0 and −1 at half and 0 and +2 at a quarter.
- **The differences in work that persist are a few percent.** Geometric-mean work on the 204 always-solved instances, relative to the mean of the ten orders: reversed 0.955, original 0.963, `rcm` 0.973, random numbers and `scr2612` 0.994, clause shuffle 1.001, Fiedler numbers 1.014, `spec` 1.021, RCM numbers 1.043, `scr2611` 1.047. The base of the tables above, `scr2611`, is the slowest draw of the ten, which flatters every ratio against it by about 4%.
- **Splitting the budget between orders loses, in the splits tested.** Two orders at half the budget each solve 234 on average over the 45 pairs (225 to 245), four at a quarter each 225, one order at the full budget 248.

**What this says about the missing gain.** Two of these ten orders differ in the status of 35 to 58 instances, and what one order gains over another is of that scale's square root: the original's +12 over each scramble is the largest net difference that passed a pre-registered line, and it is not there at half the budget. No structured order comes near it: `spec` is −2 against its scramble (0.966, interval 0.870 to 1.073, in work) and the Fiedler numbering −12 against the original (1.050, 0.950 to 1.160), with 2% and 1% more work than the mean of the ten orders. At equal work the arms give no sign of a gain from a structured order and cannot exclude one of a few percent.

### Kissat on the same orders

Kissat 4.0.4 at 20 s wall, 13 jobs, all 658 instances, one invocation per order (the `scr2611` arm is the one of the `reorder` section below, run five hours earlier). The arms did not share the machine's state, so the time ratios are indicative only; the rate comparison within one invocation is in section M.

| Kissat on | Solved | SAT | UNSAT | Gained | Lost | p | Time ratio, both solve (95%) |
|---|---:|---:|---:|---:|---:|---:|---|
| the original files | 303 | 154 | 149 | | | | |
| literal order within clauses shuffled | 305 | 157 | 148 | 22 | 20 | 0.88 | 1.065 (0.994 to 1.141) |
| `scr2611` | 297 | 150 | 147 | 20 | 26 | 0.46 | 1.179 (1.093 to 1.271) |

- **For kissat too the original order is a small net on a large exchange**: 6 instances of 658 against the scramble, with 46 changing status. That is at equal wall time, where the scramble also runs slower; our +12 above is at equal work, where it does not.
- **Split by the locality of the original file** the six come from the 340 files with order locality (157 against 150; 15 gained, 8 lost) and none from the 317 without (146 against 147).
- **Literal order, which kissat keeps and we sort away, changes nothing in solved instances** (+2, with 42 changing status). The time ratio of 1.065 sits on the files without order locality (1.136, interval 1.050 to 1.229, against 1.002 on the others); the two arms ran back to back. Not followed up.

## M. Order as memory layout

Everything above compares orders at equal work ticks. Ticks count modelled memory accesses, not time, so they hide by construction what an order does to the cache. This section measures time.

Panels: `big`, the 48 pool instances with the most variables (117,000 to 451,000); `flat`, the 38 of the 128 "Fiedler order two bits below the file" instances that run for a second or more (median 41,000 variables; the 128 have a median of 3,000). One `sat-bench` invocation holds all variants of a panel, so they share the machine's state; 8 jobs unless stated; our runs stop at 1.5·10⁹ ticks. The rate is work ticks per wall second, compared per instance, as a geometric mean with a 95% interval. A run enters if it lasts a second or more and ends with an answer or at the solver's own limit. Different orders search differently (no original and scramble pair of the panel has the same ticks and conflicts), so this is the speed of getting through a work budget, not the cost of identical work, and not a time to solution.

### A scramble costs large instances a third to a half of their rate

| Variant of the original, `big` panel | Ticks per second against `orig`, 1 job, 10 instances | 8 jobs, 47 instances |
|---|---|---|
| random variable numbers | 0.664 (0.597 to 0.738) | 0.638 (0.568 to 0.715) |
| clause order shuffled | 0.803 (0.728 to 0.887) | 0.886 (0.832 to 0.943) |
| everything (`scr2611`) | 0.595 (0.530 to 0.668) | 0.573 (0.516 to 0.637) |
| RCM variable numbers, original clause order | 0.956 (0.866 to 1.056) | 1.062 (0.979 to 1.152) |
| Fiedler variable numbers, original clause order | | 0.989 (0.894 to 1.095) |
| `rcm` (from the scramble) | | 0.856 (0.772 to 0.951) |

Two further 8-job invocations with fewer variants give `scr2611` 0.469 (0.421 to 0.522) and 0.488 (0.435 to 0.547) of the original's rate, and `spec` 0.743 (0.665 to 0.829): the ratio depends on how many memory-bound processes share the machine, the direction does not. On the `flat` panel the scramble runs at 0.814 (0.766 to 0.865) of the original's rate, `rcm` at 1.001 and `spec` at 1.078 (1.016 to 1.145).

- **A scrambled large instance runs at 0.5 to 0.6 of the original's tick rate**: slower in 133 of 135 pairs over the three 8-job invocations and in 10 of 10 at one job. The variable numbering alone gives 0.66, the clause order alone 0.80.
- **On the one instance profiled it is memory.** `perf stat` on `b9294b50` (202,000 variables, 1.5·10⁹ ticks): the original and the scramble execute the same number of instructions (68.7 and 68.5·10⁹) in 76.9 and 119.6·10⁹ cycles, with 1.10 and 2.21·10⁹ last-level cache misses and 0.13 and 0.44·10⁹ data-TLB misses. A single run of each.
- **The reference solvers lose about as much, in propagations per second.** On the scramble against the original, `big` panel, 100,000 conflicts or 40 s: kissat 0.538 (0.488 to 0.594), CaDiCaL 0.668 (0.617 to 0.724). With the clause order alone shuffled: kissat 0.532, CaDiCaL 0.669; kissat numbers variables by first occurrence, so for it the clause order is the numbering. Our absolute propagation rate on the originals is 0.87 of kissat's and 1.48 of CaDiCaL's (different invocations and different searches; indicative only).
- **A structured numbering gets most of the rate back on the large instances; which one does better depends on the panel.** On `big`, RCM numbers on the original clause order run at the encoder's rate (0.96 and 1.06 in the two runs), Fiedler numbers at 0.99 in ticks but 0.86 in propagations and 0.63 in conflicts per second. Computed from the scramble, with the clauses sorted along the order, `rcm` runs at 1.5 and 1.8 times the scramble's rate in two invocations and `spec` at 1.6 in one; against the original that is 0.86 and 0.74. On `flat` it is the other way round: `spec` is ahead of `rcm` in all three rates (1.077, 1.082 and 1.127, intervals above 1), and against the original it is +8% in ticks and −7% in propagations per second (interval to 1.009). On neither panel is a structured order ahead of the encoder's in all rates.

So the one place where an order derived from the formula's structure buys rate is an input whose numbering has been destroyed, and on the large instances a breadth-first numbering does it at a fraction of the eigenvector's cost. Inputs as distributed are already numbered well where it matters: 47 of the 48 largest have at least 3.8 bits of locality.

### What the references do about layout, and what it is worth

| Ablation in the reference, `big` panel, originals, 100,000 conflicts | Propagations per second, with against without |
|---|---|
| CaDiCaL: clauses laid out in decision-queue order at garbage collection (`arenatype=3`, its default) against input order (`arenatype=1`) | 0.928 (0.895 to 0.963); on `scr2611` 1.032 (1.008 to 1.058) |
| CaDiCaL: variable compaction (`compact`) | 1.013 (0.973 to 1.054) |
| kissat: variable compaction (`compact`) | 1.032 (0.997 to 1.069) |

The switches change the search in most runs, so these are rates, not times for identical work; runs that stop at the 40 s limit before 100,000 conflicts are included (on the 33 original pairs in which both runs answer or reach the conflict limit the `arenatype` ratio is 0.926, interval 0.886 to 0.968). Our solver has neither mechanism: its clause arena keeps the input order (`ClauseDb::compact` preserves it) and its variables keep their numbers. The references' versions are worth a few percent at most on these files, and the queue-ordered arena costs CaDiCaL 7% on well-ordered input. No build.

### Huge pages: 6% to 7% of wall time, search unchanged

On `b9294b50` the data-TLB misses above go away with transparent huge pages. The machine has them in `madvise` mode, and glibc can ask for them on behalf of `malloc` (`GLIBC_TUNABLES=glibc.malloc.hugetlb=1`, glibc 2.35 or later); nothing in the solver changes, and the search is bit-identical (same ticks and conflicts in all 141 pairs).

| Panel (default binary `2b2f04a`, one invocation each) | Wall time with huge pages against without | Faster |
|---|---|---:|
| 12 originals of `big`, one job, runs of 1 s and more | 0.932 (0.918 to 0.946) | 10 of 10 |
| originals (`big` and `flat`), 8 jobs, runs of 5 s and more | 0.934 (0.929 to 0.939) | 61 of 61 |
| originals, 8 jobs, 1 to 5 s | 0.942 (0.926 to 0.958) | 16 of 16 |
| `scr2611` of `big`, 8 jobs, 5 s and more | 0.904 (0.895 to 0.913) | 38 of 38 |

On `b9294b50` the data-TLB misses fall from 127 million to 0.2 million and the cycles by 7%; peak memory rises by 2% to 14% on three instances (231 to 242 MB, 173 to 177 MB, 68 to 77 MB). The references gain too on that instance (identical instruction counts): kissat 4% of cycles, CaDiCaL 15%. This is a property of the process environment, not of our solver, so it belongs in the harness for every solver or in none.

**Applied, by the user's decision** (commit `d180476` on main). `sat-bench` sets the tunable for every solver command it starts and writes what it set into each record (`launch_glibc_tunables`); `sat-solver` restarts itself once with the tunable when the environment does not assign it, and reports the request as `c malloc_hugetlb N`; `--no-huge-pages` switches it off in either, also inside a solver template. Wall comparisons (`screen-compare.py --wall`, `sat-bench confirm`, wall races and their incumbent cache) refuse to pair records with different launch settings. Four review rounds (agent `HugePagesReview`) went into the restart: it executes the running image through a descriptor, not a path, does not restart when started through the dynamic loader or when glibc would reject the variable, and cannot loop.

Check with the built binaries, one invocation each, 8 jobs, the 12 originals of the first row, 2.65·10⁹ ticks; the base of each ratio is the new binary with the tunable at 0:

| Arm | Wall time, first build (95%) | Faster | Wall time, last measured build | Faster | Same ticks, conflicts and answer |
|---|---|---:|---|---:|---:|
| tunable set by the harness | 0.944 (0.930 to 0.956) | 12 of 12 | 0.931 (0.902 to 0.962) | 11 of 12 | 12 of 12 |
| no tunable in the environment, the solver restarts itself | 0.936 (0.925 to 0.945) | 12 of 12 | 0.940 (0.907 to 0.970) | 11 of 12 | 12 of 12 |
| `2b2f04a` without the tunable | 1.012 (0.994 to 1.030), faster in 5 of 12 | | 0.976 (0.942 to 1.020), faster in 10 of 12 | | 12 of 12 |

The second run (`sat-solver-hugepages4`, `sat-bench-hugepages4`) has wider intervals; a compiler ran on three other cores during it, which may be why. The merged commit differs from those binaries in two parsing cases of the restart guard. The sum of the 12 runs' peak resident sizes is 2% higher with the tunable (2,776 against 2,714 MiB). What the kernel granted was read from `/proc/<pid>/smaps_rollup` on `b9294b50`: 168 to 224 MiB of `AnonHugePages` with the tunable in five runs, none without.

What the record field does and does not say: `launch_glibc_tunables` is what the harness put into the environment of the command it started. A template can override it, as two arms of this very check do (`--no-huge-pages`, `env -u GLIBC_TUNABLES`), so the pairing checks compare launch settings, not what each solver ended up with; such an arm shows the override in its recorded command. Records from before the change have no field: they ran without the tunable unless their command set it, as the panels of this section did. A program that links the IPASIR library does not get the tunable from us and has to set the variable itself. Records: `runs/hugepages-check.jsonl` and `runs/hugepages-check4.jsonl` in `runs.tar.xz`.

### A consequence for the project's protocol: renamed copies are slow copies

`AGENTS.md` makes renamed copies (`sat-scramble`) the unit of repetition for screens and gates. For tick-budget screens that is sound. In wall-clock gates it runs every solver's large instances at the rates measured above, 0.5 to 0.7 of the original's; how many solved instances that costs at a wall limit was not measured here. A copy that perturbs the search and keeps more of the rate: `window:N` (variable numbers permuted inside blocks of 32 consecutive variables, clauses inside blocks of 32, literals within the clause) runs at 0.855 (0.789 to 0.926) of the original's tick rate and 0.929 (0.850 to 1.016) of its propagation rate on the `big` panel, where the scramble in the same invocation runs at 0.49.

As draws of the search the window copies behaved like full scrambles on these two copies. At equal work they solve 253 and 250 against the original's 256, differ from it on 35 and 42 instances and from each other on 35, and need 8% and 10% more ticks than the original on commonly solved instances (1.085, interval 1.006 to 1.171, and 1.099, 1.021 to 1.181; the full scrambles 1.093 and 1.062). So a window copy gave the search variation of a scramble at 0.86 to 0.93 of the original's rate. Its extra ticks show that a permutation confined to blocks of 32 already loses the original's few percent; it permutes numbers, clause order and literal order together, so which of them carries that is open. `window:N` exists only in `scripts/spectral/order.py`; putting it into `sat-scramble` and into the gate protocol is a decision for the project, not taken here.

## S. The solver's signals on the graph

Traces: `sat-solver --conflict-trace` (scratch instrumentation), `--no-factor`, at most 100,000 conflicts or 60 s, on the first instance (by hash) of each `dev-race` family with 1,000 to 200,000 variables: 52 instances, 37 with the 20,000 conflicts required, 15 skipped as too easy. `--no-factor` because factoring's extension variables sit in most learnt clauses of some families and have no place in an embedding of the input. All eigen-solves converged (residual norm of the unit eigenvectors at most 5·10⁻⁵; median 4.5 s for 65 vectors, at most 203 s, under load). Per-instance records: [`census.jsonl`](2026-11-26-spectral-uses/census.jsonl).

The numbers below are from the third census (binary `sat-solver-trace3`). The review of the first found that the trace listed a conflict's bumped variables after the focused-mode queue sort while the reader took a prefix of the list as the variables of conflict analysis, that degree ties were split by variable index, and that clauses deleted by eager subsumption or rewritten by inprocessing counted as "not used again". The trace now writes the bumps as collected, records deletions and starts with a format marker that the reader checks; a variable's bump count is over everything the solver bumps at a conflict (the variables conflict analysis collects, and the reason-side additions). The conclusions did not change; the degree control lost a third of its lead.

### S1: bump counts follow degree more than spectral position

Share of the variance of `log(1 + bumps)` over variables that a subspace explains, median over the 37 instances (quartiles):

| Dimension | Eigenvectors | Degree buckets | RCM blocks | Index blocks | Random subspace |
|---|---|---|---|---|---|
| 16, whole run | 0.053 (0.019 to 0.221) | 0.263 (0.092 to 0.438) | 0.152 (0.074 to 0.245) | 0.106 (0.030 to 0.362) | 0.002 |
| 16, per 2,000-conflict window | 0.101 (0.024 to 0.223) | 0.133 (0.029 to 0.335) | 0.089 (0.042 to 0.206) | 0.092 (0.031 to 0.230) | 0.002 |
| 64, whole run | 0.147 (0.056 to 0.333) | 0.312 (0.132 to 0.475) | 0.255 (0.107 to 0.401) | 0.230 (0.065 to 0.435) | 0.007 |
| 64, per window | 0.171 (0.063 to 0.327) | 0.214 (0.062 to 0.374) | 0.174 (0.087 to 0.288) | 0.175 (0.083 to 0.314) | 0.007 |

Degree buckets cut the order of the variable-graph degree into equal parts, equal degrees in random order. Without the reason-side additions (only the variables that conflict analysis itself collects) the medians are the same within 0.01, except the per-window degree column (0.126 and 0.208).

The low modes carry about thirty times more than a random subspace, so the signal is not unrelated to the graph. Over a whole run, sixteen buckets of the degree explain five times more than sixteen eigenvectors, and blocks of the RCM order or of the file's own numbering explain two to three times more; within a window the four are close. The eigenvectors beat both degree buckets and RCM blocks on 9 of 37 instances at 16 dimensions and 12 at 64 (cellular automata, cryptography, equivalence chain, fermat, oddball weighing, random circuits, sorting networks, xor chain and one unlabelled instance).

### S2: the smoothers tested add no foresight

Share of the next window's bumps that fall on the top variables by score (median over 37 instances; the score is a recency-weighted bump count; a smoother's output is added with the best of five weights per instance, in the smoother's favour). "1%" is 1% of the variables but at least 32, which on 11 small instances is more than 1% (at most 6%):

| Top | Recency score alone | + one-hop average | + 16 eigenvectors | + 64 eigenvectors | + RCM blocks | Oracle |
|---|---:|---:|---:|---:|---:|---:|
| 1% of variables, at least 32 | 0.192 | 0.192 | 0.191 | 0.192 | 0.192 | 0.290 |
| 10% | 0.671 | 0.672 | 0.672 | 0.670 | 0.670 | 0.871 |

The best gain of any smoother on any instance is +0.008 at 1% and +0.011 at 10%; the median gain is 0.000. There is headroom (the oracle: the top set of the next window itself), and none of these graph filters reaches it.

Linear correlations with the next window's `log(1 + bumps)`, on the log of the recency score and its smoothed versions, median over instances (quartiles):

| Score | With the next window | With the variable's own score | Partial, given the own score |
|---|---|---|---|
| own recency score | 0.858 (0.637 to 0.952) | 1 | |
| one-hop average | 0.311 (0.080 to 0.508) | 0.388 (0.126 to 0.703) | −0.006 (−0.046 to 0.030) |
| 16 eigenvectors | 0.214 (0.118 to 0.335) | 0.328 (0.167 to 0.459) | −0.001 (−0.019 to 0.015) |
| 64 eigenvectors | 0.310 (0.157 to 0.424) | 0.368 (0.274 to 0.556) | −0.001 (−0.025 to 0.027) |
| RCM blocks | 0.311 (0.222 to 0.503) | 0.465 (0.298 to 0.548) | 0.008 (−0.017 to 0.025) |

A variable's neighbourhood does correlate with its future conflict participation (0.2 to 0.3), and the variable's own history correlates far more (0.86). Given the own score, the linear association left for the neighbourhood has a median within ±0.01 and quartiles within ±0.05, of either sign. Conflict participation is also concentrated: the top 1% of a window's variables (at least 32) take 29% of its bumps (the oracle column: median over instances of the mean over windows). These are statements about the four smoothers and the linear statistic tested; they do not exclude a non-linear use of the neighbourhood, and they give no reason to expect one.

### S3: dispersion is weak beside glue and size

Runs with learnt-clause reduction off. A clause is followed by a hash of its literal set (no hash was learnt twice among the clauses tested); a median of 91.5% of all learnt antecedents match a learning record (at least 70%), the rest are clauses that inprocessing wrote. Label: used as an antecedent in conflict analysis between 2,000 and 22,000 conflicts after the clause was learnt. Candidates are the clauses of three or more literals over input variables. A median of 18% of them (quartiles 13% to 29%, at most 46%) are deleted by eager subsumption or rewritten by inprocessing before their window ends, so the test is done twice: on the survivors (median 13.8% used), and on all candidates with those clauses counted as unused. The two answer different questions and agree here. AUC of each feature within classes of equal glue (12 and above pooled), size class and recent use (low value scored as useful; 0.5 is no information), over the 31 instances with enough clauses; five have too few conflicts with reduction off and one (`summle`) has more than 64 components and no positive mode among the 65 computed:

| Feature | Survivors: median (quartiles) | above 0.55 | below 0.45 | All candidates: median (quartiles) | above 0.55 | below 0.45 |
|---|---|---:|---:|---|---:|---:|
| spectral dispersion, 1/λ weights, 16 positive modes | 0.519 (0.473 to 0.558) | 12 | 4 | 0.510 (0.471 to 0.572) | 9 | 6 |
| spectral dispersion, unweighted | 0.521 (0.476 to 0.560) | 9 | 3 | | | |
| same row norms, random directions | 0.486 (0.450 to 0.518) | 4 | 7 | | | |
| dispersion after removing blocks, size, glue and degree | 0.516 (0.468 to 0.553) | 9 | 5 | | | |
| RCM blocks touched (of 64) | 0.554 (0.520 to 0.611) | 18 | 0 | 0.552 (0.506 to 0.601) | 16 | 3 |
| size, within its class | 0.563 (0.515 to 0.602) | 19 | 1 | 0.545 (0.497 to 0.583) | 14 | 2 |

Without the classes dispersion looks useful: AUC 0.688 among the survivors (glue 0.796, size 0.804, RCM blocks 0.771, recent use 0.698). Inside a class of equal glue, size and recent use it is 0.52, above its random-direction control (0.49) and below the block count and the remaining size differences, and its sign differs between instances (puzzle 0.74, minimal superpermutation 0.64, multiplier 0.63; bioinformatics 0.35, edge matching 0.43). Most of what dispersion says about a clause's later use is also said by glue and size; what is left is small and not of one sign. The number of RCM blocks a clause touches is the more consistent feature (above 0.55 on 18 instances, below 0.45 on none) and needs no eigenvectors. A single instance can still rank the features differently in the two cohorts (the reviewer's 35,000-conflict Fermat trace: dispersion 0.526 over all candidates, 0.562 over survivors); the medians do not.

### S4: eigenvector sign patterns are far from the recorded model

115 satisfiable `dev-race` instances that the default solves in 30 s; "the model" is the one that run found, one of possibly many. Signed variable graph and candidates as defined in `scripts/spectral/phases.py`; medians (quartiles):

| Phases | Clauses falsified | Agreement with the model | Fewer falsified than `jw` | Closer to the model than `jw` |
|---|---|---|---:|---:|
| all false (our initial phase) | 0.040 (0.005 to 0.129) | 0.627 (0.509 to 0.889) | 44 | 40 |
| all true | 0.146 (0.062 to 0.423) | 0.373 (0.111 to 0.491) | 19 | 10 |
| `jw`: sign of the polarity field h | 0.050 (0.008 to 0.121) | 0.718 (0.626 to 0.868) | | |
| top eigenvector, better sign | 0.050 (0.033 to 0.083) | 0.514 (0.500 to 0.582) | 59 | 16 |
| field projected on 16 eigenvectors | 0.058 (0.041 to 0.095) | 0.519 (0.481 to 0.574) | 57 | 10 |
| `propagate`: fixed point of x = D⁻¹(h + 0.9 J x) | 0.028 (0.007 to 0.071) | 0.725 (0.627 to 0.853) | 71 | 64 |
| best of 256 random patterns in the 16-dimensional family | 0.030 (0.010 to 0.048) | 0.636 (0.553 to 0.715) | 89 | 22 |

- The top eigenvector and the 16-mode projection falsify about as few clauses as Jeroslow–Wang and agree with the recorded model on a median of 51% and 52% of the variables (above 60% on 24 and 25 of the 115 instances), against 72% for the sign of the field itself: satisfying many pairwise couplings does not bring a pattern close to this model. A truncation to 16 modes cannot represent a per-variable field, which is the likely reason; the experiment does not isolate it.
- `propagate` keeps the whole spectrum and needs no eigenvectors: conjugate gradients on (I − 0.9 S) y = D^(−1/2) h, median 12 iterations, at most 29, at most 0.13 s for the solve on the 658 `scr2612` copies ([`propagate-hints-scr2612.jsonl`](2026-11-26-spectral-uses/propagate-hints-scr2612.jsonl)). It falsifies half as many clauses as Jeroslow–Wang and is closer to the recorded model on 64 instances, farther on 18 and equal on 33, by a median of 0.001 of the variables.

### Phase hints in the solver

`--phase-file` (scratch): the saved phases start from a file, and the "original" and "inverted" rephasing targets use it; everything else is the default. Hints are computed from the copy the arm runs on, without a model (`phases.py --write-phases --no-eigen`). Instances with GBD label `sat` (327; 323 on `scr2611`, where four hint files were not written), 2.65·10⁹ ticks, four renamed copies (`propagate`) and three (`jw`):

| Copy | No hint | `jw` | `propagate` | `propagate` gained | lost |
|---|---:|---:|---:|---:|---:|
| `scr2611` | 117 | 118 | 123 | 20 | 14 |
| `scr2612` | 119 | | 121 | 19 | 17 |
| `scr2613` | 117 | 113 | 117 | 18 | 18 |
| `scr2614` | 121 | 120 | 112 | 12 | 21 |
| all | 474 | | 473 | 69 | 70 |

| Against no hint | Solved | Gained | Lost | p (by instance) | Tick ratio, both solve (95%, by instance) | Instances |
|---|---:|---:|---:|---:|---|---:|
| `propagate`, four copies | 473 against 474 | 69 | 70 | 1.00 | 0.924 (0.854 to 0.999) | 120 |
| `jw`, three copies | 351 against 355 | 54 | 58 | 0.82 | 0.962 (0.891 to 1.039) | 112 |
| `propagate`, the same three copies | 352 against 355 | 50 | 53 | 0.88 | 0.896 (0.822 to 0.976) | 116 |

On the other instances of `scr2611` and `scr2612` (label `unsat` or none) `propagate` gains 3 and loses 2, and gains 1 and loses 2; tick ratios 0.994 (0.966 to 1.023) and 1.011 (0.985 to 1.038).

- **No net gain in solved instances.** The lead of the first two copies (+6 and +2) did not repeat on the next two (0 and −9).
- **Underneath the zero are family effects that repeat on every copy and cancel.** With `propagate`, `brent-equations` goes from 5, 5, 6 and 7 solved on the four copies to none, and `subsumptiontest` from none to 3 on each; over the four copies polynomial multiplication is +7, random modularity −6, school timetabling +5. `jw` moves the first two the same way on its three copies (−18 and +9). The hint replaces the all-false start and the all-false and all-true rephasing targets at once. A hypothesis for the loss, not isolated here: where the models are close to all-false, the replacement removes what found them. A version that keeps the constant targets and adds the hint as one more was not run in this experiment (it is the next section).
- **About 8% less work on the satisfiable instances both arms solve** (the interval ends just below 1); `propagate` against `jw` directly is 0.937 (0.861 to 1.021).
- **The search state moves away from the hint.** On 147 satisfiable instances of `scr2611` ([`hint-agreement.jsonl`](2026-11-26-spectral-uses/hint-agreement.jsonl), `hint_panel.py`), the share of the variables not eliminated whose value, or saved phase if unassigned, equals the hint is 0.82 after 10 conflicts, 0.76 after 100, 0.74 after 1,000 and 0.65 to 0.68 after 10,000 (medians over the runs that get that far; in the runs that reach 10,000 conflicts the share falls from conflict 10 in 78 of 92 and 76 of 90). The model a run ends with agrees with its hint on 0.68 (`jw`) and 0.71 (`propagate`). This measures agreement of the state with the hint, not how long the hint influences the search.

### The hint as an added target

Scratch `--phase-hint-mode` (binary `sat-solver-hint2`): `start` makes the hint the initial phases, keeps the constant all-false `Original` rephasing target and puts the hint in place of the all-true `Inverted` target; `rephase` does the same without touching the initial phases. `replace` is the behaviour of the arms above. Checked on one instance per family first: `brent-equations` `18babbd2` is solved by `start` in 295 million ticks (no hint 247 million, `replace` not within 1,000 million), `subsumptiontest` `0c9da400` by both new modes (no hint: not within 1,000 million).

**Run 1, exploratory.** Copies `scr2611`, `scr2613` and `scr2614`, instances with label `sat`, the `propagate` hint in both modes; then the `jw` hint in `start` mode, added after the first copy of `start` had been read (132 solved against 117). No rule was written before this run.

| Run 1, three copies, 981 instance-copies with label `sat` | Solved | Per copy | Gained | Lost | p (by instance) | Tick ratio, both solve (95%) |
|---|---:|---|---:|---:|---:|---|
| no hint | 356 | 118, 117, 121 | | | | |
| `propagate`, `start` | 388 | 133, 130, 125 | 74 | 42 | 0.007 | 0.933 (0.832 to 1.046) |
| `propagate`, `rephase` | 379 | 128, 130, 121 | 67 | 44 | 0.048 | 0.957 (0.866 to 1.058) |
| `jw`, `start` | 375 | 124, 124, 127 | 62 | 43 | 0.10 | 0.979 (0.895 to 1.070) |

Families moving by three or more over the three copies with `propagate` in `start` mode: `subsumptiontest` +9, multiplier circuits +6, polynomial multiplication +6, crafted CEC +4, school timetabling +3, random CSP +3, minimal superpermutation +3, random modularity −3, unlabelled −3; `brent-equations` is no longer lost. `propagate` against `jw`, both in `start` mode: +13 (36 gained, 23 lost, p = 0.17).

**Run 2, confirmation. Rule written at 15:46, before any of its runs and before the second and third copies of run 1 were read.** Fresh copies `scr2615` and `scr2616` (seeds not used before), all 658 instances, 2.65·10⁹ ticks. Arms: no hint; the `propagate` hint in the mode with the higher pooled solved count in run 1 (`start` on a tie); the `jw` hint in `start` mode. Worth building in the solver if, on the instances with label `sat` pooled over the two copies, the net solved gain is positive with p < 0.10 (two-sided sign flip by instance) and the tick ratio on commonly solved instances is at most 1.00; and on the other instances the solved count is lower by at most 2 per copy and the tick ratio at most 1.02. Families that move by three or more are listed. If `jw` passes and is within 5 solved instances of `propagate` over the two copies, the build needs no linear solve.

**A fourth arm of run 2, added at 16:08 before any run-2 result: probing that keeps the saved phases.** Failed-literal probing backtracks with the ordinary `cancel_until`, which stores the trial values as saved phases; kissat's and CaDiCaL's speculative passes do not write phases. The fix was made on 2026-11-23 on branch `phasehint` (`c7ad059166`, with a regression test) and not promoted because its gate was invalid (`2026-11-23-phase-hints.md` on that branch). It applies cleanly to `2b2f04a` (binary `sat-solver-probefix`); no hint in this arm. Same copies, budget and thresholds as above, the solved-count line read as "net not negative over the two copies".

**A fifth arm, added at 16:22 before any run-2 result: the hint computed in the solver.** `--phase-hint polarity` on branch `polarity-hint` (binary `sat-solver-polarity`, searching exactly like `2b2f04a` with the switch off) computes the `jw` hint at the first `solve` from the clauses as the solver holds them after loading, starts from it and uses it in place of the `Inverted` target: the `start` mode without a file. Unit clauses are already applied at that point, so it is close to the file-based `jw` arm and not identical (on three instances checked: the same decisions on one, 52,308 against 52,360 on the second, and on `brent-equations` `18babbd2` 17,172 variables hinted true against 14,952 from the file). Same copies, budget and thresholds.

**Run 2, results.** 654 instance-copies with label `sat` and 662 others on the two fresh copies:

| Arm against no hint | Label `sat`: solved | Per copy | Gained | Lost | p | Tick ratio, both solve (95%) | Others: solved | Tick ratio |
|---|---:|---|---:|---:|---:|---|---:|---|
| no hint | 238 | 119, 119 | | | | | 247 | |
| `propagate` hint, `start` | 247 | 124, 123 | 38 | 29 | 0.32 | 0.940 (0.827 to 1.069) | 249 | 0.991 (0.969 to 1.013) |
| `jw` hint from a file, `start` | 240 | 120, 120 | 36 | 34 | 0.91 | 0.997 (0.891 to 1.117) | 249 | 0.995 (0.973 to 1.017) |
| `--phase-hint polarity`, in the solver | 240 | 121, 119 | 34 | 32 | 0.90 | 1.115 (1.005 to 1.236) | 249 | 1.001 (0.979 to 1.023) |
| probing keeps the saved phases, no hint | 238 | 118, 120 | 25 | 25 | 1.00 | 0.939 (0.865 to 1.020) | 249 | 0.998 (0.971 to 1.025) |

- **`propagate` is not confirmed.** The net gain is positive on both copies (+5 and +4, from 20 gained and 15 lost, 18 and 14) and the tick and non-`sat` lines pass, but p = 0.32 where the rule asks for 0.10. Run 1's 10.7 per copy became 4.5. Over the five copies of both runs the hint in `start` mode never loses (+15, +13, +4, +5, +4 of 327), which is why it stays a lead; pooling an exploratory run with its confirmation is not a test.
- **Two copies gave the rule little power for a gain of this size**: with 67 instance-copies changing status, the net would have had to be about 15 to pass. I should have sized the run before registering it. A proposed follow-up, not run: two arms on four further fresh copies, about 55 minutes of machine time plus the hints. `AGENTS.md`'s "five per copy needs about four copies" is its estimate for `dev-race` at 20 s and no guarantee for this panel.
- **The plain polarity hint shows no gain in solved instances**, from a file (+2) or computed in the solver (+2). Against the file version the in-solver one gains 12 and loses 12 and needs 1.100 (1.001 to 1.209) times the ticks on instances both solve. Part of that is its own pass, which is charged to the tick counter (two per stored literal and one per variable) and shows where the file arm needs under 10⁷ ticks (1.18 there). The rest is a different search: the two hints are not the same vector (the solver applies unit clauses first), and 72 of the 228 instance-copies both solve have different conflict counts. Branch `polarity-hint` stays unmerged.
- **Families.** `subsumptiontest` gains three per copy with every hint, in both runs (+9 over three copies, +6 over two). Edge matching loses four with each of the three hint arms, the same four instance-copies, and the probing arm loses those four too (and one more, gaining one): the loss is not specific to a hint. Whether the no-hint arm solved them by its draw on these copies is not established. Random CSP −3 with the hints.
- **Probing that keeps the phases passes the line set for it** (net not negative: 238 against 238 and 249 against 247; tick ratios 0.939 and 0.998). It is the references' behaviour and a candidate for the regular non-inferiority gate; this screen does not promote it.

## The degree prior: kissat's `reorder`

S1 says the structural quantity that conflict participation follows is the occurrence count. Kissat 4.0.4 has a pass built on exactly that, which we lack (`reorder.c`, option `reorder=2`): at decision level 0, after 10,000 conflicts and then 10,000·k conflicts after the k-th time, every variable gets a weight from the irredundant clauses it occurs in (2^−(size−2) per clause, binaries 1, larger polarity plus twice the smaller), and the focused queue is re-sorted by weight, or the weights are added to the rescaled stable scores.

**Prize in the reference, measured first.** Kissat with and without `--reorder=0` in one invocation on `scr2611`, 20 s, 13 jobs, all 658 instances:

| Arm | Solved | SAT | UNSAT | Gained | Lost | Time ratio, both solve (95%) | Conflict ratio |
|---|---:|---:|---:|---:|---:|---|---|
| kissat | 297 | 150 | 147 | 23 | 22 | 0.996 (0.943 to 1.053) | 0.984 (0.915 to 1.058) |
| kissat `--reorder=0` | 296 | 150 | 146 | | | | |

162 of the 297 solved runs reordered at least once. The feature is worth nothing measurable there (rbsat +4, edge matching −3).

**Port.** `--reorder` on branch `spectral` (commits `487bfc9` to `49c268f`, `crates/sat-cdcl/src/solver/reorder.rs`), default off, twelve unit tests, two differential configurations with a guard test. It derives no clause and no assignment. Reordering counts of its first version match kissat at equal conflict counts (2 at 30,000 and 4 at 100,000 conflicts on `7ca897ac` and `c3d8096d`; ours solves `0876c518` before the third). Four review rounds; the findings and fixes are in the commit messages (dispatch at any due root state, kissat's summation order, normalisation over all stored scores, a floor for the score increment, limit polling around the pass, no pass without a variable left to decide). The fix for the fourth round's one finding (charging the candidate scan) has not been reviewed again. Only the pass's own tests and the differential guard have been run on the final commit, not the workspace suite.

**In our solver**, `scr2611`, 2.65·10⁹ ticks: 250 solved against 244 (24 gained, 18 lost, p = 0.44), tick ratio 0.999 (0.949 to 1.051); 519 of 658 runs reordered at least once.

**What the two ablations establish** is that the prior has no measurable aggregate effect in either solver. **A counter that fits that picture:** scratch counters on the 37 census instances (100,000 conflicts, default configuration) give the share of queue and score decisions whose variable has not been bumped, in the mode deciding, since the last ordering event (the start, or a reordering), by conflicts since that event:

| Conflicts since the ordering event | Median | Upper quartile | 90th percentile | Maximum |
|---|---:|---:|---:|---:|
| under 100 | 0.572 | 0.752 | 0.909 | 0.992 |
| 100 to 999 | 0.002 | 0.060 | 0.346 | 0.975 |
| 1,000 to 9,999 | 0.000 | 0.002 | 0.089 | 0.710 |
| 10,000 and more | 0.000 | 0.000 | 0.007 | 0.104 |
| whole run | 0.008 | 0.029 | 0.084 | 0.777 |

Pooled over a run's ordering events, a median of 57% of the decisions in the first hundred conflicts after an event fall on variables not bumped since (in the deciding mode), and under 1% of all the run's decisions do; with `--reorder` (a median of four reorderings) the whole-run share is 0.011. The counter does not measure the prior's influence: a prior can still order variables that have been bumped (the stable-mode pass adds its weights to the rescaled scores, and the queue sorts jointly bumped variables by their previous stamps), and early decisions change everything after them. It shows that picks of unbumped variables are rare outside a few instances: `cryptography-cbmc` (0.78 of all decisions) and `summle` (0.72) ([`prior-decisions.tsv`](2026-11-26-spectral-uses/prior-decisions.tsv)).

The port is not merged: neutral in both solvers, it would be a switch nobody has a reason to turn on.

## Observations about the current code

Read for this work: propagation, analysis and bumping, decisions, restarts and mode switching, rephasing, the local search, reduction. No defect found in them. Things noticed:

- **Our variable numbering is the declared one; kissat's is first occurrence in the clause stream** (`tumble`, `import.c`). Kissat cannot see variable names; we can. Any comparison of the two on renamed copies changes one more thing for us than for kissat.
- **The input's literal order is discarded**: `add_internal_clause` sorts each clause by variable number. Kissat keeps it (section O).
- **Half the pool's original files have no order locality** (317 of 657 are within one bit of a scramble by mean log2 clause span; section O). "The original order" means little for them.
- **Renamed copies run large instances at about half speed, for every solver** (section M). The project's wall-clock gates are run on such copies.
- **No huge pages** (until commit `d180476`, section M). The solver took what `malloc` gave; with the glibc tunable the same search takes 6% to 7% less wall time. On `b9294b50` our run has three times kissat's data-TLB misses (127 million against 40 million in about 15 s), CaDiCaL's lie between.
- **The clause arena keeps the input order and variables are never renumbered** (`ClauseDb::compact`; no counterpart of CaDiCaL's `arenatype` and `compact` or kissat's `compact`). Measured in the references these are worth a few percent at most (section M).
- **`cancel_until` keeps the score heap current in focused mode**, where only the queue is read; kissat maintains only the structure in use (`backtrack.c`). In three profiles at 5.3·10⁹ ticks (`546f8e06`, `7b7ac321`, `2dcc525c`, taken while other jobs ran) `cancel_until` is 4.4% to 6.6% of cycles next to 31% to 61% for `propagate`, with `VarHeap::sift_up` and `pop_max` at about 2% more. Not measured as a change.
- **Congruence closure and elimination hash with the default SipHash** (`HashMap<GateKey, _>`, `HashSet<(Lit, Lit)>`, `HashSet<[Lit; 3]>`, resolvent hashes): 3.0% of cycles in `Hasher::write` on `7b7ac321` at 5.3·10⁹ ticks, and 4.5% with `hash_one` on the `scr2611` copy of `ab2a24f0` (184k variables) at 1.5·10⁹ ticks, where preprocessing dominates. The one place a hash set is iterated sorts first (`congruence.rs:785`), so there is no determinism problem, only cost.
- **The all-true `Inverted` rephasing target and the all-false start are constants**; a per-variable target from the clause polarities is not among the targets (section S4, "The hint as an added target").
- **Failed-literal probing overwrites the saved phases**: `solver/probe.rs` backtracks with the ordinary `cancel_until`, which saves the trial values. Kissat's and CaDiCaL's speculative passes do not write phases. The fix has existed since 2026-11-23 on branch `phasehint` (`c7ad059166`, with a regression test; `2026-11-23-phase-hints.md` there) and never had a valid gate. As an arm of run 2 above it solves as many and needs 6% fewer ticks on the satisfiable instances both solve (interval 0.865 to 1.020).
- **A run with a tick limit skips the lucky phases** (`solve_with_assumptions` requires `work_limit.is_none()` for `try_lucky`), so every tick-budget screen measures the solver without them, and a wall-clock gate measures it with them. Instances that a lucky phase decides are counted differently by the two kinds of run. Not changed here; the cheap fix is to charge the lucky phases' work to the tick counter and poll the limit inside them.
- **`Config::validate` accepts any `var_decay` in (0, 1)**, including values so small that `var_inc /= var_decay` overflows in one conflict; `bump_var` rescales when a score passes 10¹⁰⁰, not when the increment does. Found by the reviewer of the reorder port; pathological settings only, not changed here.
- **The separator pilot's "spectral" directions were not eigenvectors** (24 LOBPCG iterations, convergence warnings on 363 of 487 inputs, as its note says). With a preconditioned solve the Fiedler vector converges on all but a handful of components here (section O), so that pilot's "scarcity of cuts" is a statement about its approximate directions.

## Reproduction

Branch `spectral` (worktree `../sat_solver-spectral`) holds the scratch instrumentation and the reorder port; neither is merged. Their diff against `2b2f04a` is [`solver-changes.patch`](2026-11-26-spectral-uses/solver-changes.patch). The in-solver phase hint is on branch `polarity-hint` (`1031310`). Scripts are in `scripts/spectral/`; each starts with its usage. Python 3.13 via `uv` with numpy, scipy and pyamg; set `OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1` (without it fourteen workers drove the load to 200).

| Binary under `/tmp/review-bins/` | Source | sha256 (first 16) | Used for |
|---|---|---|---|
| `sat-solver-2b2f04a` | `2b2f04a` | `044abb18c7b48aa6` | order arms, speed and huge-page panels |
| `sat-bench-2b2f04a`, `sat-scramble-2b2f04a` | `2b2f04a` | `11bf9a1b94aae000`, `c8063388aeaaa6d1` | harness, scrambled copies |
| `tools/bin/kissat`, `tools/bin/cadical` | 4.0.4, 3.1.0 | `53ff479bd7890a24`, `702e0a9bc33d5cb4` | reorder ablation, order arms, speed and layout ablations |
| `sat-solver-trace3` | `spectral`, tree of `90db09a` before its hint modes | `4e03ba1ee6da6736` | conflict traces (S1 to S3) |
| `sat-solver-reorder1` | `487bfc9` | `ef0547ababef78e1` | `replace` hints on `scr2611` (reordering off), counter comparison with kissat |
| `sat-solver-reorder4` | `17b2a41` | `08f11abb7fcccb91` | `--reorder` arm |
| `sat-solver-reorder5` | `49c268f` | `9b01def3a87e7ed0` | `replace` hints on the later copies (reordering off) |
| `sat-solver-prior`, `sat-solver-hint` | `232ef4b`, `c4f54ac` | `53f6bffcb7679434`, `cbc72134876c1631` | decision-prior counters, hint agreement |
| `sat-solver-hint2` | `spectral`, tree of `90db09a` | `b48d28d718b08807` | hint modes `start` and `rephase`, run-2 baseline |
| `sat-solver-probefix` | `2b2f04a` + `c7ad059166` | `e006f5214cf8f31e` | probing that keeps phases |
| `sat-solver-polarity` | `polarity-hint` `1031310` | `ddbcf01afaca0e0c` | `--phase-hint polarity` |
| `sat-solver-hugepages4`, `sat-bench-hugepages4` | `huge-pages`, before the last review fixes of `d180476` | `f624f1a2eff9e969`, `7518e65c2cae1d77` | huge-page check; the first check used the first build (`1d61d20cc32f4183`, `170349c0d21a62f4`) |

Every one of these searches exactly like `2b2f04a` with its new switches off: identical work ticks, conflicts and decisions on the 40 `dev-control` instances (`scr2611` copies, 5·10⁸ ticks) for the first scratch build and `reorder5`, and on one to five instances for each later build.

```sh
# variants (orig, scrambles, structured orders, window copies) and their locality
uv run scripts/spectral/variants.py --pool benchmarks/gbd/pool-v2/dev --hashes pool.txt --out /tmp/spectral/v \
  --scramble /tmp/review-bins/sat-scramble-2b2f04a --seeds 2611 2612 --from-scr spec rcm \
  --from-orig rename:1 shuffle:1 shufflec:1 shufflel:1 reverse specnames rcmnames window:1 window:2 --jobs 6
uv run scripts/spectral/spans.py --variants /tmp/spectral/v --hashes pool.txt --out spans.jsonl \
  orig scr2611 spec rcm specnames rcmnames
# one arm (through scripts/queue.sh), then the comparisons
sat-bench run --solver 'ours=/tmp/review-bins/sat-solver-2b2f04a --tick-limit 2650000000 {input}' \
  --instances /tmp/spectral/v/VARIANT --timeout 300 --jobs 16 --stat ticks --stat conflicts --out runs/spectral-order-ours-VARIANT.jsonl
uv run scripts/spectral/compare.py --budget 2650000000 --base scr2611 --arm orig=A.jsonl,A.retry.jsonl --arm scr2611=B.jsonl ...
uv run scripts/spectral/lottery.py --budget 2650000000 --arm orig=A.jsonl,A.retry.jsonl --arm ...   # ten order arms
# traces and signal census; phases; summaries
uv run scripts/spectral/census.py --list census-instances.tsv --cnf-dir /tmp/spectral/v/orig \
  --solver /tmp/review-bins/sat-solver-trace3 --out census.jsonl --jobs 10
uv run scripts/spectral/phases.py CNF --model SOLVER_OUTPUT --out phases.jsonl [--write-phases DIR] [--no-eigen]
uv run scripts/spectral/summarize.py census census.jsonl; uv run scripts/spectral/summarize.py phases phases.jsonl
# hints from files: hint.sh appends --phase-file DIR/<hash>.<name>.phase to the solver command
sat-bench run --solver 'ours=scripts/spectral/hint.sh phase HINTDIR propagate.phase /tmp/review-bins/sat-solver-hint2 --phase-hint-mode start --tick-limit 2650000000 {input}' ...
uv run scripts/spectral/compare.py --budget 2650000000 --base none --only pool-sat.txt --arm 'none=N1.jsonl;N2.jsonl' --arm 'start=S1.jsonl;S2.jsonl'
uv run scripts/spectral/hint_panel.py summary hint-agreement.jsonl
# speed panels: several variant directories in one invocation, then rates per variant or per solver
sat-bench run --solver 'ours=/tmp/review-bins/sat-solver-2b2f04a --tick-limit 1500000000 {input}' \
  --instances /tmp/spectral/v/big-orig /tmp/spectral/v/big-scr2611 ... --timeout 300 --jobs 8 --stat ticks --stat conflicts --stat propagations --out runs/spectral-speed-big2.jsonl
uv run scripts/spectral/speed.py runs/spectral-speed-big2.jsonl --base orig
uv run scripts/spectral/speed.py runs/spectral-speed-refs.jsonl --solver cadical-arena3 --against cadical-arena1
# huge pages: the same binary twice in one invocation
sat-bench run --solver 'ours=BIN --tick-limit 1500000000 {input}' --solver 'ours-thp=env GLIBC_TUNABLES=glibc.malloc.hugetlb=1 BIN --tick-limit 1500000000 {input}' ...
# kissat's reorder: one invocation, two solvers
sat-bench run --solver 'kissat=tools/bin/kissat {input}' --solver 'kissat-noreorder=tools/bin/kissat --reorder=0 {input}' \
  --instances /tmp/spectral/v/scr2611 --timeout 20 --jobs 13 --stat conflicts --stat reordered --out runs/spectral-kissat-reorder-scr2611.jsonl
```

Data next to this note (`2026-11-26-spectral-uses/`): `pool.txt`, `spans.jsonl` (locality of every variant), `fiedler.jsonl` (per-component eigenvalue, residual, iterations; rank correlation with the original numbering), `census.jsonl` and `census-instances.tsv` (S1 to S3), `phases.jsonl` (S4), `propagate-hints-scr2612.jsonl`, `hint-agreement.jsonl`, `prior-decisions.tsv`, `panels.tsv` (the instances of the `big`, `big12`, `flat` panels and the label subsets), and the `sat-bench` records of every arm in `runs.tar.xz`. The `perf stat` and peak-memory figures of section M are single measurements made by hand (`perf stat -e cycles,instructions,cache-misses,dTLB-load-misses`, `/usr/bin/time`), not archived as files. UNSAT answers in the arms are `unsat_unchecked`: no proofs were written; SAT answers are model-checked by the harness against the file the arm ran on, and no arm contradicts another or the GBD label.

`panels.tsv` has one row per pool instance and one 0/1 column per subset: `big`, `big12`, `flat-gain`, `flat38`, `orig-local`, `orig-random`, `pool-sat`, `pool-nonsat`.
