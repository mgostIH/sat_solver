# Linked native DIMACS panel — 2026-11-24

## Freeze and upstream provenance

- Source: [lukehutch/SAT-benchmarks at `b295c5e`](https://github.com/lukehutch/SAT-benchmarks/tree/b295c5ebddbc691788fdc356c44f7175599c6e0a), root Git tree `98c431ed39a8d830244b551bf05b913c46ac326e`. The [frozen source map](cnf-hour-panel-sources.tsv) names 42 paths and pins their compressed sizes and Git blob IDs, as well as the source `expected.tsv` blob IDs. Map frozen at 22:40:18 CET before local timings, SHA-256 `46d3a648a33d54e8447dfcd5ae61ce67d6ba1b06e10f089147e86e79461b50b1`.
- Deliberate benign family sample, not a random population estimate or an upstream leaderboard replication. Only `cnf-orig/*.cnf.xz`: no external URI archives, alternate representations, structural sidecars, or converted copies. Upstream reports 1,040 SAT instances stored as 4,152 format files, not 4,152 distinct benchmark problems. Some legacy originals had format-only normalization by the curator (e.g. SATLIB EOF markers); our originals are byte-for-byte xz decompressions of the pinned `cnf-orig` blobs. No archive files are stored in this checkout.
- Size rank is 1-based, increasing compressed byte count with path breaking ties, in each fixed source subset at or below 512 KiB. Costas and Model RB instead use generating-size rank. Small cases are intended easy/startup controls, while near-transition, infeasible-bound, and large cases are intended hard controls; rank is not a hardness estimate. Computed ranks and sizes were fixed before local measurements; a timeout is not a reason to replace an instance.
- Discovery (25 originals, eight families): random 3-SAT at the two center and endpoint ranks; Picat multi-agent routing at adjacent lower ranks (two bottleneck horizons) and the largest eligible grid; SATLIB flat graph coloring and Blocks World planning at low/middle/high ranks; IBM hardware bounded-model checking low/middle/high (IBM prefix only); Costas arrays at side lengths 8/12/16; all three mutilated-chessboard tilings; Model RB at ordered size groups 1/4/8, replicate 1.
- Transfer (17 originals, five disjoint problem/source families): endpoint ranks in the two strata of one public FPGA switch-box collection; low/middle/high Hamiltonian cycle and `qg5` quasigroup; two size/bound pairs in minimum-comparator sorting-network synthesis; two low and one middle rank in van der Waerden arithmetic-progression coloring. Counts are family clusters, not 42 independent effects; transfer is disjoint by problem/source collection, not by the broad application domain or archive. No transfer timing or per-case `expected.tsv` status was used to choose cases; the FPGA source strata themselves are named for their intended status.
- The pinned [upstream timing notes](https://github.com/lukehutch/SAT-benchmarks/blob/b295c5ebddbc691788fdc356c44f7175599c6e0a/README.md#highlighted-solver-summary) describe Ryzen 9 5950X single-core runs, dedicated physical cores for full-suite sweeps, and three-run medians in specified suites. Their competition summaries also combine local timings with official logs from other machines. None of those times enters our selection or analysis. Our 9950X exploratory concurrent runs are a different protocol; comparing absolute times or declaring agreement/accuracy from the curator alone is invalid.

## Reproduce the panel

From the study checkout at base `103d5a052f380d243988437b2d25f6b3bc61a0cb` (or with these files applied):

```sh
P=/dev/shm/cnf-hour/panel
B=/dev/shm/cnf-hour/bin
mkdir -p "$P"
TMPDIR="$P" uv run --no-project scripts/cnf-hour-fetch.py "$P" --scramble "$B/sat-scramble"
# Before a separate run, reject any stale, swapped or extra CNF copy:
TMPDIR="$P" uv run --no-project scripts/cnf-hour-fetch.py "$P" --verify
```

The fetcher verifies GitHub's pinned commit-to-tree response, reconstructs and hashes the Git tree objects, then verifies blob IDs on the downloaded native CNFs and label manifests. It checks the exact relative name without `.xz` in each collection, requiring the one-to-one native file mapping. It records SHA-256 of the decompressed inputs; no upstream statuses are printed. `sat-scramble` SHA-256 in this run: `1d99c9a30385e326af2dd15660b7eb6dbe6ecca3b0b29c2732267e364075452c`. Each seed (2601 and 2602) makes a separate polarity-preserving variable renaming plus literal/clause shuffles; warnings or dimension changes stop materialization. Using relative input paths in the provenance comment makes copy hashes independent of output location. Each CNF basename identifies one logical case; a directory identifies the copy.

- `$P/{discovery,transfer}/{orig,s2601,s2602}` are the six `sat-bench` input directories.
- `$P/discovery/discovery.tsv` and `$P/transfer/transfer.tsv` are status-free manifests with opaque case IDs (`hash`), family cluster, rank, variables, clauses, and all three CNF hashes. For arm freeze, do not inspect the transfer originals, upstream path map, or private manifests: upstream paths and comments can expose the intended outcome. This is procedural blinding, not an access-control barrier between experimenters.
- `$P/private/{discovery,transfer}-{orig,s2601,s2602}.tsv` are per-copy status manifests for adjudication after arm freeze; the labels are curator expectations, not our correctness evidence.

## Registered 3 s discovery baseline (22:43 CET)

Execute one proof-free cell per arm per original discovery case only. Use the incumbent with its default seed and flags (quiet except for model/status), an exact command/binary twin, and one local Kissat 4.0.4 and CaDiCaL 3.1.0 each at default seed. Limit each process to 3 s via `sat-bench` and use eight workers in the machine-lock queue. No repeated takes, transfer run, candidate selection by these times, adaptive budget, or dropping cases. Stop after the full 100 cells or an infrastructure failure; report wrong answers/invalidities instead of treating them as slow solves. Models must validate against the exact decompressed original; UNSAT without proof is an **unchecked claim**, including when it agrees with the source status. Compare case/status with the frozen manifest after commands are fixed. Preserve aggregate and per-cell times; distinguish worker wall/CPU sums and elapsed batch time from PAR-2. Any claimed UNSAT improvement requires separate proof-producing replay and independent verification; that is not a second timing sample.

```sh
set -eu
export P=/dev/shm/cnf-hour/panel B=/dev/shm/cnf-hour/bin
export TMPDIR="$P" SAT_QUEUE=/dev/shm/cnf-hour/queue
scripts/queue.sh add 3 cnf-hour-panel-baseline bash -ec '
  uv run --no-project scripts/cnf-hour-fetch.py "$P" --verify
  test ! -e "$P/baseline.jsonl"
  /usr/bin/time -f "batch elapsed=%es user=%Us system=%Ss" \
    "$B/sat-bench" run --instances "$P/discovery/orig" --jobs 8 --timeout 3 \
    --solver "incumbent=$B/sat-solver -q {input}" --solver "twin=$B/sat-solver -q {input}" \
    --solver "kissat=$B/kissat -q {input}" --solver "cadical=$B/cadical -q {input}" \
    --cache-dir "$P/cache" --tag panel-discovery-original-3s --out "$P/baseline.jsonl"
  uv run --no-project scripts/cnf-hour-fetch.py "$P" --verify --verify-runs "$P/baseline.jsonl"
  "$B/sat-bench" summarize --timeout 3 --manifest "$P/private/discovery-orig.tsv" "$P/baseline.jsonl"
'
scripts/queue.sh run
```

Use the summary in `$SAT_QUEUE/logs/cnf-hour-panel-baseline.log` only after
the queued job reports `exit 0`.

For any other run on this panel, require the same `--verify` preflight and
`--verify --verify-runs` on **every** JSONL being scored. Agreement between
arms alone cannot identify a shared stale CNF. The digest check binds every
observed split/order/case but does not replace a check for complete registered
coverage, matching budgets, correct models or valid proofs.

For a selected exact input and a solver-produced DRAT file, the separate replay adjudication is `"$B/sat-bench" check-proof --drat-trim "$B/drat-trim" --timeout 60 CASE.cnf CASE.drat`. A failed or inconclusive checker does not certify a result. Do not use proof-logging time to rescore the original proof-free timing.

## Discovery receipt (22:43 CET)

Materialization took 5.94 s elapsed. Reproducibility receipts for the status-free
manifests (SHA-256):

- `discovery.tsv`: `7ce24add1798c380450993e114db643aa90fcf3376ba77db744b442812566413`
- `transfer.tsv`: `652d83b3885fc2a12466f3d0e679613466eb14efd6fc717ecc951172063a3129`

All 100 cells completed with the registered input digest, command, budget and
worker count. No input warnings, errors or label/solver disagreements. The
curator's discovery labels are 19 SAT / 6 UNSAT. No transfer solve was run here.
The following is a **coarse concurrent heads-up**; the rounded PAR-2 includes
unchecked UNSAT claims, not verified UNSAT solves.

| Arm | Verified SAT | Unchecked UNSAT claims | Timeout | PAR-2 (s) | Worker wall (s) | Worker CPU (s) |
|---|---:|---:|---:|---:|---:|---:|
| Incumbent | 16 | 4 | 5 | 1.32 | 17.97 | 17.87 |
| Exact twin | 16 | 4 | 5 | 1.32 | 18.00 | 17.88 |
| Kissat 4.0.4 | 16 | 4 | 5 | 1.29 | 17.15 | 17.04 |
| CaDiCaL 3.1.0 | 16 | 4 | 5 | 1.27 | 16.73 | 16.62 |

Every arm decided the same 20 cases; 11 of those took <50 ms in all four
arms. The all-arm timeouts were `d19` (Costas), `d21`/`d22` (chessboard
tiling) and `d24`/`d25` (Model RB). No solve-count advantage was observed.
Concurrent batch elapsed time was 9.77 s (queue command elapsed 9.78 s),
distinct from summed worker time. No proof checker ran on these cells.

[Per-cell receipt](cnf-hour-panel-baseline.tsv) copies verdict, exit/signal
and original unrounded worker wall/user/system timings from the full
`/dev/shm/cnf-hour/panel/baseline.jsonl` (100 JSONL records; SHA-256
`c198f121c0e4e4e61582e7d23758b30630546167e51c68cecd37577e9239d931`).
The exact binaries recorded in those records (SHA-256):

- Incumbent and twin: `b0ddf49250e990e00882bd1b1cf1e08924a92e9e4b3cf01b4c568f8c35d459fa`
- Kissat: `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c`
- CaDiCaL: `702e0a9bc33d5cb40df8b4c1c6979b729c33fcd3fdcc67c36258a0921f9fad04`
- Benchmark harness: `04c42e3fe7cf237b56d342881a03abe69f0a65b01421776418255ae73a46fefc`

## Transfer label release

After the native and transfer arms froze, all three transfer adjudication
manifests matched the blind case IDs, family clusters and copy SHA-256s.
The curator labels are 9 SAT / 8 UNSAT, with no unknowns. This checks label
mapping, not correctness or performance; no transfer solve was run in this lane.
