# Counting on development perfect matching

## Preregistration

Frozen main: `68f767f2306a43bf8a29a42edc8a11abb8f8c757`. No held-out data or solver changes. First obtain independently checked PB refutations of the two historical grouped wins, `116bae11` and `50d081a4`, chaining the PB proof to the original clauses. If a compatible verifier cannot be brought up, certify an actual matching/counting obstruction directly from those original clauses instead. Neither path counts as project-verified UNSAT without canonical `sat-bench check-proof` on an original-CNF DRAT proof. Give a bounded DRAT-only attempt separately.

The discriminating comparison is fixed: the exact same pinned RoundingSat and solver seed on CNF, one literal-order-preserving clausal OPB inequality per clause, and greedily grouped OPB using the previous detector. Compare outcomes, conflicts and propagations (report timeout work when available), not just wall time. Use the two original wins and five independently seeded variable-renamed copies of **each** (variable IDs only, clause and literal positions unchanged, no sign flips), plus both remaining `dev-hard` perfect-matching members, `c879ee8f` and `e8c79a0e`. Those two were outside the initial five. Prove/check any grouped UNSAT result used as evidence; separately label unchecked results. A grouping-specific benefit requires grouped solves with a material conflict/propagation advantage or matching clausal controls hitting cap; simple CNF versus OPB parser/representation gains do not establish grouping. An effect confined to unrenamed historical cases fails stability; no new-instance win fails transfer.

Use 20 s wall per PB solve, then bounded 60 s per named original for canonical DRAT, with 30 s per checker and one unlocked solver at a time. The fixed paired matrix is the stop rule, apart from setup failure after 5 minutes (try an equivalent direct certificate rather than filling unrun cells), proof/checker caps, or a global 30-minute stop. Old 120 s timeouts are historical references only. Explicitly distinguish timeout, checker failure, solver failure, and not run.

## Setup and exact reproduction

Ryzen 9 9950X; Python 3.12.12 via uv 0.13.7; RoundingSat without SoPlex,
GNU C++ 16.2.1, CMake 3.29.6, Release. The SAT path in this pin exposes
no random-seed option and uses its deterministic default. Variable renaming
uses Python `random.Random(seed).shuffle` for seeds `6101`–`6105`. No clause
or signed-literal position changes in either clausal control. The grouped arm
uses the historical `scripts/hard-structure.py` unchanged.

```sh
# From the research checkout. Input paths point to frozen main's dev pool.
B=/tmp/count-evidence
D=/dev/shm/count-evidence
MAIN=../sat_solver
mkdir -p "$B" "$D"
for h in 116bae11 50d081a4 c879ee8f e8c79a0e; do
    xz -dc "$MAIN"/benchmarks/gbd/pool-v2/dev/"$h"*.cnf.xz > "$B/$h.cnf"
done
git clone --no-checkout https://gitlab.com/MIAOresearch/software/roundingsat "$B/roundingsat"
git -C "$B/roundingsat" checkout --detach d4edbf7908a9bb951fd181940919e0f3ac7ab1ee
curl -fsSL https://archives.boost.io/release/1.87.0/source/boost_1_87_0.tar.bz2 -o "$B/boost.tar.bz2"
echo "af57be25cb4c4f4b413ed692fe378affb4352ea50fbe294a11ef548f4d527d89  $B/boost.tar.bz2" | sha256sum -c -
tar xjf "$B/boost.tar.bz2" -C "$D" boost_1_87_0/boost
uvx --from cmake==3.29.6 cmake -S "$B/roundingsat" -B "$D/build" \
    -DCMAKE_BUILD_TYPE=Release -Dsoplex=OFF -DBoost_NO_BOOST_CMAKE=ON \
    -DBOOST_ROOT="$D/boost_1_87_0"
uvx --from cmake==3.29.6 cmake --build "$D/build" -j4
cp "$D/build/roundingsat" "$B/roundingsat-bin"
git clone --no-checkout https://gitlab.com/MIAOresearch/software/VeriPB.git "$B/veripb"
git -C "$B/veripb" checkout --detach f50be28430c8d141cbdbaa7f6dfae316d150f8e4
cargo build --release --locked -j4 --manifest-path "$B/veripb/Cargo.toml" \
    --target-dir "$B/veripb-build"
V="$B/veripb-build/release/veripb"
R="$B/roundingsat-bin"
BENCH=/tmp/sat-hour-c87b8cb/bench
TRIM="$MAIN/tools/bin/drat-trim"
sha256sum "$R" "$V" "$BENCH" "$TRIM"

C=docs/experiments/2026-11-24-count-certificate.py
M=docs/experiments/2026-11-24-count-matrix.py
for h in 116bae11 50d081a4 c879ee8f e8c79a0e; do
    timeout 60 uv run "$C" drat "$B/$h.cnf" "$D/$h.drat"
    "$BENCH" check-proof --timeout 30 --drat-trim "$TRIM" "$B/$h.cnf" "$D/$h.drat"
    timeout 60 uv run "$C" pbp "$B/$h.cnf" "$D/$h.direct.pbp"
    timeout 30 "$V" --stats --cnf "$B/$h.cnf" "$D/$h.direct.pbp"
done

# Current script runs corrected proof replays as part of the matrix.
/usr/bin/time -f 'matrix %e %U %S' -o "$D/matrix.time" \
    uv run "$M" "$B" "$D/matrix" "$R" "$V" > "$D/matrix.log"
# For an already generated matrix produced with the older proof header:
uv run "$M" "$B" "$D/matrix" "$R" "$V" --proof-only "$D/matrix.log" > "$D/replay.log"
```

