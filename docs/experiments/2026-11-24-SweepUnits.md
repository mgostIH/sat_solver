# SweepUnits — subsumptiontest backbone gap

**Result:** Native sweeping visits Kissat's productive seeds but sees much smaller formulas. When given the exact two reference queries, native Kitten hits its 1,000-conflict limit rather than returning a wrong SAT; both replay refutations verify with a larger allowance. A scratch pass using wider environments and no per-query conflict cap finds units on all ten copies by termination and reduces conflicts on all ten (geometric mean −13.4%), but still trails Kissat. No production change.

## Plan (15:17, before runs)

Compare pinned batched-sweep native and Kissat 4.0.4 on seed-11 source dumps `0c9da400` and `74931e82`, renamed with seeds 1–5. At 20,000 conflicts test the prior seed-1 observation that Kissat gets sweep units and native gets none; trace candidates, formulas and queries, then ablate Kissat at the divergence. Hypotheses: candidate coverage, extracted formula, or mini-query behavior rather than a lack of queries. Make one source-justified scratch intervention; measure horizon yield and checked SAT up to 2M conflicts against the same unmodified native binary. An intervention must retain native proof-producing mini-query and root consequence paths. Stop on located divergence and intervention results, or after 90 minutes. Run one solver process at a time.

**Horizon amendment (15:21).** The first complete 20k pair, `0c9da400` seed 1, gives zero sweep calls to Kitten in Kissat, so that horizon cannot expose its later units. Keep the 20k results; add a common 120k horizon, earlier than the least of the ten known reference solves (134,290 conflicts). The earlier verified full-run reports give first productive reference probes as late as about 145k, so also trace seed 1 of each instance through each reference's first productive probe and compare native up to the same conflict count where needed. Do not equate a terminal Kissat count with a fixed-horizon native count.

**Copy provenance correction (15:25).** The prior FamilyGap results used direct renamings of the input cache, not renamings of the seed-11 dumps. The two sets differ even after dropping the scrambler comment. Use the assigned seed-11 set for the five-copy tables; also trace the exact FamilyGap seed-1 files on both engines to resolve the original observation. The common 120k cap itself does not depend on the new copies solving no earlier; terminal outcomes, if any, are separate from fixed-cap comparisons.

## First matched horizon: 20,000 conflicts

The early-yield premise fails at this horizon on all ten new copies: **both** engines report 0 units and 0 equivalences. Kissat has not made even one sweep mini-query, despite two executed (empty and completed) rounds per copy. The native engine already makes over a thousand queries per copy. It has no UNSAT sweep query in any of these cells.

| Input / seed | Native rounds / environments / SAT / UNKNOWN | Kissat actual conflicts / rounds / environments |
|---|---:|---:|
| `0c9da400` 1 | 3 / 568 / 1,360 / 2 | 20,005 / 2 / 0 |
| `0c9da400` 2 | 3 / 568 / 1,376 / 1 | 20,001 / 2 / 0 |
| `0c9da400` 3 | 3 / 568 / 1,355 / 1 | 20,001 / 2 / 0 |
| `0c9da400` 4 | 3 / 568 / 1,376 / 1 | 20,005 / 2 / 0 |
| `0c9da400` 5 | 3 / 568 / 1,379 / 1 | 20,002 / 2 / 0 |
| `74931e82` 1 | 3 / 862 / 1,324 / 1 | 20,003 / 2 / 0 |
| `74931e82` 2 | 2 / 805 / 1,190 / 1 | 20,002 / 2 / 0 |
| `74931e82` 3 | 2 / 799 / 1,224 / 1 | 20,001 / 2 / 0 |
| `74931e82` 4 | 2 / 801 / 1,212 / 0 | 20,002 / 2 / 0 |
| `74931e82` 5 | 3 / 862 / 1,326 / 1 | 20,003 / 2 / 0 |

