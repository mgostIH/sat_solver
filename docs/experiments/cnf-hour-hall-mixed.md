# Frozen Hall prepass: mixed deployment screen

## Preregistration (before mixed runs)

**Question.** Does the unchanged opt-in Hall prepass buy a verified solve on a mixed workload beyond its hand-selected target series? Measure cold process overhead and charge certification separately; no changes or selection based on these results.

**Freeze.** `/dev/shm/cnf-hour/scratch/hall-mixed/bin/cnf-hall.py`, copied from the already checked wrapper, SHA-256 `ea4cadcfa82b05b4bd1b6b517c722235bed3793753b60954b01220a8f20bb336`. Host and exact twin `/dev/shm/cnf-hour/bin/sat-solver`, SHA-256 `b0ddf49250e990e00882bd1b1cf1e08924a92e9e4b3cf01b4c568f8c35d459fa`; `sat-bench` `04c42e3fe7cf237b56d342881a03abe69f0a65b01421776418255ae73a46fefc`, `drat-trim` `b85e025e00784cce12619c02c003191ec0586c782fca9c302e2fe50fb9cd2ac4`. Same Ryzen 9 9950X, one solver worker per invocation, global machine lock with 13 workers and temporary files under `/dev/shm`.

**Cohort.** All 42 linked originals at the pinned source commit `b295c5ebddbc691788fdc356c44f7175599c6e0a` plus both existing polarity-preserving orders `s2601` and `s2602` (variable/clause/literal order), fixed before this screen. Input identities and their exact three SHA-256s come from the status-free manifests linked in [panel provenance](cnf-hour-panel.md): discovery `7ce24add1798c380450993e114db643aa90fcf3376ba77db744b442812566413`; transfer `652d83b3885fc2a12466f3d0e679613466eb14efd6fc717ecc951172063a3129`. In addition to discovery/transfer totals and per-order counts, separate `d20–d22` (exact same linked domino lineage as the targeted run) and `t01–t04` (Aloul source-adjacent but FPGA, not hole PHP), the 22 remaining discovery cases, and `t05–t17` (source/problem-disjoint transfer). Do not count copies or the adjacent cases as new independent confirmations. No curator expectation is a solver check.

**Timing protocol.** Three arms: `host={host} {input} {proof}`, `twin` exactly the same command/binary, `hall=uv run {frozen_wrapper} --host {host} {input} {proof}`. The frozen wrapper deliberately cannot return structural UNSAT without a proof destination. Thus all arms generate proofs during the **3.0 s primary timing**, with no checker running in those timed jobs; no claim is made that these are proof-free speeds. Measure whole process including cold launch, CNF parse, prepass, model/proof emission and original-host fallback. The same wall allowance runs continuously across prepass and host. Each order is one queued timing job, 42×3 cells. Keep artifacts temporarily to allow independent replay. The existing proof-free panel data are context only, not substituted as a comparator.

**Proof/model protocol.** SAT is checked by timed `sat-bench` against the exact input. A timed UNSAT is an unchecked claim until standalone `sat-bench check-proof --timeout 20` succeeds on exactly the timed instance and proof; replay all successful UNSAT claims, including host/twin, using queued checker-only jobs. Check current input SHA-256 against the timed record, retain proof digest/bytes and distinct checker elapsed time, then remove large temporary proof directories. Timeouts never count as certified. Rejection, inconclusive checking, tool failure or missing artifact retains that explicit status, not a solve. Report raw verified PAR-2 (6 s penalty on unverified/timeout; successful solver wall only) and proof-charged verified PAR-2 (also add full separate checker CLI wall), plus checked SAT and UNSAT counts and optional claims-only figures clearly labelled. Report per-order distinct gains versus both baselines, verified wins over an exact twin pair on each input/order, and additional distinct original IDs where Hall verifies some order and neither baseline verifies any order. Separate candidate direct outcomes from unchanged host fallback, and do not infer gains from mere detection. On common checked misses, summarize cold candidate wall minus mean of the two host walls, internal prepass wall, and twin dispersion; do not treat cap-to-cap wall difference as free preprocessing. Report summed runner/checker worker costs separately from queued elapsed wall. Stop on complete fixed cohort or the campaign deadline; no repeated runs or changing the caps after opening results.

