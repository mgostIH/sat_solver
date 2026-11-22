# Chu, Harwood and Stuckey — Cache Conscious Data Structures (2009)

## Citation
Geoffrey Chu, Aaron Harwood and Peter J. Stuckey, “Cache Conscious Data Structures for Boolean Satisfiability Solvers,” JSAT 6 (2009), 99–120. [PDF](../2009-chu-cache.pdf).

## Problem
Reduce cache misses in two-watched-literal propagation without relying on a more favorable search heuristic.

## Method
- Baseline watches point to separately allocated clauses with size/flags, activity and 32-bit literals. Process the list of each newly false watched literal; retain a satisfied watch, move it to a non-false replacement, or propagate/conflict on the other watch.
- Inline the first 12 four-byte watch entries after a 16-byte vector header (one 64-byte line); spill further entries to a separate body. This avoids a second access for short lists at the cost of more complicated indexing.
- Pack fixed-size clause heads in one array and cache-line-sized linked tail chunks in another, with reusable free blocks and 32-bit head indices. For a four-word head, store clauses of length at most four inline; longer clauses store three literals and a tail index. Tune head size jointly with other optimizations.
- Store a clause literal with its index in each watch entry; a true cached literal proves satisfaction without accessing the clause. For binary clauses store the other literal and a binary tag, so propagation needs no clause read. For ternaries store both other literals inline and attach to all three lists; this avoids ternary clause reads but increases watch processing.
- Optionally pack four three-valued variable assignments per byte using two bits each; mask and shift on accesses and updates. Extra operations trade off against better locality.

## Claims
Section 4.1/Table 1: MiniSat 2.0 geometric-mean runtime 59.05 s; four-word packing alone 49.78 s (1.19×), cached first literal 47.91 s (1.25×), all five watch/packing/first-literal/binary/ternary changes 33.16 s (1.80×). Simulated L2 misses per inner loop fall from 0.64 to 0.16 for the combination. Binary alone is 0.96× and packed assignments alone 1.00×. Another 33 instances also show 1.80×. Table 2: at eight threads the combination is 2.40× faster than unmodified PMiniSat.

## Evidence & setup
Section 4: 24 medium industrial SAT 2007 instances in nine classes, plus 33 further industrial instances; Xeon Pro 2.4 GHz, 32 KB L1, 4 MB L2, 64-byte lines, gcc 3.4.5 `-O3`; 25 baseline and 20 modified random-seed runs. Cachegrind statistics cover only ten instances with one run each. Parallel results use an eight-core 2.8 GHz Harpertown Mac, 20 runs. Section 3: 105 of 119 instances had over 75% of encountered lists of length at most 16.

## Limitations / caveats
Our assessment: old hardware and MiniSat layout; speedups are not additive and do not directly predict this solver. Ternary three-list processing changes work and needs careful conflict/reason handling; packing can cost more instructions than it saves. The observed best head grows from four words alone to 16 with the other optimizations.

## Relevance to this project
Our `Vec<u32>` arena already combines `[len, meta, lits...]` and uses 32-bit offsets; `{blocker, tagged cref}` watches already implement the cached-literal shortcut and special binary propagation, including binary watches in the same lists. `vals` stores one `i8` per literal, including complements, rather than two bits per variable. [INFERENCE] The clearest remaining isolated experiment is packed assignments, not reimplementing blockers or introducing a slab; compare its extra decode/update cost and locality. Inline watch heads, split clause heads/tails and ternary entries are more invasive alternatives, not assumptions of improvement.

## Reproduction idea
[INFERENCE] First benchmark two-bit-per-variable assignment storage against current `vals` on fixed industrial SAT/UNSAT inputs and seeds, keeping propagation order unchanged. Measure total runtime, propagations, instructions, cache misses and memory; continue only if end-to-end gains recur on held-out larger instances without meaningful small-instance regression, otherwise stop.
