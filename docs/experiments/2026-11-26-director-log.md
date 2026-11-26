# Director log, 2026-11-26

Spectral follow-up, one director on branch `spectral` (worktree `../sat_solver-spectral`, from `2b2f04a`). User brief: find what, if anything, a spectral embedding of the formula is worth to the solver (ideas: spectral conflict activity, clause dispersion, nearest-neighbour retrieval, spectral phases, projected Laplacian, randomized kernels, GPU), report anything wrong in the current code, and, added during the day, explain why there is no speed-up if there is none. Result and data: [`2026-11-26-spectral-uses.md`](2026-11-26-spectral-uses.md).

## Plan and what was fixed before any run

- Every proposed use got a prize or premise check that gives the embedding to the solver for free (computed offline, cost not charged), in the order "what would the solver gain if the information were free". No in-solver eigen-solver was to be built before a check passed.
- Pool: the 658 dev-split candidates of pool v2, not `dev-race`, which is selected by kissat's time on the original order and would bias an order experiment.
- Arms compared at a deterministic work budget (ticks), one `sat-bench` invocation per arm through `scripts/queue.sh`; the note has the pre-registered criteria and the amendments made before the affected results were read (budget halved to 2.65·10⁹ ticks, wall limit raised after 67 wall timeouts and those rerun, one instance dropped).

## What was done, in order

1. **Order (O).** Variants of every instance (two scrambles, Fiedler and RCM orders computed from the scramble); locality census; five arms at equal work. Fiedler order: most local by span, 242 solved against 244 and 244 for the scrambles and 256 for the original.
2. **Signals (S1 to S3).** Scratch `--conflict-trace`; 37 traced instances; variance explained, next-window prediction, partial correlations, clause use against dispersion. No premise for a low-rank activity or a dispersion term.
3. **Phases (S4).** Sign patterns of a signed embedding against models of 115 satisfiable instances: coin level. The eigenvector-free version (`propagate`) looked better and was run in the solver on four renamed copies: no instance more, about 8% less work on commonly solved satisfiable instances.
4. **Degree prior.** S1 pointed at the occurrence count; kissat has a pass built on it (`reorder`). Measured its prize in kissat first (nothing), ported it anyway as an opt-in to test the mechanism in ours (nothing; four review rounds, agent `ReorderReview`). Not merged.
5. **Why (user request).** Single-aspect variants of the original order, decision-prior counters, hint-agreement probe, ten-order lottery analysis, budget sensitivity.
6. **Review of the note and scripts** (agent `SpectralNoteReview`): 15 findings, among them a real error in the trace reader (bumps listed after the queue sort, prefix taken as the first-UIP side), degree ties split by index, deleted clauses counted as unused, and conclusions stated more strongly than the arms allow. Trace fixed (`45d6e03`), census rerun, sections reworded; second review pass on the fixes.
7. **Order as memory layout.** The equal-work arms hide cache effects by construction. Same-invocation speed panels on the 48 largest instances, `perf stat` on one instance, reference solvers on the same files, arena-order and variable-compaction ablations in CaDiCaL and kissat, huge pages through the glibc tunable, and a locality-preserving scramble as a candidate repetition unit.
8. **The hint as an added target.** The family trade of item 3 (one family lost with the all-false start, another gained) suggested keeping the constant target and adding the hint. Exploratory run on three copies: +32 of 981. Rule written, then a confirmation run on two fresh copies with five arms (no hint, spread hint, plain polarity hint from a file, the same computed in the solver on branch `polarity-hint`, and the unmerged probing fix of 2026-11-23): spread hint +9 of 654 (p = 0.32), plain hint +2, in-solver +2, probing fix 0 with 6% fewer ticks. Not confirmed. The rule had two copies where a gain of this size needs four; that was my error in writing it.
9. **Huge pages applied (user decision, 16:50).** Branch `huge-pages`, commit `d180476`, merged to main and built there: `sat-solver` restarts itself with glibc's tunable, `sat-bench` sets it for every solver command and records it, wall comparisons refuse mixed records. Four review rounds (agent `HugePagesReview`); the first implementation re-executed a path, had a substring test for the tunable and a cache that mixed records, all found by the reviewer. Check: 0.93 to 0.94 of the wall time on the 12 largest instances, identical search.
10. **Kissat on the original order and on shuffled literals** (two 20 s arms, to see whether the original order's small gain is ours alone): see the note, section O.

## Machine time, 11:50 to 16:46 (asked by the user)

The 52 `sat-bench` invocations whose records were complete by 16:46 ran back to back (gaps of 8 minutes in total) and used 65.9 core-hours of solver time. 58.8 of them (89%) went into runs that end without an answer: at a 2.65·10⁹ tick budget 333 of the 657 pool instances are solved by none of the ten orders, and most arms ran on the whole pool (some phase arms on the 327 instances labelled `sat`, the speed panels on subsets).

| Block | Core-hours | Wall minutes |
|---|---:|---:|
| order arms (12 variants) | 26.6 | 95 |
| phase arms (hint modes, copies) | 25.8 | 107 |
| speed panels | 6.6 | 59 |
| kissat with and without `reorder` | 4.6 | 22 |
| eigen-solves (not through `sat-bench`) | about 3.3 | |
| trace census, five runs | about 2 | |

Where the time could have been less, with what each saving would have cost:

- **A subset screen.** Later arms could have run only on instances that an earlier arm solved, with a full-pool run for the arms that mattered. That changes the endpoint: the first three order arms solve 290 formulas between them, and later arms solved 64 formulas outside that set, 38 of them in the order variants. It would have had to be declared as a subset screen beforehand, and it can hide exactly the gain a new arm is run to find. A proposal, not a saving I can claim.
- **More than one job per physical core.** These were tick-budget arms, whose answer does not depend on the load, so they need not follow the rule for wall-clock work. Not measured as a saving: the first batch at 28 jobs hit the wall limit in 67 runs, which had to be repeated.
- **Reruns, which were waste:** the census five times (review fixes to the trace format), the 67 wall-timeout runs, the first arm at twice the budget, one redundant arm (`shuffle1`, identical to `shufflec1`).

For the next screen of this kind: fix the trace format before the first census, size the wall limit for the job count before the first batch, and decide before the run whether later arms get the whole pool.

## Decisions

- Merged to main: huge pages (`d180476`); this note with its data and scripts; the entry in `docs/research-directions.md`.
- Not merged: the reorder port and the trace instrumentation (branch `spectral`, archived as `solver-changes.patch` next to the note); the in-solver polarity hint (branch `polarity-hint`, `1031310`).
- No spectral component is built, in the solver or on the GPU.
- Left to the user: block-local renamed copies in the gate protocol (measured in section M, not adopted); a four-copy run to decide the spread hint; the regular gate for the probing fix; lucky phases under a tick limit.

## Established, and only claimed

- Established by runs here: the order results at equal work and the lottery between orders; the rate loss from renaming in three solvers; the huge-page gain and its identical search.
- Measured, with a narrower meaning than the summary words suggest: the three signals add little to the solver's own in trace metrics on 37 instances (no solver outcome was tested with them); the plain polarity hint as an added target shows no confirmed gain in solved instances, and its in-solver version needs 1.115 (1.005 to 1.236) times the ticks on satisfiable instances both solve.
- Claimed with thin evidence: the size of the spread hint's gain; that the original order's lead is a fine-grained tie-breaking effect (a hypothesis the variants are compatible with); every `perf stat` figure (single runs on one instance).
