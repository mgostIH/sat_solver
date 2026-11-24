# sat_solver

An exploratory research SAT solver in Rust. It combines a conventional CDCL core with experiments in stronger reasoning, data layout and GPU assistance. Over time it is meant to serve as the incremental back end of concolic execution.

Status, 2026-11-23: a CDCL solver with Kissat-style search and inprocessing. On the kissat-selected `dev-race` set at 20 s it solves about as many instances as CaDiCaL 3.1.0 and fewer than Kissat 4.0.4 (numbers and caveats in `docs/experiments/2026-11-23-project-review.md`). Its output conventions are competition-compatible, it writes DRAT proofs, and it supports IPASIR-style assumptions. Supporting pieces are in place: a verification-first benchmark harness, pinned reference solvers, and a paper archive. Work on techniques the reference solvers lack has just started; GPU work hasn't.

## Quick start

```sh
scripts/fetch-tools.sh          # kissat 4.0.4, cadical 3.1.0, drat-trim (pinned) -> tools/bin
scripts/fetch-papers.sh         # paper archive (gitignored PDFs, sha256-pinned in papers/manifest.tsv)
cargo build --release
cargo test --workspace

target/release/sat-gen php holes=9 > /tmp/php9.cnf
target/release/sat-solver /tmp/php9.cnf /tmp/php9.drat; echo "exit $?"   # s UNSATISFIABLE, exit 20
target/release/sat-bench check-proof /tmp/php9.cnf /tmp/php9.drat       # verified
```

Raw drat-trim on the original input is not accepted as evidence: it can parse a different formula than the project parser.

`sat-solver --help` lists the options: restart policy, limits, proof format, `-n` (no model) and `-q` (no statistics).

## Layout

| Path | Contents |
|---|---|
| `crates/sat-types` | Literals, CNF, DIMACS I/O, solver-output parser, independent model checker |
| `crates/sat-cdcl` | CDCL solver library. Search: 2WL with blocking literals, binary watches, 1UIP + block-UIP shrinking + recursive minimisation, VMTF in focused mode and VSIDS in stable mode, reason-side bumping, mode switching, target/best phases, rephasing with a ProbSAT walk, Kissat-style focused restarts with trail reuse and reluctant doubling in stable mode, three-tier LBD reduction, lucky phases before search. Inprocessing: subsumption/strengthening, eager subsumption of recent learnt clauses, learnt-clause vivification, failed-literal probing, equivalent-literal substitution, gate congruence closure for AND/XOR/ITE, bounded variable elimination, structured bounded variable addition (factoring). DRAT, assumptions, terminate and learnt-clause callbacks. Opt-in: SAT sweeping, saved-position watch scans, random decision sequences (`--randec`) |
| `crates/sat-cli` | `sat-solver` binary |
| `crates/sat-ipasir` | IPASIR v1 C ABI (`ipasir.h`, static/dynamic library) over `sat-cdcl`, and `ipasir-replay` for incremental `.icnf` query streams |
| `crates/sat-testkit` | `sat-gen` generators, brute-force oracle, naive DRUP checker, metamorphic transforms |
| `crates/sat-bench` | `sat-bench` harness: supervised runs, paired races, model/proof verification, JSONL, PAR-2 summaries |
| `scripts/` | Tool fetching (pinned), benchmark-set selection, race and A/B wrappers |
| `papers/` | PDFs, per-paper notes, BibTeX |
| `docs/literature/` | Literature overviews (start with `README.md`) |
| `docs/research-directions.md` | What we think is worth exploring, and how to evaluate it |
| `docs/experiments/` | Dated experiment notes with commands and results |
| `AGENTS.md` | Rules for agents (and humans): correctness gates, claims policy, conventions |

## Interfaces

- Input is DIMACS CNF, in strict mode by default. `--relaxed` accepts common deviations such as a header mismatch or the SATLIB `%` marker.
- Output follows the SAT Competition format: `s SATISFIABLE` / `s UNSATISFIABLE` / `s UNKNOWN`, `v` lines, and `c` comments. Exit codes are 10 for SAT, 20 for UNSAT, 0 for unknown and 1 for errors.
- Proofs are DRAT in binary (default) or text form, checkable with `drat-trim`.
- Every technique in the default configuration has a `--no-…` switch (`--no-lucky`, `--no-factor`, `--no-eliminate`, `--no-probe`, `--no-substitute`, `--no-congruence`, `--no-reduce-kissat`, `--no-eager-subsume`, `--no-focused-vmtf`, `--no-kissat-restarts`, `--no-vivify`, `--no-subsume`, `--no-shrink`, `--no-bump-reasons`). `--baseline` starts from the plain engine without lucky and the nine promoted techniques. `--restart never` also disables scheduled inprocessing. Learnt clauses are reduced by kissat's rules since 2026-11-24 (a five-bit use counter: tier 1 kept while used in the last 31 reductions, tier 2 for two; reductions 1,000·√n conflicts apart; 50% of the candidates removed at first, growing towards 90%); `--reduce-kissat-used`, `--reduce-sqrt-interval` and `--reduce-fraction-growth` select single rules from `--baseline`.
- `--randec` (focused random-decision sequences), `--sweep` (SAT sweeping) and `--watch-saved-position` are experimental and off by default, as are three phase rules taken from Kissat: `--focused-phase-cycle` (constant decision phases in two of every eight focused intervals), `--rephase-stable-only` and `--walk-from-decision-phases`. Lucky attempts are bounded, and skipped for assumptions, deterministic tick limits, pending root propagation and active elimination records.
- `--retain-satisfied-watch` tests CaDiCaL's policy for a true replacement literal: keep the existing watch and use that literal as its blocker if backtracking cannot undo it before the falsification. It is off by default and does not affect bounded lucky attempts.
- `--binary-minimize` resolves short learnt clauses against binaries containing their asserting literal. Off by default: five permutations of one Costas array favored it, but it slowed the tiling and Model RB controls and added no mixed-panel solves. [Direct CNF measurements](docs/experiments/2026-11-24-cnf-hour.md).
- Library: `sat_cdcl::Solver` provides `add_clause`, `solve_with_assumptions`, `model`, `failed_assumptions`, plus limits and a terminate flag. These follow IPASIR semantics.

### Optional direct-CNF counting

For assignment, matching or exact-cover encodings, try the proof-producing counter before CDCL. It reads ordinary DIMACS, not a named problem format. On a miss it executes the unchanged host; models must satisfy the entire original CNF. Give it a fresh proof path in a private directory.

```sh
uv run --no-project scripts/cnf-hall.py --modular --host "$PWD/target/release/sat-solver" INPUT.cnf /tmp/new.drat
# If exit code 20: independently verify against INPUT.cnf.
target/release/sat-bench check-proof INPUT.cnf /tmp/new.drat
```

`scripts/cnf-mod3.py --linear --host HOST INPUT PROOF` also tries arbitrary overlapping signed exactly-one equations over GF(3). Neither wrapper is the default. A [native counting prefilter](docs/experiments/cnf-hour-router.md) avoids Python startup on ordinary misses; a [VeriPB certificate producer](docs/experiments/cnf-hour-pb.md) is available for consumers accepting arithmetic rather than clausal proofs. [Evidence and limits](docs/experiments/2026-11-24-cnf-hour.md).