No solver terminated before the horizon. Native stops at exactly 20,000; Kissat checks limits less frequently. The source dumps contain 568 variables / 553,495 clauses and 862 / 855,716, respectively; 95.1% and 96.9% of clauses have length 11. Neither dump has a pure variable or any variable with both polarity counts ≤1,024. Minimum combined occurrences are 7,615 and 7,028: one complete seed neighborhood has more clauses than the initial **whole** native environment can hold.

## Matched 120,000-conflict horizon

A is `0c9da400`, B is `74931e82`; the digit is the seed applied to the seed-11 dump. Values are **environments / sweep units / sweep equivalences**. Native horizon counts are reconstructed from rounds with `conflicts ≤ 120000` in the checked solve trace; this avoids rerunning the same deterministic prefixes. Two separate capped runs of the combined arm (A1 and B1) reproduce those trace totals. Reference actually stops at 120,000–120,006, with no sweep in the short overshoot. All runs are nonterminal at the cap.

| Copy | Kissat | Native `--sweep` | Native combined intervention |
|---|---:|---:|---:|
| A1 | 41 / 123 / 0 | 744 / 0 / 0 | 3 / 1 / 0 |
| A2 | 42 / 120 / 0 | 737 / 0 / 0 | 4 / 2 / 0 |
| A3 | 9 / 26 / 0 | 734 / 0 / 0 | 3 / 0 / 0 |
| A4 | 40 / 116 / 0 | 738 / 0 / 0 | 4 / 2 / 0 |
| A5 | 0 / 0 / 0 | 745 / 0 / 0 | 3 / 1 / 0 |
| B1 | 55 / 148 / 0 | 1,059 / 0 / 0 | 5 / 3 / 0 |
| B2 | 47 / 147 / 1 | 1,072 / 0 / 0 | 4 / 2 / 0 |
| B3 | 53 / 165 / 0 | 1,056 / 0 / 0 | 3 / 0 / 0 |
| B4 | 55 / 135 / 0 | 1,068 / 0 / 0 | 5 / 4 / 0 |
| B5 | 53 / 167 / 0 | 1,061 / 0 / 0 | 5 / 4 / 0 |

Kissat reaches units on 9/10 at the matched cap (A5 is still ineligible) and 10/10 by termination. Native is still at zero units/equivalences on 10/10, with zero UNSAT mini-queries at this horizon and at termination. For all rounds/environments/query outcomes see [cells.tsv](SweepUnits/cells.tsv). The first unit on the exact FamilyGap copies follows a different conflict trajectory, analyzed next.

## First divergence on the exact FamilyGap copies

Kissat initially refuses **every** seed, because neither polarity may exceed the clause cap (`tools/src/kissat/src/sweep.c:1478–1495`). An empty sweep counts as completed (`:1612–1642`); later executed rounds use the resulting larger caps (`:107–135`). For original `0c9da400` seed 1 it executes three empty rounds at 0, 8,469 and 45,244 conflicts, growing the per-polarity clause cap 1,024 → 2,048 → 4,096 → 8,192. For original `74931e82` seed 1 the first two at 0 and 8,909 are empty; the first eligible seed at 47,601 has signed counts 3,890 + 2,838, and that one-seed round completes. The delay after empty rounds and growth are separate policies.

| Exact input | First productive ref conflict | Seed variable | Actual depth | Variables / clauses | Queries (SAT / UNSAT / unknown) in first productive **environment** | First failed assumption |
|---|---:|---:|---:|---:|---:|---:|
| `0c9da400` direct seed 1 | 145,033 | 63 | 2 | 568 / 16,583 | 6 / 3 / 0 | -491 |
| `74931e82` direct seed 1 | 47,601 | 154 | 1 | 862 / 6,728 | 4 / 1 / 0 | -154 |