| Binary | SHA-256 |
|---|---|
| RoundingSat | `3c2e7c37dc7a49256489b2d6cfdd00e58ad0ed102f7033872f78ba16f571714c` |
| VeriPB | `2bf1a897b1adca867df0585624a511f3a2ce6c259ded0066b2702ed661e650de` |
| frozen `sat-bench` (`bench`) | `ddb49086a98736bf922f4b26dcebdc08d89b9da45eb7e0e97d26c2c9a143c354` |
| `drat-trim` | `b85e025e00784cce12619c02c003191ec0586c782fca9c302e2fe50fb9cd2ac4` |

The first Boost download timed out after 55 s; `curl -C - --max-time 75`
resumed it in 2.86 s. `/tmp` hit a user quota on full Boost extraction, so
the checked headers and build intermediates went to `/dev/shm`; the binary
was copied back to exec-enabled `/tmp`. Timed RoundingSat clone, configure
and build took 4.28, 0.77 and 12.01 s wall respectively; VeriPB clone and
build took 3.55 and 47.71 s wall. Neither historical RoundingSat nor VeriPB
was found in the checked install/cache locations.

## What the original clauses prove

These four inputs are sparse pigeonhole formulas: `m+1` nonempty, disjoint
positive row clauses on edge variables and all negative binary exclusions
between present edges sharing one of `m` columns. This was checked from the
concrete CNF, not inferred from the GBD family label. E.g. `116bae11` is
18 pigeons into 17 holes; its declared variable count is 306, not GBD's
305. Likewise `c879ee8f` has declared count 380, not GBD's 378. Counts for
the four formulas are below.

The translation verifier independently reads each CNF and concrete OPB,
rejects unexpected syntax, variable bounds, repeated literals or malformed
counts, and expands each negative AMO of width ≥3 to all its pair exclusions.
It then requires exact equality of the resulting clause multiset with the
original; a clausal inequality must have precisely its literal signs and
degree converted. This proves Boolean equivalence since `sum x_i <= 1` is
equivalent to all pair exclusions. Changing the first grouped RHS from
`-1` to `-2` on `116bae11` was rejected; deleting `-1 -18 0` from the
original and adjusting its clause count was rejected by both the translation
checker (extra OPB pair) and the independent sparse-PHP extractor (missing
hole exclusion). These are checks of the actual inputs to the solvers.

The original-CNF PB proof does not depend on the converter or RoundingSat.
For a size-`k` hole AMO, multiply its inequality in negative literals by
`k-1`, add the `k` pair exclusions with a new edge, and divide by `k`,
rounding the degree up. This gives the size-`k+1` AMO. Summing the completed
AMOs and the row clauses cancels every present edge and gives `0 >= 1`.
VeriPB checks this against the original **CNF directly**. The independent
DRAT stream uses extended resolution: add fresh false variables for absent
edges; reduce from `m+1` into `m` to `m` into `m-1` with an extension
`y_ij = x_ij OR (x_i,m AND x_removed,j)`. RUP rederives the row and column
clauses; in the column proof, branch on the removed pigeon's use of `j`.
Repeating gives two pigeons into one hole and RUP yields the empty clause.
`sat-bench check-proof` checked each stream against the original CNF with
strict canonical parsing; canonical SHA-256 equaled raw CNF SHA-256 in all
four cases. This is original-CNF **DRAT verified under project policy**,
not a claim that RoundingSat emitted DRAT or that PB proof suffices for that
policy.

