# Optional native dense routing front — 2026-11-24

## Preregistered before routing measurements

Test a bounded `dense-solver` 0.0.4 C-library prefilter as an optional router, not a trusted oracle. Input is exact DIMACS only. For ≤8 MiB regular files try sparse counting and then Hall with a fixed 50,000 clause-visit probe budget; a positive goes to the existing proof-producing Python backend, and a miss, skip or detector error directly execs the unchanged Rust host. No verdict, filename hint or expected label enters the route. No host default or normal build dependency changes. Build against the checked official source described in [the dense reference note](cnf-hour-dense.md).

- Freeze all 42 native panel originals plus orders 2601, 2602 (126 case-orders), unchanged host, exact host twin, and native route to the same `--modular` proof-producing backend. Check published manifest and CNF hashes before running and bind record digests afterward. **Do not launch the gate until the backend exists.** One locked `sat-bench` batch per order, at most 13 workers, 3 s proof-writing solve limit and separate canonical DRAT checking up to 30 s; checker worker time is not proof-writing time. All SAT requires a model against the exact input. No timing-driven arm edits or extra instances.
- Gate for retaining the runner: at least one new independently verified case/order against **both** host twins; no wrong answers, invalid proofs, or unlabelled errors; and a materially smaller median paired cold-miss surcharge than the earlier ungated Python front. Cold miss comparison uses exact original CNF matches, verified in all relevant arms with host/twin worker wall ≤200 ms, and reports candidate minus corresponding same-batch host wall. Require ≤50% of earlier ungated median and ≤10 ms, at least four matched cases. If the exact common miss subset is too small, report the cost gate as not established. Keep all certificate/checker timeouts as inconclusive or timeouts, not as correct solves. Report separately the twin/reference spread, evidence coverage, and worker vs elapsed cost.
- Freeze a detection-only audit on all 126 panel files and the 15 signed `d18/d20/d23` confirmation inputs (2611–2615). Use exact same inputs where earlier ungated Hall receipts contain a checked prepass result; a missing route is a false negative only relative to that verified backend hit, not every expected UNSAT. If a signed copy has no earlier evidence, use ungated modular replay on those fixed inputs for diagnostic evidence only, without changing gate thresholds. Stop after this fixed protocol, a backend availability failure with scan-only evidence, or 11 minutes from assignment (~23:25 CET).

## Build and experimental contract

Use the official Zenodo v0.0.4 source ZIP (SHA-256
`ff10830ab00b0be338747d199eeaf0e704cc462404c91ea0e04cb33b1335422f`,
MIT), not a third-party executable. From the study checkout, for extracted
release directory `DENSE` and writable scratch `OUT`:

```sh
make -C "$DENSE" CC=gcc build/libdense-solver.a
gcc -O3 -std=c11 -Wall -Wextra -Wpedantic -Wconversion -Wshadow \
  -I"$DENSE/include" scripts/cnf-hour-dense-route.c \
  "$DENSE/build/libdense-solver.a" -lm -o "$OUT/cnf-hour-dense-route"
"$OUT/cnf-hour-dense-route" --scan /absolute/input.cnf
"$OUT/cnf-hour-dense-route" "$(command -v uv)" /absolute/scripts/cnf-hall.py \
  /absolute/sat-solver /absolute/input.cnf /absolute/private-run/fresh.drat
```

A dispatch marker is `c router_dispatch N`: `0` miss, `1` count, `2`
Hall, `3` oversized, `4` unavailable/nonregular, `5` library parse
failure, `6` detector error, `7` nonstandard/over-limit DIMACS header.
Codes other than 1/2 select the unchanged host. Detector-only mode never
execs the host or supplies a SAT/UNSAT verdict. Only a backend/host result
accepted by independent `sat-bench` checking counts. There is no board
recognizer, known-status lookup, or runtime use of the benchmark manifest.

Use stable inputs and a private proof directory; this is not a filesystem
sandbox. The final binary requires absolute paths throughout, and `lstat`
must return `ENOENT` at the proof destination before dispatch. It rejects
existing files, including input aliases, FIFOs and dangling symlinks. This
cannot protect against another process creating/replacing a path between
the check and `exec`. The input byte guard runs before any DIMACS parse;
an additional cheap one-line header check enforces 100,000 declared
variables and 250,000 clauses, confirmed again after parsing. Dense's
parser also requires exact counts and caps clause width at 4,096.
These are optional detector limits, not the fallback host's limits.
The Hall visit cap limits propagation probes, not all parse, allocations,
binary scanning, matching, or counting work.