Although the configured depth has grown to 3, these environments use depths 2 and 1, respectively. Kissat tests the clause bound before expanding a **variable**, then processes both signed incidence lists without rechecking it (`sweep.c:1298–1350`). Its variable bound is checked after each clause is accepted, not by rejecting clauses that introduce too many variables (`:1340–1345`). Thus B's first environment is exactly all 6,728 connected clauses of the sole eligible seed, overshooting 4,096; A's first env starts with the seed's 6,732 occurrences and goes past 8,192 while expanding a second variable. Native enqueues any unassigned representative with an occurrence regardless of signed density (`crates/sat-cdcl/src/solver/sweep.rs:765–777` at `a820b22`); it needs to drain that queue before growing (`:778–812`). It checks the hard clause cap after every occurrence (`:376–386`) and proactively rejects clauses that would exceed its variable cap (`:399–423`); a full variable budget therefore leaves it searching huge incidence lists for clauses over the smaller set already found. This changes the local formula, not just the number of solver calls.

Reference tests a backbone candidate by solving under its negation (`sweep.c:668–704`, `:40–50`); native does the same (`sweep.rs:515–529`, `:179–211`), with an added 1,000-conflict query cap, different tick currency and different candidate refinement. Those differences are not evidence of an incorrect SAT answer. Exact-formula replay below compares the same clauses and assumption.

The first A environment produces `491`, `102`, and `63`, in that order. This matters for candidate joins: the same environment can prove units of other variables, so pair by the **seed** of the environment before comparing the assumption literal. Some later reference mini-refutations create more than one lifted unit, and some only establish an implication, so UNSAT-query totals are not unit totals.

Every productive reference seed through the 180k trace is in the native initial queue, and visited: [32/32 on A](SweepUnits/orig-a1-seed-join.tsv) and [67/67 on B](SweepUnits/orig-b1-seed-join.tsv). Native finds zero UNSAT queries through 180k on both exact copies. The first productive seeds illustrate the difference:

| Copy / seed | First native env (conflict: vars / clauses / depth) | Next native env | First reference env |
|---|---:|---:|---:|
| A / 63 | 0: 256 / 331 / 2 | 56,006: 512 / 2,048 / 1 | 145,033: 568 / 16,583 / 2 |
| B / 154 | 0: 256 / 128 / 2 | 59,629: 512 / 2,048 / 2 | 47,601: 862 / 6,728 / 1 |

The entire native cycle at 256 variables has 231–427 clauses per env on A and 85–150 on B; the second cycle uses 2,048. Unit-producing ref environments span 8,872–16,700 clauses on A and 6,728–17,431 on B. The next B native visit is *after* the first reference unit; it is still much smaller. Neither native run asks the first failed reference assumption in either observed environment for the same seed. This is missing *environment coverage*, not missing seed tickets.

The [per-round trace table](SweepUnits/original-rounds.tsv) records queued candidates, actual conflicts, environment sizes, query statuses and lifted core units. The traced mini UNSAT counts are solver status counters, not individually checked refutations; the two causal comparisons below are proof-checked.

Clause-content check on the exported formulas (sorting literals within each clause) confirms they are not identical or necessarily nested across host trajectories. A's later native env shares 1,707 of its 2,048 clauses with the reference env; B's later one shares 553. For B, under `-154` all negative-seed clauses are already satisfied: Kissat includes 3,890 **positive** seed clauses, vs 69 and 351 in the two native visits. This also explains why a large enough hard clause cap need not lose the first B proof: the positive occurrence list is copied first and fits within 4,096.

### Cross-replay of the exact clauses and assumptions

For each first productive environment, export its original clauses in DIMACS space from the trace; add the failed assumption as a unit to the checker input, but pass it as an assumption to the mini-solver. Replay with the unmodified Rust `Kitten` and fixed replay RNG seed 1, as one fresh query with a 100M-tick guard (not an attempt to reproduce incremental phase/lemma history).