| Input | Pigeons / holes | Present edges / pair exclusions | Original PB steps / bytes | VeriPB check s | Original DRAT steps / bytes | Canonical checker wall s |
|---|---:|---:|---:|---:|---:|---:|
| `116bae11` | 18 / 17 | 153 / 657 | 120 / 7,915 | 0.000526 | 26,826 / 420,131 | 0.208 |
| `50d081a4` | 19 / 18 | 171 / 775 | 136 / 9,146 | 0.000354 | 33,288 / 530,276 | 0.287 |
| `c879ee8f` | 20 / 19 | 190 / 901 | 153 / 10,496 | 0.000498 | 40,850 / 657,104 | 0.417 |
| `e8c79a0e` | 21 / 20 | 210 / 1,030 | 171 / 11,918 | 0.000448 | 49,630 / 806,756 | 0.536 |

Direct PB generation is 0.02 s wall per case (`/usr/bin/time`, including
uv startup); DRAT generation was 0.02–0.03 s. These constructive proof
times are not RoundingSat search measurements. The extractor reads the
original row/column numbering and then checks all required clauses; it is
not a general detector for arbitrary encodings or variable names.

## Paired outcomes and proof replays

All 42 preregistered solve cells ran. Both clausal arms timed out on all
14 inputs at 20 s, exiting after SIGTERM with complete `UNKNOWN` statistics
and exit 2. Grouped OPB returned UNSAT on 14/14: 2/2 historical originals,
10/10 renamed copies, 2/2 new dev-hard originals. For all four originals
and all ten copies, the scanner recovered the same number of AMOs under
renaming and replaced **every** negative binary; the grouped inputs have
only the pigeon row clauses and hole capacities. The clausal OPB control
preserves the same signs, literal positions and clause order as its CNF.
Historical 120 s Kissat and RoundingSat CNF timeouts for the two named wins
are references, not paired control observations.

Values below are `conflicts / propagations`. For the controls they are
work completed before timeout, not work to refutation; for the grouped arm
they are work to refutation before proof logging. Per pair, the clausal
OPB controls already spent at least 59,438× the conflicts and 87,103× the
propagations of the grouped solves without refuting. With the same engine
and OPB parser, changing file format alone did not explain the effect.

| Input | Original/renamed CNF (timeout) | Clausal OPB (timeout) | Grouped OPB (checked PB UNSAT) | Grouped solver wall ms |
|---|---:|---:|---:|---:|
| `116bae11` | 1,017,610 / 24,214,030 | 951,016 / 22,457,963 | 16 / 170 | 3.40 |
| `50d081a4` | 924,270 / 21,995,301 | 952,588 / 22,811,342 | 13 / 190 | 3.39 |
| `c879ee8f` | 946,433 / 22,687,864 | 928,690 / 22,256,982 | 12 / 220 | 3.33 |
| `e8c79a0e` | 939,485 / 22,680,223 | 914,406 / 22,037,069 | 13 / 253 | 3.41 |
| `116bae11-r6101` | 969,995 / 23,048,963 | 945,298 / 22,388,312 | 10 / 133 | 1.20 |
| `50d081a4-r6101` | 975,635 / 24,331,585 | 1,012,561 / 25,484,297 | 6 / 140 | 3.34 |
| `116bae11-r6102` | 999,712 / 23,625,077 | 1,000,140 / 23,634,909 | 8 / 123 | 3.42 |
| `50d081a4-r6102` | 1,002,558 / 23,522,289 | 996,025 / 23,332,739 | 10 / 110 | 3.42 |
| `116bae11-r6103` | 934,878 / 22,342,920 | 899,115 / 21,483,416 | 9 / 92 | 3.38 |
| `50d081a4-r6103` | 940,788 / 22,357,242 | 890,593 / 21,135,999 | 9 / 171 | 3.45 |
| `116bae11-r6104` | 917,113 / 21,668,607 | 953,486 / 22,448,544 | 8 / 95 | 3.35 |
| `50d081a4-r6104` | 909,117 / 21,549,178 | 954,177 / 22,644,797 | 10 / 139 | 3.40 |
| `116bae11-r6105` | 816,064 / 18,852,642 | 920,345 / 21,404,896 | 13 / 191 | 3.40 |
| `50d081a4-r6105` | 997,760 / 24,576,069 | 1,005,680 / 24,812,409 | 13 / 145 | 3.43 |