**Development-only prevalence census.** One original order from the 292-row `benchmarks/sets/dev-race.tsv` manifest SHA-256 `8534a39feed9b64e985c60b8ea5790d4d6ac890c1c9be450d97a2d4c6aad1b9a`, no held-out use. Run frozen `--scan` only, with 2 s/case and the identical parser size cap. Preserve all manifest dispositions. Before touching CNF contents, mark rows labelled `cryptography`, `cryptography-cbmc`, `alloy-vpn-models`, `bioinformatics`, and `unknown` as excluded/unexamined under the campaign's benign domain policy (17 rows); counts use the eligible 275 as denominator and do not impute excluded outcomes. Compare each read compressed stream to the manifest SHA-256; read at most 8 MiB + 1 decoded bytes for scanning, and distinguish size/work cap from no recognition. Do not infer checked decisions or performance from census witnesses; no proof generation or solver search on these cases. Record capped/failed cases and total machine time.

## Linked panel results

**Three extra distinct verified solves**, stable across all three
orders: `d21` (known adjacent domino lineage) and `t03`/`t04` (Aloul
switch-box formulas, source-adjacent but a different subcollection from
the targeted PHPs). The source/problem-disjoint transfer group had
**zero** gains or losses and no Hall proof/model hits. Each strict gain
was a direct original-CNF Hall certificate; no gain came from incidental
fallback search variation. Neither baseline solved any order of the
three gains within the cap. The baselines had no checked status/count
differences; the wrapper lost none of their verified cells.

Every one of the 90 timed UNSAT claims passed the independent canonical
check. The 378 timing cells had no invalid models, rejected/inconclusive
proofs, status disagreements, input parse warnings or unexpected
absences. The three variant hashes for every case matched the frozen
manifest and were checked again before replay. Each arm had 71
original-model-verified SAT cells; neither pipeline nor scope counted
expected status as evidence.

| 42 case-orders per row | Host checked SAT / UNSAT | Twin checked SAT / UNSAT | Hall checked SAT / UNSAT | Hall gains vs both |
|---|---:|---:|---:|---:|
| Original | 24 / 9 | 24 / 9 | 24 / 12 | 3 |
| Seed 2601 | 24 / 9 | 24 / 9 | 24 / 12 | 3 |
| Seed 2602 | 23 / 9 | 23 / 9 | 23 / 12 | 3 |
| All orders | 71 / 27 | 71 / 27 | 71 / 36 | 9 cells, 3 distinct IDs |

| Group | Distinct IDs | Checked distinct: host / twin / Hall | Raw verified PAR-2: host / twin / Hall (s) | Charged verified PAR-2: host / twin / Hall (s) |
|---|---:|---:|---:|---:|
| All | 42 | 33 / 33 / 36 | 1.478 / 1.478 / 1.123 | 1.745 / 1.745 / 1.429 |
| Discovery | 25 | 20 / 20 / 21 | 1.326 / 1.327 / 1.166 | 1.359 / 1.360 / 1.261 |
| Transfer | 17 | 13 / 13 / 15 | 1.700 / 1.700 / 1.059 | 2.312 / 2.310 / 1.675 |
| Domino adjacent | 3 | 1 / 1 / 2 | 4.139 / 4.138 / 2.039 | 4.294 / 4.293 / 2.712 |
| Aloul source-adjacent | 4 | 2 / 2 / 4 | 3.002 / 3.002 / 0.032 | 3.002 / 3.002 / 0.059 |
| Unrelated discovery | 22 | 19 / 19 / 19 | 0.943 / 0.944 / 1.047 | 0.959 / 0.960 / 1.063 |
| Disjoint transfer | 13 | 11 / 11 / 11 | 1.300 / 1.299 / 1.375 | 2.099 / 2.097 / 2.172 |

Distinct counts take the union of verified orders within each arm;
PAR-2 is on cells, not on that union. All 12 direct Hall results were
proofs (`d20`, `d21`, `t03`, `t04` in all orders). The other 114 cells
used the host. `d22` (chessboard32) reached 500,001 attempted additions
in all orders, took 357–373 ms before falling back, and timed out in all
arms. No certificate was published by that capped path.