| Candidate query | Rust Kitten on its own two traced environments | Rust Kitten on exact Kissat environment, cap 1,000 conflicts | Same environment, cap 100,000 |
|---|---|---|---|
| A / seed 63, assume `-491` | SAT / SAT, both models checked | UNKNOWN, 1,000 lemmas / 911,707 ticks | UNSAT, 6,242 lemmas / 6,044,366 ticks; DRUP verified |
| B / seed 154, assume `-154` | SAT / SAT, both models checked | UNKNOWN, 1,000 lemmas / 889,238 ticks | UNSAT, 6,019 lemmas / 6,217,405 ticks; DRUP verified |

The narrow native formulas really permit the negated literals; on equal clauses Rust does **not** return SAT. Its query-conflict cap then becomes a second barrier. Native `kitten.rs:204–259` checks both work and conflicts; Kissat `sweep.c:53–60` sets the remaining round ticks, and `kitten.c:1897–1927` searches without this separate per-query conflict count limit. Results established here do not rule out different query costs when the actual in-sweep prior models and lemmas differ.

### Reference ablation at first productive horizon

Cells are environments / SAT mini-queries / units; all equivalence counts are zero. Compare on each original copy at the same conflict cap (Kissat overshoot at most 3).

| Reference arm | A direct seed 1 at 150k | B direct seed 1 at 120k |
|---|---:|---:|
| Full | 9 / 46 / 25 | 52 / 259 / 145 |
| Freeze the variable cap at 256 (`--sweepmaxvars=256`) | 568 / 586 / 0 | 1 / 1 / 0 |
| Freeze clause growth at 1,024 (`--sweepmaxclauses=1024`) | 0 / 0 / 0 | 0 / 0 / 0 |
| Hard clause cap inside occurrence traversal (scratch) | 23 / 110 / 24 | 110 / 519 / 123 |
| Freeze the depth cap at 2 (`--sweepmaxdepth=2`) | 9 / 46 / 25 | 52 / 259 / 145 |

