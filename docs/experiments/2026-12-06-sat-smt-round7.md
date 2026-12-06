# sat-smt round 7: warm/cold benchmarks and obligation fingerprints (2026-12-06)

## What the benchmark separates

Compare the exact emitted SMT-LIB bytes first. If their SHA-256 changes, formula
shape (or even just emission/formatting) may have changed; the hash is not a
semantic or prepared-CNF identity. With the same bytes and limits, work-counter
changes indicate a different solver path and wall-time changes without counter
changes warrant a closer look at constant factors or measurement noise. This
round changes telemetry, not search or rewriting.

`tools/bench-smt.py` stages the exact obligations in deterministic family/name
order, records their SHA-256, and launches one `smt_warm` process for the panel.
The worker checks the same bytes independently. Every warm sample constructs a
fresh SMT-LIB driver, parses, solves and writes the response to an in-memory
buffer. It excludes process start, file reads, and hashing. One untimed warmup
per query and all timed repeats must produce identical verdicts and counters;
no solver state or learned clauses carry across samples. Each cold sample is a
fresh CLI process on the same staged input; its time includes startup, input
I/O and output. Both sat-smt arms use the same release profile and tick limit;
Z3 uses its defaults subject to the external cold timeout. Runs are serial,
with all warm samples before the cold comparisons.

Each JSONL run header gives the executable hashes, tick limit, repeat count
and cold timeout. Each query row gives the exact obligation hash, every sample,
and the warm solver's conflicts, decisions, CDCL ticks, gates, propagation
steps, exhaustive points and refinements. `ticks` is `cdcl_ticks + 4 * gates`,
not a counter for all SMT work: rewriting, propagation and exhaustive evaluation
can finish with zero CDCL ticks. In particular, the tick limit is not a wall
bound on the warm worker. Cold timeouts are recorded separately from `unknown`.
Timing-only UNSAT results here are unchecked, not DRAT certificates.

## Reproduction

Run from the solver checkout at `d92dd79efd18ecd6e52d55f7017ea99b38a4a9cc`.
The sibling `custom_ir`'s `ir-passes` example `equiv_suite` emits the corpus
stream (17 cases); alternatively, use `--corpus DIR` with one emitted,
standalone single-check `.smt2` file per query. `--smoke` takes two corpus
queries (`branch-state`, `thumb-single` with `--equiv-corpus`, otherwise the
first two by file name) and the fixed archive subset. Omit it to run the
entire supplied corpus, the 105 division/product and 30 FP obligations from the
[Round 3 archive](2026-12-05-sat-smt-round3-queries.tar.gz), and the 32 generated
SAT obligations from the [Round 4 archive](2026-12-05-sat-smt-round4-queries.tar.gz).
The two built-in mutants are single operator/operand edits to the archived 8-bit
unsigned Euclidean and product-shift identities. `--mutants DIR` adds other
emitted SAT mutants, including native obligations if available.

```sh
export CARGO_NET_OFFLINE=true CARGO_TARGET_DIR=/tmp/r7/solver-target
e=/tmp/r7/solver-evidence
mkdir -p "$e"
scope() { systemd-run --user --scope -p MemoryMax=5G "$@"; }
scope cargo clippy --locked -p sat-cli --example smt_warm -- -D warnings
scope cargo test --locked --release -p sat-cli --example smt_warm
scope cargo build --locked --release -p sat-cli --bin sat-solver --example smt_warm
# Produce the input stream with equiv_suite, e.g. from the sibling checkout:
(cd ../custom_ir && scope cargo run --locked -p ir-passes --example equiv_suite) > "$e/equiv-corpus.smt2"
z3=$(uv run --offline --no-project --with z3-solver==4.15.3.0 which z3)
# r6 is an optional release sat-solver at 5905a17; use its actual binary path.
scope uv run --offline --no-project python tools/bench-smt.py \
  --warm "$CARGO_TARGET_DIR/release/examples/smt_warm" \
  --cold "$CARGO_TARGET_DIR/release/sat-solver" --r6 "$r6" --z3 "$z3" \
  --equiv-corpus "$e/equiv-corpus.smt2" --inputs-out "$e/smoke-obligations" \
  --smoke --repeats 5 --tick-limit 5000000 --cold-timeout 10 > "$e/bench-smoke.jsonl"
```

The scoped Clippy check, example tests (2 passed) and release build passed.
The microbenchmark used the prebuilt `equiv_suite` emitter from the sibling
workspace, Round 6 `5905a17` (release binary SHA-256 matching the Round 6 note),
and Z3 4.15.3 from the pinned wheel. Host: Ryzen 9 9950X, Linux 7.3, Rust 1.100.0;
other project work was active, so these numbers check the measurement path rather
than establish a performance trend.

## Microbenchmark results

Each time is the sum of per-query minima over five samples, in milliseconds.
All four arms decided all 11 queries (7 SAT, 4 UNSAT), with zero disagreements
and no timeouts. All 11 obligation hashes matched their staged input files on
an independent `sha256sum --check`.

| Family | SAT / UNSAT | R7 warm | R7 cold | R6 cold | Z3 cold |
|---|---:|---:|---:|---:|---:|
| Corpus | 1 / 1 | 0.121 | 1.107 | 1.253 | 13.089 |
| Division/product | 1 / 2 | 1.199 | 2.716 | 2.571 | 69.891 |
| FP | 1 / 1 | 5.029 | 6.292 | 6.370 | 11.990 |
| Generated SAT | 2 / 0 | 0.045 | 1.117 | 0.998 | 15.171 |
| Mutants | 2 / 0 | 0.029 | 0.835 | 0.891 | 16.866 |
| **Total** | **7 / 4** | **6.423** | **12.066** | **12.083** | **127.007** |

For example, `sat_to_ubv_range_f32.smt2` (SHA-256
`904f4bed00559a115c96b85f180cc3f4d0a0862365710360c62d3ded9150892d`)
used 12 conflicts, 100 decisions and 1,424,070 ticks; the other smoke cases
reported zero CDCL work. The R7 warm and cold totals are different kinds of
measurements, not a solver speedup. This panel is not the historical 1,096-query
custom_ir corpus, and the built-in mutants are not native game helper obligations.

Frozen-run evidence: `solver-evidence/bench-final.jsonl`, SHA-256
`a2d4cb4f2bc8b1457b7c92622b6a96b9ea2e59e8e719f7e4547c6d59ccb7cb5c`.
The post-review worker snapshots counters at the check itself, before a trailing
SMT-LIB `reset` can erase them. All 11 obligation fingerprints, verdicts and
counter vectors matched the earlier worker. On the code freeze, offline fmt,
Clippy and workspace tests passed. The separate 32-case Z3 differential smoke
passed five BV tests and two FP tests; both sides had to decide to count as an
agreement. Z3 accepted 14/14 returned FP models.
