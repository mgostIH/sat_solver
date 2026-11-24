# External reference: dense-solver 0.0.4 — 2026-11-24

## Preregistration (before local solver timing)

The linked benchmark's [board collection](https://github.com/lukehutch/SAT-benchmarks/tree/b295c5ebddbc691788fdc356c44f7175599c6e0a/dense-solver-synthetic-chessboard) cites Merlin Numa's `dense-solver`. Ask whether an existing same-process native DIMACS solver already closes the three boards on this hardware, and whether it can separately certify the exact original CNFs. Do not use its published 5950X times as local evidence.

- Source: [author's Zenodo release 0.0.4, DOI `10.5281/zenodo.24443907`](https://zenodo.org/records/24443907), compare against the [official GitHub tag](https://github.com/libdense/dense-solver/tree/4946f39e8a3267259a66c26f620069b3a6e86485). Build the archival C11 source locally with no dependency installation. Review the documented certificate schema and checker before crediting a certificate.
- Primary: exact `chessboard{12,16,32}.cnf` plus their five polarity-preserving Hall-campaign copies (8531–8535). Same 18 inputs as the [Hall experiment](cnf-hour-hall.md#preregistration-before-any-timed-solve); compare exact hashes. One locked worker on the 9950X, 5 s proof-free process budget, one cell per arm/input. Default dense, stock and Kissat run in the same direct-process class through the same `prlimit` launcher. No ranking from the original public leaderboard. Original vs copied order is reported per board, not as independent source cases.
- Optional fixed addendum, if within the time cap: original Aloul `hole7/10/12`, archive `php65x64-sequential` and `php8x8-pairwise`, and the first discovery case by ID in four control families (`d01` random3, `d08` coloring, `d11` planning, `d14` hardware BMC). This is a diagnostic mix, not a fresh holdout for previously developed solvers. No replacements based on timings.
- `sat-bench` checks model-bearing SAT on the exact input. Proof-free UNSAT is initially unchecked. Run the documented `--explain` separately and check a real upstream-format certificate against each exact UNSAT board/PHP file where one is produced; do not try undocumented proof flags. A custom checked certificate is not DRAT, and its cost is not part of default timing. Use canonical `sat-bench` for DRAT if the release documents it; if none, report lack of observed support. Compare checked service with the earlier Hall proof run only on shared paths, not as a paired speed claim.
- Stop after the fixed board and optional input receipts, or 23:18 CET. Keep build/input/proof scratch under `/dev/shm/cnf-hour/dense`, no published executable downloads. Guard the unfamiliar solver with process-limit/core-dump limits, and queue locked jobs; no intentionally malformed/crashing run.

**Guard correction, before its timing:** the uniform zero-NPROC launch failed
in stock's Ctrl-C handler setup before solving any of the 27 files. Retain those
cells as guard failures, not performance data. Repeat only that familiar pinned
binary under the same five-second, one-worker, CPU-pinned protocol with
`prlimit --core=0:0` and the normal process limit. Do not rerun dense or Kissat.

## Results on Ryzen 9 9950X

Built the official Zenodo archive locally (`make -j3 CC=gcc build/dense-solver`,
GCC 16.2.1, release `-O3 -std=c11`; 0.64 s build elapsed). Archive SHA-256
`ff10830ab00b0be338747d199eeaf0e704cc462404c91ea0e04cb33b1335422f`
matched the published SHA256SUMS; version and archive MD5 also matched the
Zenodo record. 25 release source/header, build, license and checker files matched
the Git blob IDs of official commit `4946f39e8a3267259a66c26f620069b3a6e86485`.
The license is MIT, copyright Merlin Numa (2026). All three archived native
boards match the linked originals byte for byte; both archive PHP files match
the decoded pinned linked `cnf-orig` blobs. The linked panel and Hall runs
supply the remaining exact CNFs (hashes in the timing receipt).

One worker pinned to logical CPU 15, under the machine queue; elapsed CLI
seconds include the `prlimit` launcher, but not independent checks.

| Board | Dense UNSAT claims / 6 | Dense default original; all-order range (ms) | Kissat claims / 6 | Stock claims / 6 |
|---|---:|---:|---:|---:|
| 12 | 6 | 1.731; 1.731–2.040 | 6 | 6 |
| 16 | 6 | 2.179; 2.068–2.390 | 0 | 0 |
| 32 | 6 | 2.622; 2.622–3.698 | 0 | 0 |

All board claims in the timed JSONL remain `unsat_unchecked`. The board
claim-based mean PAR-2 was 0.00253 s dense, 6.795 s Kissat, 6.831 s stock
(timeouts 10 s penalty). For the nine fixed addendum cases: all three
arms verified the five SAT models (`d01/d08/d11/d14` and `php8x8-pairwise`).
Dense claimed all four UNSAT; corrected stock claimed three and timed
out on `php65x64-sequential`; Kissat claimed two and also timed out on
`hole12`. Addendum PAR-2 was 0.00336 / 2.362 / 1.195 s respectively.
No unguarded stock or guarded dense/Kissat malformed/wrong results occurred.
The initial guard failures are preserved, excluded from timings, and
were not solver disagreements.

The original board and addendum jobs elapsed 62.42 and 11.31 s; the
stock-only corrections elapsed 62.98 and 5.76 s. These are job elapsed
times, not PAR-2 or an estimate of checker time. Dense's own worker wall
totals were 0.0455 s (boards) and 0.0302 s (addendum).

## Separate custom-certificate evidence and detector API

The documented `dense-solver --explain INPUT` emitted 18 Hall certificates
and four sparse-count certificates. The official **separate Python
implementation** (`python3 -I tests/check_certificate.py INPUT`, certificate
text on stdin) accepted all 22 against the same exact CNF bytes. It checks
indices name distinct original clauses, selected demands have disjoint live
literals, every live literal is covered by a certified group, and each
group's pairs are contradictory by complement or independent unit propagation.
There must be more demands than groups. It does not need to trust the C
solver's search, claimed graph, or internal verdict. As a separate
cross-check, all 18 board certificates passed a small independent
direct check using only original clause indices and explicit binary pair
exclusions. There were 72/70, 128/126, and 512/510 selected clauses/groups
on sizes 12/16/32 at every order.

| Original | Explain producer (ms) | Separate checker (ms) | Serial process sum (ms) |
|---|---:|---:|---:|
| Chessboard12 | 1.800 | 12.599 | 14.399 |
| Chessboard16 | 1.932 | 13.651 | 15.583 |
| Chessboard32 | 2.894 | 21.365 | 24.260 |
| `hole7` | 1.607 | 11.731 | 13.338 |
| `hole10` | 1.612 | 12.506 | 14.118 |
| `hole12` | 1.729 | 13.384 | 15.113 |
| `php65x64-sequential` | 2.387 | 790.682 | 793.070 |

For all board orders the individual serial sums ranged 14.399–15.660,
15.583–16.236, and 24.260–27.314 ms respectively. Both columns measure
process wall through exit (including startup and certificate I/O);
the sum excludes the tiny driver gap between processes. The entire separate
locked 22-cell checker job including handoff and driver setup took 1.20 s.
These are custom checked certificates, not DRAT or `sat-bench` proof-verified
verdict rows. The published checker cannot certify arbitrary CDCL/XOR
UNSAT without this schema; no DRAT/LRAT/FRAT option or implementation
was found in the inspected release. No undocumented flag was attempted.

The optional native API `ds_reason_count[_certified]` is detector-only
and returns `UNSAT` or `UNKNOWN` without CDCL. `ds_reason_hall(cnf,
probe_budget, ...)` does likewise, with a caller cap on clause visits
during unit-propagation probing. Zero selects the automatic base
2 million + 8 per input literal + 8 per conflict pair, capped at 64 million;
there is also an internal edge cap. A probe budget is not a wall/work cap
on input parsing, binary scan or matching. The public CLI has no analogous
detector-only flag; `--explain` still runs XOR, count, matching, and then CDCL
on misses. This is source inspection, not another solve experiment.

**Conclusion:** The structure-aware same-process baseline already solves
all boards and can certify all orders with its own independently checked
mathematical proof format. The earlier Hall run on these exact inputs
produced canonical DRAT verified 12/18 and timed out on all six 32×32
orders. Its distinguishing contribution is standard clausal proof
integration with independently checked Rust-host fallback in this
repository, not novel detection or the first certificate scheme. The
custom comparison is useful for identifying certificate work; the runs
do not establish a paired cross-service speed ratio.

[Per-cell timings including guard failures](cnf-hour-dense-timings.tsv) and
[per-file custom certificate costs](cnf-hour-dense-certs.tsv) retain exact
input and certificate digests. Full logs and proofs are scratch-only under
`/dev/shm/cnf-hour/dense`. Build binary SHA-256
`cd68a867bfeaecdf9c6c11fc714cb4dd4493b0e7b52c28015b5c6107382d1ef5`;
checker `d6bcb3afc8553dd7391b0a27b5a19d0475452a344095df92589cc9c58c1322de`.