The small-variable arm actually visits candidates and does not find units. The small-clause-cap arm tests eligibility as well as extraction, so it shows that signed-count gate plus growth matters but does not isolate the clause count of a built environment. In contrast, the hard-cap ablation keeps eligibility/growth and applies the cutoff to extraction only; it leaves most yield on these two cells, including B's first unit. A hard clause bound at a sufficiently high level is therefore compatible with the mechanism; Kissat's overshoot is an observed size difference, not established as necessary. A depth increase from 2 to 3 is unnecessary on these cells. Previous [model-checked FamilyGap ablations](2026-11-24-FamilyGap.md#partial-reference-ablations) show that switching off sweep altogether raises full solves on both instances on direct seeds 1–3.

## Scratch intervention

Reinstate the reference-shaped environment policy together: index by signed occurrence, schedule two-sided seeds whose individual counts fit the current cap (including the check on retained tickets at pop), complete empty eligible queues so the caps grow, traverse positive then negative buckets, check the clause cap only between expansions, and admit an entire clause before applying the variable cap. This is one combined policy test, not an estimate of every edit's marginal contribution. It retains native cadence, ranking tie-break, work meter, query conflict cap, native clause-reference insertion order within each occurrence bucket, and proof/lifting paths; it does not transplant Kissat's host, dense watches, or Kitten. Signed counts include tombstones after same-round native rewrites, so this patch is not a port of dense-count maintenance. No clause is admitted merely on statistical evidence: a mini formula still consists of active input/learned clauses simplified by host root facts, with proof lifting unchanged.

**Conditional follow-up (15:35).** On new seeds A1 and B1, the extraction-only arm now assembles full-variable environments with about 7–19k clauses, but at 120k has zero units or equivalences and 23 / 22 UNKNOWN mini-queries (only two each exhaust the entire round allowance). Several UNKNOWNs come well before the round's tick budget expires; e.g. the sole 862-variable, 7,022-clause B1 trial at conflict 7,029 stops its first query at 509,188 total mini+setup ticks against 2,368,246 offered. Compare exactly this extracted-shape binary with `--sweep-query-conflicts 18446744073709551615`, corresponding to reference having only a round tick limit, and include stock native with the conflict cap lifted on the two diagnosis cells to separate size from cap. Still keep the native round tick budget.

| New copy, 120k conflicts | Arm | Environments | SAT / UNSAT / UNKNOWN queries | Units / equiv. |
|---|---|---:|---:|---:|
| A1 | Stock extraction, no query conflict cap | 744 | 2,493 / 0 / 2 | 0 / 0 |
| A1 | Reference-shaped extraction, stock query cap | 9 | 35 / 0 / 23 | 0 / 0 |
| A1 | Reference-shaped extraction, no query conflict cap | 3 | 7 / 1 / 3 | 1 / 0 |
| B1 | Stock extraction, no query conflict cap | 1,059 | 2,551 / 0 / 1 | 0 / 0 |
| B1 | Reference-shaped extraction, stock query cap | 15 | 22 / 1 / 22 | 0 / 0 |
| B1 | Reference-shaped extraction, no query conflict cap | 5 | 27 / 3 / 3 | 3 / 0 |

Neither change alone produces a unit in those controls. Removing the query cap on the wide policy gets nonzero units but not reference parity: all six combined-arm UNKNOWNs at this horizon exhaust **round** work. The wide patch's sampled A1/B1 extraction-only work is 45.6M/57.8M extraction ticks at 120k, versus 2,185.7M/3,708.9M with narrow stock extraction and the cap lifted. These extraction counters include building the index. At 20k, extraction alone consumes 2,168.2M/3,512.2M stock work ticks on A1/B1; many cheap SAT queries do not imply a cheap startup pass.

## Checked solves, 2M conflict cap

Entries are conflicts to verified SAT, with terminal sweep units/equivalences in parentheses. All 30 models passed the independent original-input check; no cell reached the conflict or wall cap. Do not directly compare the terminal unit counts as matched-horizon statistics.

| Copy | Kissat | Native `--sweep` | Native combined intervention | Intervention / native |
|---|---:|---:|---:|---:|
| A1 | 141,031 (477/204) | 530,948 (0/0) | 426,544 (22/0) | 0.803 |
| A2 | 141,161 (466/20) | 496,015 (0/0) | 459,042 (17/0) | 0.925 |
| A3 | 208,250 (121/0) | 496,016 (0/0) | 449,044 (17/0) | 0.905 |
| A4 | 141,268 (463/35) | 496,028 (0/0) | 477,098 (17/0) | 0.962 |
| A5 | 207,681 (120/0) | 523,257 (0/0) | 454,694 (21/0) | 0.869 |
| B1 | 162,363 (277/2) | 775,526 (0/0) | 668,495 (45/0) | 0.862 |
| B2 | 163,720 (287/1) | 806,213 (0/0) | 669,083 (56/0) | 0.830 |
| B3 | 152,481 (347/0) | 820,029 (0/0) | 679,107 (149/0) | 0.828 |
| B4 | 170,728 (271/0) | 759,010 (0/0) | 701,591 (45/0) | 0.924 |
| B5 | 152,729 (350/4) | 810,115 (0/0) | 624,107 (53/0) | 0.770 |

Native `--sweep` needs at least twice Kissat's conflicts on all ten. The combined scratch policy uses 0.891× native conflicts on A, 0.841× on B (paired geometric means), and still takes at least twice Kissat's conflicts in all ten. The [checked JSONL](SweepUnits/solves.jsonl) matches every solve input to the listed SHA-256.

**Decision (16:19): stop; divergence located and intervention measured.** Established: candidate tickets are present; environment coverage and the per-query cap jointly suppress yield; the combined treatment restores some yield and reduces conflicts on both sets of five copies. [INFERENCE] A small-clause-count hard stopping rule is not the only policy to revisit: dense instances need environment **coverage**, then enough mini work to certify an implication. The reference ablation does not justify unbounded clause overshoot, and the intervention does not isolate how much of the terminal conflict change comes from units versus RNG/search perturbation. Not done: a full budget-policy decomposition, broader benchmarks or production correctness gates. No default or wall-time promotion claim.

## Reproduction

Worktree `SweepUnits` started at main `e6111cd`; Rust base/pinned source `a820b22` (batched initial flips, sweep opt-in, default `sweep-yield-floor=0`); Kissat 4.0.4 source `8af8e56f174b778aef3aa45af9f739b2a5f492c2`. Only scratch sources were patched and built. Ryzen 9 9950X / Fedora, Rust 1.100.0, GCC 16.2.1; one solver process at a time, unlocked. Guards are 300s for horizon runs, 600s for 2M harness runs, 60s for local replay/checker. These are conflict comparisons, not wall-clock measurements. [SHA-256s](SweepUnits/sha256.txt) identify both pinned solvers, all scratch binaries, all inputs, and replay formulas/proofs.

Run from the checkout root (`src` is the saved bundle on the research branch):

```sh
root=/tmp/SweepUnits
src=$(realpath docs/experiments/SweepUnits)
mkdir -p "$root"/{cnf,logs,native-src,intervention-src,kissat-src,replay}
for item in a:0c9da400944b002f90fd385d4fdab385 b:74931e82fd208ed949fa44bccd80df6b; do
    for n in 1 2 3 4 5; do
        /tmp/review-bins/sat-scramble-8c7d812 \
            "/tmp/sat-bench-scr/s11/${item#*:}.cnf" seed="$n" > "$root/cnf/${item%:*}$n.cnf"
    done
done
for item in a:4b6bc8b33e5508719a545f042c6b202a914c9aa937e8d22df16bf01e4a43ca76 \
            b:0646652c84226b2d00338353ea1fcef10f0c55ce4b6a87319f0e81671d4f2166; do
    /tmp/review-bins/sat-scramble-8c7d812 ".cache/sat-bench/${item#*:}.cnf" seed=1 \
        > "$root/cnf/orig-${item%:*}1.cnf"
done
for copy in a1 a2 a3 a4 a5 b1 b2 b3 b4 b5; do
    st=0
    timeout 300 /tmp/review-bins/sat-solver-sweepbatch-a820b22 --sweep --conflicts 20000 -n \
        "$root/cnf/$copy.cnf" > "$root/logs/native-$copy.h" 2>&1 || st=$?
    printf '%s\n' "$st" > "$root/logs/native-$copy.h.exit"
    st=0
    timeout 300 tools/bin/kissat -s -n --conflicts=20000 "$root/cnf/$copy.cnf" \
        > "$root/logs/ref-$copy.h" 2>&1 || st=$?
    printf '%s\n' "$st" > "$root/logs/ref-$copy.h.exit"
done
```

Build the diagnostic programs and the intervention separately:

```sh
git archive a820b22 | tar -x -C "$root/native-src"
git archive a820b22 | tar -x -C "$root/intervention-src"
(cd "$root/native-src"; patch -p1 < "$src/native-trace.patch"
 env -u RUSTC_WRAPPER cargo build --release -p sat-cli -p sat-cdcl \
     --example sweep-units-replay --bin sat-solver
 cp target/release/sat-solver "$root/native-trace"
 cp target/release/examples/sweep-units-replay "$root/native-replay")
(cd "$root/intervention-src"; patch -p1 < "$src/native-intervention.patch"
 env -u RUSTC_WRAPPER CARGO_TARGET_DIR="$root/native-src/target" cargo build --release -p sat-cli
 cp "$root/native-src/target/release/sat-solver" "$root/native-intervention")
cp -a tools/src/kissat/. "$root/kissat-src/"
(cd "$root/kissat-src"; patch -p1 < "$src/reference.patch"
 patch -R -p1 < "$src/reference-hard-clauses.patch"
 ./configure --statistics; make -C build -j3 kissat; cp build/kissat "$root/kissat-trace"
 patch -p1 < "$src/reference-hard-clauses.patch"
 make -C build -j3 kissat; cp build/kissat "$root/kissat-ablate")
```

The native trace reuses `--sweep-trace` for round summaries and adds `su` candidate and query records; the reference patch extends the earlier [SweepParity `kissat-v1.patch`](SweepParity/kissat-v1.patch). `SWEEP_UNITS_TRACE=1` enables candidate-level records in both, and `SWEEP_UNITS_FORMULA=ID` adds clauses for that external seed. `su env` reports actual extraction depth, `su round` the cap. Unmodified native and extraction-only arms do not enable candidate instrumentation. The inherited `sp` round record includes skipped reference calls, offered/used work, query statuses and yield. `su unit` counts lifted core units; substitution-only units can be present in the `sp` total but not the candidate `su` count.

```sh
COPIES='orig-a1 orig-b1 a1 b1' bash "$src/run.sh" 180000 trace-ref
bash "$src/run.sh" 120000 trace-ref
COPIES='orig-a1 orig-b1' bash "$src/run.sh" 180000 trace-native
COPIES='a1 b1' bash "$src/run.sh" 120000 intervention intervention-long native-long
COPIES=orig-a1 bash "$src/run.sh" 150000 \
    trace-ref ref-hard-clauses ref-fixed-vars ref-fixed-clauses ref-depth2
COPIES=orig-b1 bash "$src/run.sh" 120000 \
    trace-ref ref-hard-clauses ref-fixed-vars ref-fixed-clauses ref-depth2
for copy in a1 b1 a2 b2 a3 b3 a4 b4 a5 b5; do
    COPIES="$copy" bash "$src/run.sh" solve intervention-long native ref
done
uv run --no-project "$src/cells.py" "$root"
for copy in orig-a1 orig-b1; do
    ref="$root/logs/trace-ref-$copy.180000"
    native="$root/logs/trace-native-$copy.180000"
    uv run --no-project "$src/trace.py" rounds "$ref"
    uv run --no-project "$src/trace.py" rounds "$native"
    uv run --no-project "$src/trace.py" compare "$ref" "$native"
done
```

For the exact-formula check, the raw traces yield replay inputs with the last clause an assumption unit. The native replay reads this last clause as an assumption; `sat-bench check-proof` independently canonicalizes and checks the formula **with** that last clause. Replay output and proofs are under `/tmp/SweepUnits/replay/`; [checker records](SweepUnits/replay-checks.txt) record strict parsing and the verification outcomes.

```sh
for spec in a:150000:4:63:-491 b:120000:3:154:-154; do
    IFS=: read -r kind horizon round seed assumption <<< "$spec"
    f="$root/replay/ref-$kind.cnf"
    uv run --no-project "$src/trace.py" formula \
        "$root/logs/trace-ref-orig-${kind}1.$horizon" "$round" "$seed" "$assumption" > "$f"
    timeout 60 "$root/native-replay" "$f" "$f.drup" 1000
    timeout 60 "$root/native-replay" "$f" "$f.drup" 100000
    /tmp/review-bins/sat-bench-8c7d812 check-proof --timeout 60 "$f" "$f.drup"
    for round in 1 4; do
        f="$root/replay/native-$kind-r$round.cnf"
        uv run --no-project "$src/trace.py" formula \
            "$root/logs/trace-native-orig-${kind}1.180000" "$round" "$seed" "$assumption" > "$f"
        timeout 60 "$root/native-replay" "$f" "$f.drup" 1000
    done
done
```

Raw stdout/stderr and horizon process status files are in `/tmp/SweepUnits/logs/`. Each `solve` cell is independently model-checked against the original renamed CNF by the pinned `sat-bench`, with per-cell `$root/$arm-$copy.checked.jsonl`. Horizon records with `SAT` in the counter dump but without a checker verdict are not used as solve-outcome evidence.
