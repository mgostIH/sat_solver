# sat_solver

An exploratory research SAT solver in Rust. It combines a conventional CDCL core with experiments in stronger reasoning, data layout and GPU assistance. Over time it is meant to serve as the incremental back end of concolic execution.

Status, 2026-11-22: a baseline CDCL solver (MiniSat/Glucose class) exists. Its output conventions are competition-compatible, it writes DRAT proofs, and it supports IPASIR-style assumptions. Supporting pieces are in place: a verification-first benchmark harness, pinned reference solvers, and a paper archive. GPU work hasn't started.

## Quick start

```sh
scripts/fetch-tools.sh          # kissat 4.0.4, cadical 3.1.0, drat-trim (pinned) -> tools/bin
scripts/fetch-papers.sh         # paper archive (gitignored PDFs, sha256-pinned in papers/manifest.tsv)
cargo build --release
cargo test --workspace

target/release/sat-gen php holes=9 > /tmp/php9.cnf
target/release/sat-solver /tmp/php9.cnf /tmp/php9.drat; echo "exit $?"   # s UNSATISFIABLE, exit 20
tools/bin/drat-trim /tmp/php9.cnf /tmp/php9.drat                         # s VERIFIED
```

`sat-solver --help` lists the options: restart policy, limits, proof format, `-n` (no model) and `-q` (no statistics).

## Layout

| Path | Contents |
|---|---|
| `crates/sat-types` | Literals, CNF, DIMACS I/O, solver-output parser, independent model checker |
| `crates/sat-cdcl` | CDCL solver library: 2WL with blocking literals, binary watches, 1UIP + block-UIP shrinking + recursive minimisation, VSIDS + phase saving, focused/stable mode switching, target/best phases, rephasing with a ProbSAT walk, Glucose/Luby/reluctant-doubling restarts, root subsumption/strengthening, learnt-clause vivification, three-tier LBD reduction, DRAT, assumptions; opt-in: failed-literal probing, equivalent-literal substitution, saved-position watch scans |
| `crates/sat-cli` | `sat-solver` binary |
| `crates/sat-testkit` | `sat-gen` generators, brute-force oracle, naive DRUP checker, metamorphic transforms |
| `crates/sat-bench` | `sat-bench` harness: supervised runs, model/proof verification, JSONL, PAR-2 summaries |
| `scripts/` | Tool fetching (pinned), dev-suite generation |
| `papers/` | PDFs, per-paper notes, BibTeX |
| `docs/literature/` | Literature overviews (start with `README.md`) |
| `docs/research-directions.md` | What we think is worth exploring, and how to evaluate it |
| `docs/experiments/` | Dated experiment notes with commands and results |
| `AGENTS.md` | Rules for agents (and humans): correctness gates, claims policy, conventions |

## Interfaces

- Input is DIMACS CNF, in strict mode by default. `--relaxed` accepts common deviations such as a header mismatch or the SATLIB `%` marker.
- Output follows the SAT Competition format: `s SATISFIABLE` / `s UNSATISFIABLE` / `s UNKNOWN`, `v` lines, and `c` comments. Exit codes are 10 for SAT, 20 for UNSAT, 0 for unknown and 1 for errors.
- Proofs are DRAT in binary (default) or text form, checkable with `drat-trim`.
- Learnt-clause vivification runs at scheduled restarts and can be disabled with `--no-vivify`; `--restart never` also disables scheduled inprocessing.
- `--watch-saved-position` enables experimental circular replacement scans for long clauses; it is off by default and changes the search trajectory.
- Library: `sat_cdcl::Solver` provides `add_clause`, `solve_with_assumptions`, `model`, `failed_assumptions`, plus limits and a terminate flag. These follow IPASIR semantics.