| Strict gain | Recovered witness | Timed solver, logging (ms) | Separate checker CLI (ms) | Charged total (ms) |
|---|---:|---:|---:|---:|
| `d21` `chessboard16` | 127 rows / 126 holes | 68.59–87.97 | 1,338.16–2,524.17 | 1,406.75–2,612.14 |
| `t03` `fpga10_11_uns_rcr` | 11 / 10 | 29.53–35.95 | 42.73–46.66 | 72.26–81.86 |
| `t04` `fpga11_20_uns_rcr` | 12 / 11 | 38.42–40.98 | 59.05–65.25 | 99.16–106.23 |

Both FPGA files are native `aloul-fpga-sb-uns`, not the targeted
`aloul-dac02-bench/hole*` files. Their counting subgraphs appear
alongside extra clauses, but this is still source-adjacent evidence,
not transfer to the Hamiltonian/quasigroup/network/progression strata.
The 3 s cap applied to generation, not to proving plus checking; the
last table charges the actual checker CLI for successful proof cells.

### Cold misses and machine cost

The 95 misses checked by all three arms with the same status are
paired below. The cap-to-cap cells are not in this overhead sample.
The wrapper delta subtracts the mean of host and twin solver subprocess
wall; the baseline column is the absolute host/twin difference.
Median / nearest-rank p95 in milliseconds:

| Scope | Paired cells | Wrapper delta | Internal scan | Exact twin difference |
|---|---:|---:|---:|---:|
| All | 95 | 34.03 / 363.87 | 9.17 / 369.14 | 1.12 / 15.67 |
| Unrelated discovery | 57 | 59.15 / 481.70 | 37.44 / 508.11 | 1.55 / 15.67 |
| Aloul source-adjacent | 6 | 24.75 / 28.57 | 3.41 / 5.28 | 0.31 / 0.60 |
| Disjoint transfer | 32 | 30.78 / 261.78 | 8.11 / 228.80 | 0.92 / 29.96 |

The largest observed common-miss scan was 568.65 ms on `d07` (206,294
clauses, routing). Caps and interpreter launch are real costs of the
unchanged Python experiment; similar net outcomes off-family do not
mean negligible overhead.

| Arm | Timed solver worker wall (s) | Timed solver worker user+system (s) | Deferred checker CLI worker wall (s) |
|---|---:|---:|---:|
| Host | 102.23 | 101.70 | 33.67 |
| Exact twin | 102.30 | 101.73 | 33.61 |
| Hall + host | 84.55 | 84.08 | 38.52 |

The three timed machine-lock jobs occupied 9.40 + 8.95 + 9.78 =
**28.13 s elapsed**, 285.14 s user and 3.51 s system. The separate
checker-only jobs occupied 9.43 + 9.49 + 10.37 = **29.29 s elapsed**,
101.08 s user and 4.65 s system. These totals exclude queue wait;
direct checker CLI wall includes canonicalization and verification,
unlike a bare checker subprocess counter. This is an exploratory
concurrent deployment screen, not an idle single-core timing claim.

## Development prevalence, one original order

Of 275 eligible cases, **3 witnesses and 1 model candidate** (4/275,
1.45%) were recognized. The witnesses were two mutilated-chessboard
cases (97×96 and 71×70) and one FPGA-routing case (10×9). The single
model candidate came from subgraph isomorphism (23 demands, 25
capacities). This is diagnostic recognition only—no independent model
or proof was run and none adds a verified solve. The other 271 were
157 no-match, 52 no-binaries, and 62 input-cap; there were no timeouts
or archive/errors among eligible cases. All 17 domain exclusions remain
explicit in the 292-row census: seven bioinformatics, five unknown,
two cryptography, two cryptography-cbmc and one VPN-labelled model.
The census used 2.06 s queued elapsed (21.04 s user, 2.05 s system),
23.35 s summed worker wall including materialization, and 20.35 s
summed cold scanner wall. Scanner median was 35.04 ms.

## Reproduction and decision

The [378-cell linked timing and replay receipt](cnf-hour-hall-mixed-receipts.tsv)
keeps each timed disposition separately from canonical proof verdict,
source/proof digests and both checker timings. The [292-row census](cnf-hour-hall-mixed-dev.tsv)
keeps excluded and capped cases. Full original JSONL and the exact
replay and census helpers were kept under `/dev/shm/cnf-hour/scratch/hall-mixed`.
Extract the wrapper from the [eager source archive](cnf-hour-hall-eager.tar.xz)
instead of the current `scripts/` source. Timing rows recorded checkout HEAD
`ee72268b4598a732af3c3c17f4d9c059b7f8a09a`; only the pinned binaries
and scratch copy were used for the arms. The `/dev/shm/cnf-hour/panel`
input directories can be materialized as in [the panel note](cnf-hour-panel.md).

