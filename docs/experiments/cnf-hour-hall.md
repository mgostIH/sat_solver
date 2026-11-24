# CNF hour: bounded Hall certificates

## Preregistration (before any timed solve)

**Hypothesis.** Direct assignment CNFs expose whole at-least-one (ALO) rows and explicit binary capacity exclusions. Recovering that evidence without variable, clause, or literal numbering assumptions can bypass CDCL on deficient graphs; sparse extended resolution may keep the checker practical on chessboards. If a matching yields a complete model, require it to satisfy every original clause. No core/default change.

**Freeze.** Study base `103d5a0`; linked [`lukehutch/SAT-benchmarks`](https://github.com/lukehutch/SAT-benchmarks/tree/b295c5ebddbc691788fdc356c44f7175599c6e0a) commit `b295c5ebddbc691788fdc356c44f7175599c6e0a`. Actual host `/dev/shm/cnf-hour/bin/sat-solver`, SHA-256 `b0ddf49250e990e00882bd1b1cf1e08924a92e9e4b3cf01b4c568f8c35d459fa`. Use exact decoded `cnf-orig` files and the four `dev-hard.tsv` perfect-matching cases. Ryzen 9 9950X, one solver worker per invocation. Keep inputs and proofs in scratch; retain compact receipts.

| Set | Exact sources and copies |
|---|---|
| Aloul PHP | `aloul-dac02-bench/cnf-orig/{hole7,hole10,hole12}.cnf.xz`, plus five copies of each |
| Domino exact cover | `dense-solver-synthetic-chessboard/cnf-orig/chessboard{12,16,32}.cnf.xz`, plus five copies of each |
| Sparse perfect matching | Dev-hard `116bae11`, `50d081a4`, `c879ee8f`, `e8c79a0e`, plus five copies of each; same randomG lineage, not four independent families |
| Positive-model fixtures | Generated native DIMACS `balanced-sparse` (8 cyclic rows of width 2; pair AMO on both endpoints) and `balanced-domino` (8x8 intact grid, exact one per tile), plus five copies of each |
| Mixed controls | Aloul `fpga10_8_sat`, `fpga13_12_sat`, `chnl11_20`, `Urq8_5`; generated dev `coloring-v120-e500-c4-s1`, `ksat-n250-s1`, `planted-n2000-s1`, `tseitin-sat-v120`, `tseitin-unsat-v100`; originals |

**Copies.** Pinned `sat-scramble INPUT seed=N flip=0`, seeds 8531–8535; the command permutes clauses and literal positions as well as variable IDs. Treat originals separately and do not count copies as independent inputs. An additional hand fixture checks the all-negative image, not part of the timing cohort.

**Arms.** `sat-solver {input} {proof}` versus `uv run scripts/cnf-hall.py --host /dev/shm/cnf-hour/bin/sat-solver {input} {proof}`. Five-second solve cap both arms; 20-second original-CNF proof-check cap. Run baseline by queue (`--jobs 13`) and checked candidate independently; benchmark wall is exploratory, not a lockstep wall-speed claim. If necessary repeat a balanced subset serially for proof-charged wall. Record solver elapsed, checker elapsed, their sum, bytes, status, scan/pivot stats and miss costs (plus launch/fallback overhead); timeouts get 10 s PAR-2, and do not count unchecked UNSAT as a solve. An explicit `--scan` is diagnostic only. No proof destination means the prepass does not report UNSAT; it execs the unchanged host.

**Gates and stop.** Require original-CNF proof/model success on all six variants of at least one Aloul hole case and one independent chessboard size, all six variants of the two prior sparse named positives (`116bae11`, `50d081a4`), and both balanced fixtures. Retain cap/miss/incorrect-check results including chessboard32, not just solved cells. Mixed controls must have no wrong checked outcomes; a bounded cap may yield a valid unmodified host result, not a claimed prepass solve. Material gain is more checked results at cap or clearly lower proof-charged wall on meaningful targets, without a general solver/default claim. Stop on the fixed checked panel or the campaign deadline. Candidate effort limits target ≤8 MiB input, ≤250k clauses, deterministic graph/pivot budgets, ≤500k proof steps and ≤16 MiB proof; exceeding a cap is a miss. Proof files must not be installed if a cap interrupts emission.

**Serial follow-up registration.** After the queued panel, repeat both
proof-enabled arms once at one worker on originals `hole7`, `hole12`,
`116bae11`, `chessboard12`, `chessboard16`, `chessboard32`, on seed-8531
copies of `hole12` and `chessboard16`, and on `chnl11_20`. Separately
repeat `fpga10_8_sat`, `coloring-v120-e500-c4-s1`, `ksat-n250-s1`,
`planted-n2000-s1`, and `tseitin-sat-v120` five times each at one worker to
estimate launch-and-miss overhead. Same 5 s solve and 20 s proof-check
limits; no caps or candidate policy changes. These short runs are not
claimed idle-machine timings. The queue executed the two arms in one
invocation, but checked each answer independently.

## Detector and proof

The measured eager wrapper runs as
`uv run "$D/frozen/cnf-hall.py" --host /path/to/sat-solver INPUT [PROOF]`.
`PROOF` must be a fresh path. This proof-producing mode is intended for
`sat-bench run --proof-check`, not as an in-process proof validator.
`--scan INPUT` returns JSON counts/diagnostics without a solver verdict.
Without a proof destination a deficient graph still goes to the host.
No scripts are installed in the normal solver path.

The prepass first searches the positive and negative choice polarities,
then a mixed orientation inferred from long clauses and opposite binary
occurrences. The latter is a heuristic, not arbitrary polarity recovery.
In each orientation, candidate ALOs are whole original clauses. If ALOs
share an edge, a bipartite incidence component with at most two
occurrences per edge can serve as exact cover: each side is a separate
assignment problem on the opposite side's explicit AMOs. Reject parallel
cells. For disjoint rows, partition the cross-row conflict graph into
components; only an actual clique with distinct row owners can become a
single capacity. Split other components into private capacities, which
is a weakening. The graph is not a claim of CNF equivalence.

Augment a maximum matching, then take the alternating closure of an
unmatched row: every reachable hole is matched to another reachable row,
so the set has exactly one more demand than capacity. Immediately before
proof emission, check whole original ALOs, unique edge ownership,
deficiency, and **every** exact original binary exclusion needed by
this witness. With a complete matching, try the resulting total
assignment and return SAT only if it satisfies every original clause.
Extra constraints and imperfect recognition can therefore cause misses,
not false verdicts. This deliberately does not decode auxiliary AMOs,
arbitrary overlapping ALOs or nonbipartite exact covers.

The older constructive proof assumed a rectangular numbered matrix and
materialized false missing cells. Here the original witness is sparse.
For a matched pivot row and column, write $a=x_{ij}$, $b=x_{ih}$ and
$c=x_{rj}$. A surviving cell is $y=a\lor(b\land c)$. If $b$ or $c$
is missing, reuse $a$ or omit the cell. Otherwise introduce a fresh
variable (above every declared original ID), with extension RAT clauses
and the pivot literal first; when $a$ is absent this is just $b\land c$.
For two surviving cells whose exclusion changed, add
$\lnot y_i\lor\lnot y_k\lor c$ by RUP: when $c$ is false both true
choices must be their own old column choices. Then add the binary by
RUP: when $c$ is true the old column exclusions with $c$ and the new
definitions force true expanded choices to compete for the removed
column; a true unchanged choice already conflicts with $c$. Falsifying
an affected new ALO forces its row to use the removed column and rules
out all other choices of the removed row. The two removed-column
choices conflict, making the new ALO RUP (including an empty ALO at
termination). Retain old clauses, including aliases; do not delete or
recycle extension variables. The other matching edges survive, so
repeat at low-degree matched pivots until the contradiction.

Hard limits: 8 MiB input, 200,000 declared variables, 250,000 clauses,
4,096 candidate ALOs or 8,192 ALO incidences per lane, independent
2,000,000-unit scan/pivot budget counters, and 500,000 DRAT additions
or 16 MiB emitted. Stage the proof next to the requested destination,
close before publishing, and remove staged prefixes on failure or
SIGTERM; the harness owns scratch cleanup on hard kill. On misses the
wrapper `exec`s the same host on the original path and clean proof
target. The outer solver timeout includes launch, prepass and fallback;
fallback does not receive a new time budget.

## Results

Full panel, 13 workers: **host 33/81 checked, Hall+host 73/81 checked**.
Both verified 18 SAT models; checked UNSAT rose from 15 to 55. There
were no invalid proofs/models or status disagreements among checked
panel results. Every gained cell was a host timeout. On target originals
the counts were 6/12 versus 11/12, and on **each** of the five seed
slices (12 target formulas per seed) 4/12 versus 11/12. Controls were
7/9 checked in both arms. No equivalent-copy count is an independent
lineage.

| Six variants per row unless noted | Host checked | Hall checked | Hall steps (range) | Hall raw solver s | Hall proof-charged s |
|---|---:|---:|---:|---:|---:|
| `hole7` | 6 | 6 | 1,008 | 0.027–0.031 | 0.053–0.059 |
| `hole10` | 1 | 6 | 3,685 | 0.029–0.035 | 0.062–0.071 |
| `hole12` | 1 | 6 | 7,228 | 0.033–0.037 | 0.082–0.088 |
| `chessboard12` | 6 | 6 | 14,658–18,095 | 0.037–0.047 | 0.136–0.181 |
| `chessboard16` | 0 | 6 | 56,082–92,141 | 0.067–0.092 | 1.36–3.30 |
| `chessboard32` | 0 | 0 | Cap on all six | Timeout | No certificate |
| `116bae11` | 0 | 6 | 10,891–12,535 | 0.033–0.036 | 0.103–0.114 |
| `50d081a4` | 0 | 6 | 14,182–15,613 | 0.035–0.039 | 0.129–0.146 |
| `c879ee8f` | 0 | 6 | 14,622–15,515 | 0.035–0.038 | 0.137–0.146 |
| `e8c79a0e` | 0 | 6 | 19,780–22,593 | 0.042–0.044 | 0.204–0.247 |
| Both balanced fixtures (12 cases) | 12 | 12 | SAT | 0.024–0.027 | 0.024–0.027 |
| Mixed controls (9 cases) | 7 | 7 | One Hall proof, eight misses | See receipts | See receipts |

Proof-charged is the solver subprocess wall time plus the checker
subprocess wall time; canonical file preparation and harness work are
outside these two counters. The queue invocation took 25.77 s elapsed.
Host versus Hall+host total solver worker wall was 244.58 versus 43.13 s,
checker wall was 4.71 versus 18.05 s, and solver user+sys was 243.71
versus 42.91 s. At a 5 s solver cap, raw PAR-2 was 5.981 versus 1.026 s;
charging the checker on verified solves gives 6.040 versus 1.249 s.
The 18 checked SATs alone averaged 23.45 versus 48.24 ms, respectively.
This is a deliberately enriched panel and not a general performance
estimate.

One-worker follow-up, milliseconds (`raw + checker = charged`).
`>5,000` is the host time cap, not time to a correct verdict.

| Input | Host | Hall+host |
|---|---:|---:|
| `hole7` | 2.47 + 24.41 = 26.89 | 27.81 + 24.48 = 52.30 |
| `hole12` | 729.30 + 888.73 = 1,618.03 | 34.09 + 48.77 = 82.85 |
| `hole12-s8531` | >5,000 | 41.80 + 49.86 = 91.66 |
| `116bae11` | >5,000 | 32.13 + 66.58 = 98.71 |
| `chessboard12` | 435.99 + 501.46 = 937.45 | 37.26 + 116.15 = 153.41 |
| `chessboard16` | >5,000 | 79.24 + 2,434.76 = 2,514.00 |
| `chessboard16-s8531` | >5,000 | 66.75 + 1,674.42 = 1,741.17 |
| `chessboard32` | >5,000 | >5,000 (343 ms prepass) |
| `chnl11_20` | 117.02 + 134.08 = 251.11 | 38.21 + 46.75 = 84.96 |

The `chnl11_20` control unexpectedly contained a 12×11 deficient
subgraph on 132 edges; its 5,236-step certificate passed. The other
eight controls fell back, including two paired timeouts. Across five
serial repetitions per listed SAT miss, all 50 answers were
original-model verified:

| Miss | Host median ms | Hall+host median ms | Paired median added ms | Scan median ms |
|---|---:|---:|---:|---:|
| `fpga10_8_sat` | 2.36 | 26.59 | 24.19 | 1.80 |
| `coloring-v120-e500-c4-s1` | 6.61 | 43.40 | 36.74 | 12.83 |
| `ksat-n250-s1` | 112.77 | 135.94 | 24.23 | 1.42 |
| `planted-n2000-s1` | 182.22 | 215.06 | 32.84 | 10.24 |
| `tseitin-sat-v120` | 1.26 | 22.28 | 21.01 | 1.72 |

The matching-model path is correct on the balanced tests but loses to
plain host launch on these easy cases. The extra ~20–37 ms on misses
also argues against enabling this Python wrapper by default.
`chessboard32` consistently detected 511 ALOs over 510 capacities (1,978
edges), but all six variants reached 500,001 attempted proof steps and
fell back. No proof prefix was published and no checked UNSAT is claimed.
The first manual probe's fallback lacked the intended 5 s inner guard;
the outer 150 s command timed out and its incomplete 1.67 GB host proof
was removed. This probe is not used in the comparison. For the 16×16
board the emitted proof was 0.92–1.52 MB; checker time, not recognition
or proof generation, dominates. For the previous `116bae11` original,
the sparse proof uses 10,891 additions versus the earlier dense 26,826
(line count, not a cross-study timing comparison).

## Correctness fixtures and reproducibility

The frozen `cnf-hall-fixtures.py` generates the balanced panel and proof or
model edge cases. Canonical DRAT checks passed for unit rows, a strict
Hall subset even with equal global dimensions, all-negative and mixed
polarity, duplicate/tautological noise, a parallel-cell component next
to a valid deficit, and split/multiple clauses per physical line. A
forced 5×4 sparse-pivot proof passed independently (`forced-sparse.drat`
SHA-256 `facec4d5d215206473dd108e13ef21cc18c1328ce35b9992dd5e7350cc4dd9da`);
it exercises both extension forms, omitted and reused cells and retained
capacities. The missing-AMO-pair, overlapping-demand, and balanced graph
with incompatible extra constraints all fell back to verified SAT.
The raw empty-clause proof cell was **inconclusive**: pinned `drat-trim`
printed `s VERIFIED` but exited 1 on trivial UNSAT. The independent
`sat-bench` no-proof input-empty shortcut confirmed that formula with
fallback, and the inconclusive proof-producing cell remains in the raw
receipts. No arbitrary checker exit is relabelled as verified.

Forced zero and six proof steps, and a two-byte cap, all fell back to
host proofs independently checked on the same CNF. Stale, dangling
symlink and input-alias destinations were rejected without modifying
them. SIGTERM after staging began exited 143, with no final or staged
file. Diagnostic scans declined strict syntax with leading zeros and
an 8 MiB + 1 byte input. The adversarial static review identified
parallel cells, stale output and cancellation cleanup; the reviewer
rechecked all three fixes before closeout.

The [source manifest](cnf-hour-hall-sources.tsv) records exact URLs,
archive hashes and decoded hashes. The [compact measured receipts](cnf-hour-hall-receipts.tsv)
preserve all 244 `sat-bench` cells, including timeout and inconclusive
statuses, per-input SHA-256 and original checker verdict. `mode=0`
means the host ran, `1` means a checked model candidate, `2` means a
complete proof candidate (its verification is a separate column).
The initial extra-constraint fixture admitted a different valid model;
the `extra-fixture` row records the strengthened fixture used to force
fallback. Raw JSONL, guard logs and generated artifacts were under
`/dev/shm/cnf-hour/scratch/hall` rather than retained in the repo.

Use [the eager source archive](cnf-hour-hall-eager.tar.xz), not the
current implementation in `scripts/`. Archive SHA-256:
`8013a9f0e97190bf681ef74fb488808784af840bb5d8aa3b83bf0f1bea709964`.
`uv` 0.13.7, Python 3.12.12. Pinned file SHA-256:

| File | SHA-256 |
|---|---|
| `sat-bench` | `04c42e3fe7cf237b56d342881a03abe69f0a65b01421776418255ae73a46fefc` |
| `sat-scramble` | `1d99c9a30385e326af2dd15660b7eb6dbe6ecca3b0b29c2732267e364075452c` |
| `drat-trim` | `b85e025e00784cce12619c02c003191ec0586c782fca9c302e2fe50fb9cd2ac4` |
| Archive member `cnf-hall.py` | `ea4cadcfa82b05b4bd1b6b517c722235bed3793753b60954b01220a8f20bb336` |
| Archive member `cnf-hall-fixtures.py` | `ab39ca5025795b8fbf996166b069da0b11bfc1008991ff1c54b4dcaec5cbff48` |

Decode the real targets from the source manifest into `$D/src` and copy
the nine original controls into `$D/controls`. Keep these original input
paths when scrambling: `sat-scramble` includes its input path in the
copy's comment. From the study checkout:

```bash
B=/dev/shm/cnf-hour/bin
D=/dev/shm/cnf-hour/scratch/hall
export TMPDIR="$D/tmp" SAT_QUEUE=/dev/shm/cnf-hour/queue
mkdir -p "$TMPDIR" "$D/panel" "$D/controls" "$D/frozen"
tar -xJf docs/experiments/cnf-hour-hall-eager.tar.xz -C "$D/frozen"
(
    cd "$D/frozen"
    sha256sum -c <<'SHA'
ea4cadcfa82b05b4bd1b6b517c722235bed3793753b60954b01220a8f20bb336  cnf-hall.py
ab39ca5025795b8fbf996166b069da0b11bfc1008991ff1c54b4dcaec5cbff48  cnf-hall-fixtures.py
SHA
)
uv run "$D/frozen/cnf-hall-fixtures.py" "$D/fixtures"
for name in hole7 hole10 hole12 chessboard12 chessboard16 chessboard32 \
            116bae11 50d081a4 c879ee8f e8c79a0e balanced-sparse balanced-domino; do
    in="$D/src/$name.cnf"
    if [[ $name == balanced-* ]]; then in="$D/fixtures/$name.cnf"; fi
    cp "$in" "$D/panel/$name.cnf"
    for seed in 8531 8532 8533 8534 8535; do
        "$B/sat-scramble" "$in" "seed=$seed" flip=0 > "$D/panel/$name-s$seed.cnf"
    done
done
opts=(--solver "host=$B/sat-solver {input} {proof}"
      --solver "hall=$(command -v uv) run $D/frozen/cnf-hall.py --host $B/sat-solver {input} {proof}"
      --timeout 5 --proof-check --proof-timeout 20 --drat-trim "$B/drat-trim"
      --cache-dir "$D/cache")
for s in mode rows holes edges pivots steps bytes seconds proof_seconds steps_attempted; do
    opts+=(--stat "hall-$s")
done
scripts/queue.sh add 2 cnf-hall-panel "$B/sat-bench" run "${opts[@]}" \
    --instances "$D/panel" "$D/controls" --jobs 13 \
    --out "$D/panel.jsonl" --tag cnf-hour-hall
scripts/queue.sh run
"$B/sat-bench" run "${opts[@]}" --jobs 1 \
    --instances "$D/panel"/{hole7,hole12,hole12-s8531,116bae11,chessboard12,chessboard16,chessboard16-s8531,chessboard32}.cnf \
    "$D/controls/chnl11_20.cnf" --out "$D/serial.jsonl" --tag cnf-hour-hall-serial
"$B/sat-bench" run "${opts[@]}" --jobs 1 --repeat 5 \
    --instances "$D/controls"/{fpga10_8_sat,coloring-v120-e500-c4-s1,ksat-n250-s1,planted-n2000-s1,tseitin-sat-v120}.cnf \
    --out "$D/misses.jsonl" --tag cnf-hour-hall-misses
"$B/sat-bench" check-proof --timeout 20 --drat-trim "$B/drat-trim" \
    "$D/fixtures/forced-sparse.cnf" "$D/fixtures/forced-sparse.drat"
```

**Decision:** keep the opt-in proof-producing lane for directly encoded
assignment/counting instances where the unchanged host is hard. The
preregistered gate passed on all Aloul hole cases, both smaller linked
domino sizes, and all four development sparse cases. Do not ship this
as a default, claim general matching recognition or count the 32×32
case as solved.