The frozen gate used router SHA-256
`91bd81173ed3b73cfa91ea9a805d4a455497f9066c2ae865747af86b26b34c70`
with fresh temporary proof paths from `sat-bench`. The final hardened
binary (`5babb0f51e21400d23328a8d2ddb66a9c62d37cf205b0946e38db8f68b4cdc8b`)
was compiled with warnings as errors; it matched all 141 frozen dispatch
decisions in guarded scan-only replay, and passed alias, FIFO, `-` option,
oversized and header dimension fixtures. It was not performance retimed.
Guarded detector tests use `prlimit --nproc=0:0 --core=0:0`; the
integrated timed route cannot use a zero-process limit because the known
Rust host needs a signal-handler thread and the Python path uses `uv`.

## Verified result

**Gate passed for optional use only.** The exact three-order logs contain
all 378 cells (126 case-orders × 3), matching the frozen path/order/CNF hashes
and curator labels. No wrong answers, invalid proofs, crashes, or losses
against either host comparator. Use the same `sat-bench run --timeout 3
--jobs 13 --proof-check --proof-timeout 30 --drat-trim … --stat router_dispatch`
commands to reproduce; `--verify --verify-runs` against the pinned panel
is required before scoring. The backend and helper files were copied into
one frozen directory before timing.

| Arm | Discovery verified / 75 | Transfer verified / 51 | Verified SAT / UNSAT | Timeout | Mean solve-stage PAR-2 (s) | Solver wall / CPU / checker wall (worker s) |
|---|---:|---:|---:|---:|---:|---:|
| Host | 60 | 38 | 71 / 27 | 28 | 1.478 | 102.26 / 101.71 / 32.68 |
| Exact twin | 60 | 38 | 71 / 27 | 28 | 1.478 | 102.25 / 101.68 / 32.70 |
| Native route | 66 | 44 | 71 / 39 | 16 | 0.928 | 68.98 / 68.53 / 51.51 |

The original, 2601 and 2602 batches yielded 37, 37, 36 verified route
answers vs 33, 33, 32 for each host arm. The twelve new answers were
all orders of four source cases: `d21`/`d22` chessboards and `t03`/`t04`
FPGA switch-box. `d20` also routed to Hall but was already solved by
both hosts. `d22` took 0.709–0.726 s to solve/write its modular clausal
proof and 6.050–6.284 s for the external checker. It meets the 3 s
solver budget, not a 3 s checked-service deadline.

All solver-worker plus checker-worker time fell 134.94→120.49 s
despite extra checker work. Each timed batch included the three arms and
took 14.72, 15.03 and 15.79 s elapsed (45.54 s total); neither worker wall
sum nor PAR-2 is elapsed. Concurrent runs are a bounded coverage/cost
screen, not a precise speedup claim. Added answers were four sources,
not twelve independently sampled problems.

### Cost and detector recall

Among the 22 frozen-eligible exact original cold misses, the median paired
producer overhead fell from 27.160 ms (earlier ungated Python minus its
host) to **1.246 ms** (native route minus its host), or 4.6% of the earlier
median, passing both criteria. Ranges were 20.680–154.268 ms and
−1.990–11.967 ms; twin-minus-host medians were −0.618 and +0.269 ms.
The batch/policy differences and concurrent noise preclude an exact
startup-speed ratio. See [all matched miss rows](cnf-hour-router-misses.tsv).

Scan-only decisions were consistent across the three linked orders:
three Hall positives in discovery (`d20/d21/d22`), two count positives
in transfer (`t03/t04`), no parse/size skips or errors, and 37 misses per
order. Every one of 12 earlier checked ungated backend hits was caught;
this measures recall on known hits only, not on all possible modular
certificates or signed formulas. In the signed diagnostic all five
`d20` orders routed Hall and all five had independently checked
canonical proofs in separate ungated modular replay; all ten signed
Costas/Model RB controls missed and the ungated replay verified SAT.
Detector-only scans (141 calls) took 1.34 s elapsed, signed ungated
replay 0.86 s elapsed. [Compact receipt](cnf-hour-router-receipt.tsv)
binds every result to order, case and digest. Arm cells encode
`verdict:solver_wall_s:solver_user_s:solver_system_s:checker_wall_s:dispatch`,
with blank unreported fields; the last arm column in `signed-ungated`
rows holds that diagnostic's ungated replay instead of the router.

Frozen backend SHA-256s: `cnf-hall.py`
`71c454fc75ae3d160b40519ce14a769d6479e3911953433f81666cb7781768a0`,
`cnf_evidence.py`
`9d66bb467383404cc282411bc53a7fe1a60d725662a939733efc38a7427dac32`,
`cnf_linear.py`
`a92aa40aed00bc049b83ba10b14135d412f0293254cb94684840f84f1e609382`,
`cnf_modular.py`
`0f30a132bfc2e44aa5a7c2dcd7d6c0d51f8f275db8fb2913a94b2c7ec44da49d`.
Full JSONL and queue logs are scratch-only.
