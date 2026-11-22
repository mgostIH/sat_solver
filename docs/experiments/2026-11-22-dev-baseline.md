# 2026-11-22: first baseline on the generated dev suite

## Question

Where does the first CDCL implementation stand against pinned Kissat and CaDiCaL on small generated families? Are all of its answers verifiable? This is a smoke-level reference point, not a performance claim: the instances are synthetic, there are few of them, and each configuration ran once.

## Setup

- **Commit:** `2dac1b6` (clean tree). The JSONL records `2a86c27`, the same tree before PDFs were removed from history. Code is identical.
- **Host:** AMD Ryzen 9 9950X with the `powersave` cpufreq governor (amd-pstate) and THP `madvise`. No other benchmark or build jobs ran during the run.
- **Tools:**

  | Tool | Version |
  |---|---|
  | kissat | 4.0.4 (`8af8e56`) |
  | cadical | 3.1.0 (`6b3d70b`) |
  | drat-trim | `2e3b2dc` |
  | rustc | 1.100.0 |
  | cc | GCC 16.2.1 |

  Release profile: `lto = "thin"`, `codegen-units = 1`, no `target-cpu=native`.
- **Instances:** `scripts/gen-dev-suite.sh` (29 instances):

  | Family | Count | Parameters |
  |---|---:|---|
  | Random 3-SAT at ratio 4.26 | 12 | n ∈ {150, 200, 250}, 4 seeds |
  | Planted 3-SAT | 3 | n = 2000, ratio 4.2 |
  | Pigeonhole | 4 | 7–10 holes |
  | Tseitin parity, UNSAT | 4 | 40–100 vertices |
  | Tseitin parity, SAT | 2 | |
  | 4-colouring of random graphs | 4 | 120 vertices, 500 edges |

- **Run:** `--jobs 1`, a 60 s wall-clock timeout, every SAT model checked, and every UNSAT proof checked by drat-trim (proof-check time is not counted in solve time).

```sh
scripts/fetch-tools.sh && scripts/gen-dev-suite.sh && cargo build --release
target/release/sat-bench run \
  --solver 'ours-glucose=target/release/sat-solver -q {input} {proof}' \
  --solver 'ours-luby=target/release/sat-solver -q --restart luby {input} {proof}' \
  --solver 'kissat=tools/bin/kissat -q {input} {proof}' \
  --solver 'cadical=tools/bin/cadical -q {input} {proof}' \
  --instances benchmarks/generated/dev --timeout 60 --jobs 1 --proof-check --proof-timeout 600 \
  --tag dev-baseline --out runs/2026-11-22-dev-baseline.jsonl
target/release/sat-bench summarize runs/2026-11-22-dev-baseline.jsonl
```

Raw records: [`2026-11-22-dev-baseline.jsonl`](2026-11-22-dev-baseline.jsonl).

## Results

| Solver | Solved /29 | SAT | UNSAT | Timeouts | Wrong | PAR-2 all (s) | PAR-2 SAT (s) | PAR-2 UNSAT (s) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| kissat | 29 | 16 | 13 | 0 | 0 | 1.87 | 0.07 | 4.08 |
| cadical | 28 | 16 | 12 | 1 | 0 | 5.86 | 0.19 | 12.83 |
| ours-glucose | 26 | 13 | 13 | 3 | 0 | 15.11 | 22.73 | 5.74 |
| ours-luby | 25 | 13 | 12 | 4 | 0 | 18.40 | 22.58 | 13.25 |

Every SAT answer was model-checked and every UNSAT answer has a proof verified by drat-trim. No solver disagreed with another, and none gave a wrong answer.

Per-family observations (wall seconds):

| Instance | kissat | cadical | ours-glucose | ours-luby |
|---|---:|---:|---:|---:|
| planted-n2000 (3 instances) | 0.05–0.49 | 0.68–0.73 | timeout ×3 | timeout ×3 |
| ksat-n250, slowest | 2.08 | 2.16 | 3.06 | 1.35 |
| php-h10 | 1.16 | 27.46 | 42.43 | 39.95 |
| tseitin-unsat-v80 | 2.53 | 12.28 | 1.09 | 4.79 |
| tseitin-unsat-v100 | 45.25 | timeout | 27.22 | timeout |

Proof checking cost more than solving for several UNSAT runs. The largest single drat-trim run was 171 s, on a kissat proof. Our largest maximum RSS was 82 MB.

## Interpretation

- **Correctness held** on all 116 runs, with every answer independently verified. This was the main purpose of the run.
- **The clearest weakness is planted 3-SAT, n = 2000.** Kissat and CaDiCaL solve it in under a second; we time out. Such instances fall quickly to local search and to rephasing with best/target phases, which both reference solvers have and we lack.
- **Random 3-SAT near the threshold is on par.** The families are small, so this is not evidence of competitiveness.
- **Pigeonhole** separates Kissat from both CDCL configurations by more than an order of magnitude. We have not attributed the cause; techniques we lack are the likely explanation [INFERENCE].
- **Tseitin results are noisy and not a win.** ours-glucose beat both references on v80 and v100, while ours-luby timed out on v100. The family is notoriously sensitive to search order. One run and one seed on a crafted family supports no claim. Any experiment on this family needs repeats across seeds or scrambles (`sat-testkit::transform::scramble`).
- **Glucose vs Luby restarts:** too few instances to choose; Glucose stays the default.

## Decision

Continue with research-directions C1. The first item is rephasing plus target/best phases, with a bounded local-search phase source as the control. Planted-n2000 serves as its smoke test. That same phase-import interface is where a GPU local-search adviser (G2) would connect.

Follow-ups:
- Add repeats and seed/scramble variation to the harness workflow for noisy families.
- Build a GBD-based dev/held-out set with industrial families before drawing further conclusions.
