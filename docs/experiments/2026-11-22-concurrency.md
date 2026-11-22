# 2026-11-22: how much do concurrent runs distort timings?

## Question

Every solver here (ours, kissat, cadical) is single-threaded. On this 16-core/32-thread machine, how many independent runs can execute at once before the per-run timings stop being trustworthy? This decides how we spend the CPU when experimenting in parallel.

## Setup

- **Commit:** `892ac2c` (clean tree). The JSONL records `f81d0ea`, the same tree before PDFs were removed from history. Code is identical.
- **Host:** Ryzen 9 9950X, `powersave` governor, otherwise idle. Tool versions as in [2026-11-22-dev-baseline](2026-11-22-dev-baseline.md).
- **Solvers:** kissat and cadical on the 29-instance dev suite, 30 s timeout, no proofs. SAT models are still checked.
- **Concurrency:** `--jobs` 1 (2 repeats), and 8, 16, 32 (4 repeats each, so the machine stays loaded).

```sh
for cfg in "1 2" "8 4" "16 4" "32 4"; do set -- $cfg
  target/release/sat-bench run --solver 'kissat=tools/bin/kissat -q {input}' \
    --solver 'cadical=tools/bin/cadical -q {input}' --instances benchmarks/generated/dev \
    --timeout 30 --jobs $1 --repeat $2 --tag jobs$1 --out runs/2026-11-22-concurrency.jsonl
done
```

Raw records: [`2026-11-22-concurrency.jsonl`](2026-11-22-concurrency.jsonl).

**Metric:** for each (solver, instance) pair solved in every run with a sequential median of at least 0.3 s (14 pairs), the ratio of median wall time under concurrency to median sequential wall time.

## Results

| Concurrent runs | Geomean wall slowdown | Range over pairs | Geomean user-CPU slowdown |
|---|---:|---:|---:|
| 1 (2 repeats) | 1.000 (repeat spread ≤ 0.8%) | — | — |
| 8 | 1.066 | 1.04–1.12 | 1.063 |
| 16 (one per physical core) | 1.139 | 1.09–1.18 | 1.139 |
| 32 (all SMT threads) | 1.559 | 1.12–1.74 | 1.579 |

- User-CPU time grows as much as wall time. The slowdown is therefore slower execution, from shared cache and memory bandwidth, lower all-core clocks and SMT siblings, not scheduling delay. Attributing it among those causes is [INFERENCE]; we did not measure counters.
- CaDiCaL on php-h10 takes 26.9 s sequentially. At 16 and 32 concurrent runs it exceeded the 30 s timeout in all 4 repeats. Concurrency therefore changes solved counts, not just times.
- Maximum RSS stayed small on these instances: kissat ≤ 22 MB, cadical ≤ 79 MB. Ours was ≤ 82 MB in the baseline run.

## Interpretation and policy

- Sequential timings on this machine are very stable (≤ 0.8% between repeats).
- **Exploratory A/B comparisons** may use up to 16 concurrent runs (one per physical core), with both arms in the same `sat-bench run` invocation so they see the same load. Expect each run to be 10–15% slower and pairs to differ by about ±5% relative to each other. Raise timeouts accordingly.
- **Never time anything with 32 concurrent runs.** Slowdowns reach 1.7× and vary a lot between pairs. That level is fine for correctness sweeps only. In throughput terms SMT still pays: 32 runs at 1.56× slower ≈ 20.5 sequential-equivalents, against ≈ 14 for 16 runs.
- **Headline claims** stay at `--jobs 1`.
- **Caveat:** these instances are tiny and mostly cache-resident. Large industrial instances are more memory-bound and will probably interfere more [INFERENCE]. Repeat this measurement once the GBD set exists.
- **Parallel solving of a single instance** was not measured here, since none of these solvers is parallel. The literature supports spending cores on separate experiments: MallobSat (JAIR 2024, §3.3) argues that solving several formulas side by side is more efficient than putting all cores on one, because parallel SAT speedups are strongly sublinear. Its own median speedup is 41 at 3072 cores; HordeSat's was 13.8 at 1024 cores.