```bash
D=/dev/shm/cnf-hour/scratch/hall-mixed
P=/dev/shm/cnf-hour/panel
B=/dev/shm/cnf-hour/bin
export TMPDIR="$D/tmp" SAT_QUEUE=/dev/shm/cnf-hour/queue
mkdir -p "$D/bin" "$TMPDIR"
tar -xJf docs/experiments/cnf-hour-hall-eager.tar.xz -C "$D/bin"
printf '%s  %s\n' \
    ea4cadcfa82b05b4bd1b6b517c722235bed3793753b60954b01220a8f20bb336 \
    "$D/bin/cnf-hall.py" | sha256sum -c -
opts=(--solver "host=$B/sat-solver {input} {proof}"
      --solver "twin=$B/sat-solver {input} {proof}"
      --solver "hall=$(command -v uv) run $D/bin/cnf-hall.py --host $B/sat-solver {input} {proof}"
      --timeout 3 --keep-proofs --jobs 13 --cache-dir "$D/cache")
for field in mode seconds rows holes edges steps bytes pivots proof_seconds steps_attempted; do
    opts+=(--stat "hall-$field")
done
for order in orig s2601 s2602; do
    scripts/queue.sh add 2 "hall-mixed-$order" env TMPDIR="$D/tmp" \
        /usr/bin/time -f '%e %U %S' -o "$D/$order.time" \
        "$B/sat-bench" run "${opts[@]}" --instances "$P/discovery/$order" "$P/transfer/$order" \
        --out "$D/$order.jsonl" --tag "hall-mixed-$order"
done
scripts/queue.sh run
# Replay and census require the recorded helpers listed below.
# After all three timed jobs complete; do not run the checker inside them.
for order in orig s2601 s2602; do
    scripts/queue.sh add 3 "hall-mixed-proof-$order" env TMPDIR="$D/tmp" \
        /usr/bin/time -f '%e %U %S' -o "$D/check-$order.time" \
        uv run python "$D/replay.py" "$D" "$P" "$B" "$order"
done
scripts/queue.sh run
scripts/queue.sh add 3 hall-mixed-dev-scan env TMPDIR="$D/tmp" \
    /usr/bin/time -f '%e %U %S' -o "$D/dev-scan.time" \
    uv run python "$D/dev-scan.py" "$D" "$PWD/benchmarks/sets/dev-race.tsv" \
    "$(realpath ../sat_solver/benchmarks/gbd/dev-race)"
scripts/queue.sh run
```

`replay.py` SHA-256 `13a393c7112c27ce1096c02b84b930d1cd9d30ca53e45e29c4cdb139f796236b`;
`dev-scan.py` `904a361ecef7e0643bdfcd5727f90d21f7600365e7dd6dceb1a393e1fbb602a6`.
Full census JSONL SHA-256 `b76daff55bf3248add9f525233b908e2c762f66e803e20be8b635e761e913ccc`.

| Order | Raw timing JSONL SHA-256 | Deferred checker JSONL SHA-256 |
|---|---|---|
| Original | `f3c6c70d8a4601c1ff9ece001e0a8b99ef503942cc82097fe989c3b1c8b224e2` | `aba00e5d63edaa73950227268e8074f6235320f065e00ff29ae0772f559e6c62` |
| 2601 | `9bc0dd8a1e5c15a6c7eb1ea91f3a6ca4696a6e22f5b0f96848342c97df836eef` | `089987dabd36db81a1d1dbb604b6df2500f3b00c427be65e6c544234c0c59b70` |
| 2602 | `a3ed3e71ea58be1f2419d269238ef0e5dfa3d7a9180a39aee8bb1b0e65587205` | `9288480024e73df49c1b4a080176c9f7da6a5d198bc4fecaac45db9be84ca4a6` |

**Decision:** evidence supports opt-in proof service for identifiable
counting encodings and a transfer from PHP-style input to FPGA
switch-box inputs in an adjacent collection. It does not support
turning on the unchanged wrapper for generic DIMACS: no disjoint
transfer gains, costly cold misses, and low development recognition.