The first proof replays all failed before search, not on proof checking:
the historical header is accepted without logging, but the pinned logger
requires `#equal= 0 intsize= 32` metadata. The replay added only those
fields; all grouped coefficient/RHS rows and their order were unchanged.
It independently checked equivalence of the exact proof input to its
original/renamed CNF. Each replay solved with the same conflicts and
propagations as the nonlogging run; VeriPB verified 14/14 as UNSAT, with
311–757 proof bytes (728 and 657 bytes for the two named originals).
These RoundingSat traces are PB evidence, not DRAT. The separate
constructive route supplies project-policy DRAT verification for the four
unrenamed originals and, in the follow-up below, the ten renamed inputs.

The serial matrix took 560.31 s wall, 533.43 s user and 25.70 s system.
Grouped solve process time was 1.20–3.45 ms wall (45.32 ms total);
conversion to both OPB formats took 1.83–3.48 ms per input and checking
both translations took 2.41–4.59 ms. Do not treat millisecond differences
as solver-only speed differences. The corrected proof-replay pass took
0.08 s wall including conversion rechecks; summed logged-solver and
VeriPB process wall were 20.51 ms and 16.31 ms, respectively. From first
tool discovery to evidence capture was about 14 minutes. Raw matrix and
replay records, including the failed proof-header attempts, are in
`2026-11-24-count-matrix.jsonl`; the raw original proof checks are in
`2026-11-24-count-original-checks.jsonl`. The two named RoundingSat proofs
are retained as `2026-11-24-count-{116bae11,50d081a4}.pbp` and can be
checked with `veripb "$D/matrix/$h-proof-input.opb" <retained-proof>`.

## Decision and limits

Grouping passed stability on all ten variable renamings and transferred
to both new size points. The results support cutting planes over recovered
hole capacities on these sparse pigeonhole formulas. Changing from CNF to
clausal OPB did not solve them. This is not a family-wide estimate: all
four distinct instances are the same `randomG` density-0.5 lineage,
the stability copies are not independent graph instances, and renaming did
not change clause order or polarity. The historical greedy grouping also
changes constraint insertion order; the experiment does not separately
estimate that effect. No timing claim for a native solver, general
recognizer, incremental solving or generic PB-to-DRAT conversion follows.
The constructive DRAT route exploits this particular counting obstruction,
not arbitrary RoundingSat traces. No production default was changed.

## Follow-up: canonical DRAT for the renamed inputs

The bijection for each copy was reconstructed from the exact recorded seed
and declared variable count. In each constructive original DRAT stream,
map the original-domain signed literals through that bijection and leave
all IDs above the original header unchanged. The mapping preserves clause
and literal order, including the RAT pivot. Before checking, the runner
matches the original CNF and DRAT digests to the original receipts, the
renamed CNF digest to the matrix receipt, and every mapped original clause
to the actual renamed CNF in order. It does not reconstruct an input for
the checker or use RoundingSat proof output.

```sh
# Reuse the exact existing matrix CNFs and original constructive DRATs.
B=/tmp/count-evidence
D=/dev/shm/count-evidence
E=docs/experiments/2026-11-24-count
uv run "$E-rename-drat.py" "$B" "$D" "$D/matrix" "$D/renamed-drat" \
    /tmp/sat-hour-c87b8cb/bench ../sat_solver/tools/bin/drat-trim \
    > "$D/renamed-drat-checks.jsonl"
cp "$D/renamed-drat-checks.jsonl" "$E-renamed-drat-checks.jsonl"
```

This invokes one independent canonical `sat-bench check-proof --timeout 30`
on each actual renamed CNF, with strict parsing and canonical digest equal
to the recorded raw CNF digest. All **10/10 verified** (exit 0), so all
14 matrix CNFs now have constructive DRAT verified under project policy.
Checker wall time was 0.219–0.324 s per copy; no solver or timing cells
were rerun. `2026-11-24-count-renamed-drat-checks.jsonl` stores the ten
individual check receipts and input/proof digests. These are independently
checked renamings of the constructive refutations, not DRAT generated by
RoundingSat.
