# 2026-11-24 — Original unit/binary SCC witness screen

**Archive negative.** Neither deterministic SCC order nor either constant control verified a witness on any of the 292 registered `dev-race` inputs on s1008. In particular, there were zero candidates worth replaying among the 60 verified-SAT G3 base cells that took at least 1 s or the 42 G3 timeouts. The five-copy stage did not run. This misses the [preregistered](2026-11-24-SkeletonPrize-prereg.md) engineering bar of three distinct nontrivial base cells and repeats in at least three of five copies on two IDs.

## Mechanism and correctness

The standalone driver parsed each complete polarity-preserving s1008 CNF without relaxation. It extracted only its original units and binaries; for each binary `(a ∨ b)` it added `¬a→b` and `¬b→a`, and for each unit `(a)` it added `¬a→a`. Iterative Kosaraju yields source-to-sink SCC ranks; the two arms differ only in ascending versus descending DFS-root variable order, positive before negative in both and source-clause adjacency order fixed. Every edge `a→b` has `¬b→¬a`, so if the later SCC is chosen for each variable, a hypothetical true `a` and false `b` would require `r(¬a) < r(a) ≤ r(b) < r(¬b) ≤ r(¬a)`, impossible. If a literal and its complement share an SCC, the driver records no candidate and skips the redundant reverse arm. It does not produce UNSAT answers. Empty and longer clauses are not used in assignment construction but remain in the complete CNF sent to `sat_types::check_model`.

Before processing data, five tiny direct integer-clause fixtures passed an independent exhaustive truth-table oracle, covering unit propagation through the implication graph, nontrivial SCCs, an order-sensitive completion, contradiction in the skeleton, and rejection by either a longer clause or an empty clause. No generated model failed a unit or binary clause. Seven formulas had inconsistent skeletons, all paired to an unchecked base UNSAT row; this is a no-candidate count, not validation of the base answer. Both orders produced a skeleton completion for the other 285 formulas, and all 570 completions failed a longer clause. The median first rejecting index was 14 (zero-based) for both orders. The first rejecting indices differed on 136 of those 285 cells (46 of the 102 nontrivial base cells), so the zero yield was not because both orders always produced identical assignments. The median unit/binary share on the 285 cells was 33.1%. This measures the two proposed completions, not whether other completions can satisfy the omitted clauses.

## Yield and price against G3

The ledger pairs all 292 input paths and full IDs to the clean `c87b8cb30d30185dc9ee4ac1885e6762d4ed4701` G3 `base` rows (repeat 0, 13 jobs, 20 s cap). It verifies dimensions, manifest source keys and seed metadata, and matches each timed file's byte SHA-256 to the base row. `sat_verified` under 1 s is the already-trivial SAT group; unchecked UNSAT rows are listed separately.

| G3 base group | Cells | No SCC candidate | Forward verified | Reverse verified | All true verified | All false verified | Skeleton + checks median / p95 (ms) |
|---|---:|---:|---:|---:|---:|---:|---:|
| Verified SAT <1 s | 54 | 0 | 0 | 0 | 0 | 0 | 0.091 / 2.742 |
| Verified SAT ≥1 s | 60 | 0 | 0 | 0 | 0 | 0 | 2.225 / 27.615 |
| Timeout | 42 | 0 | 0 | 0 | 0 | 0 | 1.040 / 9.823 |
| Unchecked UNSAT | 136 | 7 | 0 | 0 | 0 | 0 | 0.413 / 22.238 |
| **Total** | **292** | **7** | **0** | **0** | **0** | **0** | **0.441 / 19.837** |

Single pinned CPU-13 pass, one formula resident at a time: 4.68 s process elapsed (4.24 s user, 0.42 s sys, 122,424 KiB peak RSS) for 900,822,795 input bytes. Read time totaled 0.162 s. Parse alone totaled 3.346 s (median 1.311 ms, nearest-rank p95 52.544 ms). The incremental timed work was 1.113 s: graph and workspace setup (0.408 s), SCC/assignment work and attempted checks for both orders. It excludes parsing, constant controls (0.0017 s total), teardown and witness serialization; rejected checks can return early, while acceptance requires all clauses. The maximum incremental charge was 53.734 ms. Across matched cells the incremental charge was 0.070% median and 1.166% p95 of observed base wall time, with no saved solves. These ratios are pricing context, not a measured solver slowdown: the prototype and the concurrent G3 gate used different execution regimes, and timeout wall times are censored. No throughput claim beyond these development inputs.

## Artifacts and reproduction

- [Driver](2026-11-24-SkeletonPrize-driver.rs), [raw rows](2026-11-24-SkeletonPrize-s1008-raw.tsv), [run clock](2026-11-24-SkeletonPrize-s1008-clock.txt), [joined ledger](2026-11-24-SkeletonPrize-s1008-ledger.tsv), [join driver](2026-11-24-SkeletonPrize-join.py).
- From the prepared worktree, compile with the already-built `../sat_solver/target/release/libsat_types.rlib` (SHA-256 `b6d923bfd65100be7a211d158767ac134266cbae517167a844227f181b52a418`) and `rustc 1.100.0`:

  ```bash
  stem=docs/experiments/2026-11-24-SkeletonPrize
  taskset -c 13 env RUSTC_WORKER_THREADS=1 rustc --crate-name skeleton_prize \
    --edition=2024 -C opt-level=3 -C codegen-units=1 \
    --extern sat_types=../sat_solver/target/release/libsat_types.rlib \
    "$stem-driver.rs" -o target/skeleton-prize
  mkdir -p "$stem-witnesses"
  mapfile -t inputs < <(awk -F '\t' 'NR>1 {print "/tmp/sat-bench-scr/s1008/" $1 ".cnf"}' benchmarks/sets/dev-race.tsv)
  taskset -c 13 target/skeleton-prize "$stem-witnesses" "${inputs[@]}" > "$stem-s1008-raw.tsv"
  taskset -c 13 uv run --no-project "$stem-join.py" "$stem-s1008-raw.tsv" \
    benchmarks/sets/dev-race.tsv ../sat_solver/runs/gate-G3-race-s1008.jsonl > "$stem-s1008-ledger.tsv"
  ```

No production edits, commits, held-out data, or workspace QA.
