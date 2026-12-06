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
| `crates/sat-cli` | `sat-solver` binary; `sat-solver smt` runs SMT-LIB2 scripts on `sat-smt` |
| `crates/sat-smt` | Word-level `QF_AUFBV` and `QF_FP` solver over `sat-cdcl`: hash-consed terms with simplifying constructors (SMT-LIB2 total semantics, known bits and intervals, static read-over-write), first-class ROM tables, gate-level bit-blasting with lazy arrays, extensionality, uninterpreted functions and lazy wide dividers (congruence lemmas first), IEEE-754 floating point (exact soft-float evaluator, special-value domain, SymFPU-style circuits, SMT-LIB2's unspecified results as functions), an exhaustive CPU word evaluator for small input domains, validated models, UNSAT certificates by kind, deterministic tick and gate limits that answer `unknown`, and an SMT-LIB2 front end. Used by the sibling `custom_ir` workspace in place of Z3 |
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
- Search and inprocessing ablations include `--no-lucky`, `--no-factor`, `--no-eliminate`, `--no-probe`, `--no-substitute`, `--no-congruence`, `--no-reduce-kissat`, `--no-eager-subsume`, `--no-focused-vmtf`, `--no-kissat-restarts`, `--no-vivify`, `--no-subsume`, `--no-shrink`, and `--no-bump-reasons`. `--baseline` starts from the plain engine. `--restart never` also disables scheduled inprocessing. Learnt clauses are reduced by kissat's rules since 2026-11-24 (a five-bit use counter: tier 1 kept while used in the last 31 reductions, tier 2 for two; reductions 1,000·√n conflicts apart; 50% of the candidates removed at first, growing towards 90%); `--reduce-kissat-used`, `--reduce-sqrt-interval` and `--reduce-fraction-growth` select single rules from `--baseline`.
- `--randec` (focused random-decision sequences), `--sweep` (SAT sweeping) and `--watch-saved-position` are experimental and off by default, as are three phase rules taken from Kissat: `--focused-phase-cycle` (constant decision phases in two of every eight focused intervals), `--rephase-stable-only` and `--walk-from-decision-phases`. Lucky attempts are bounded, and skipped for assumptions, deterministic tick limits, pending root propagation and active elimination records.
- `--retain-satisfied-watch` tests CaDiCaL's policy for a true replacement literal: keep the existing watch and use that literal as its blocker if backtracking cannot undo it before the falsification. It is off by default and does not affect bounded lucky attempts.
- `--binary-minimize` resolves short learnt clauses against binaries containing their asserting literal. Off by default: five permutations of one Costas array favored it, but it slowed the tiling and Model RB controls and added no mixed-panel solves. [Direct CNF measurements](docs/experiments/2026-11-24-cnf-hour.md).
- `--cut-sweep off|always|auto` controls the bounded, proof-producing three-leaf pass over signed two-input AND gates before variable elimination. The default `auto` admits circuits by recognized output density; `always` skips that density check. `--cut-sweep off` restores the previous default without disabling ordinary gate congruence; `--baseline` and `--no-congruence` disable automatic cuts. [Promotion evidence](docs/experiments/2026-11-25-three-first-cuts.md).
- Library: `sat_cdcl::Solver` provides `add_clause`, `solve_with_assumptions`, `model`, `failed_assumptions`, plus limits and a terminate flag. These follow IPASIR semantics.
  Rust configurations that disable gate congruence must also set `cut_sweep: CutSweep::Off`.
- `sat-solver smt [FILE]` reads an SMT-LIB2 script (`QF_AUFBV`, `QF_FP`, `QF_BVFP`, `QF_ABVFP`, `QF_AUFBVFP` and their sub-logics, without `fp.rem` or real-valued conversions; floating-point formats up to 30 exponent and 16,381 significand bits; stdin without `FILE`) and prints responses as the script asks; `--tick-limit` bounds each `check-sat` and answers `unknown` when reached. `--prop-steps N` bounds the word-level propagation probe that runs before bit-blasting (default 64, `0` disables it); the probe never answers `unsat`. Exit status 0 when the script ran to completion, 1 on parse, sort or I/O errors. Its UNSAT answers carry no checked proof. [Corpus comparison with Z3](docs/experiments/2026-12-04-sat-smt-custom-ir-corpus.md); [round 2 division work on the same corpus](docs/experiments/2026-12-04-sat-smt-round2-division.md); [round 3 division facts, lazy products and QF_FP](docs/experiments/2026-12-05-sat-smt-round3.md); [round 4 term limit, offset products and the propagation probe](docs/experiments/2026-12-05-sat-smt-round4.md); [round 5 division bridge for the multiplicative invariant](docs/experiments/2026-12-06-sat-smt-round5.md); [round 6 shared borrow for paired comparisons](docs/experiments/2026-12-06-sat-smt-round6.md).

### Optional direct-CNF counting

For assignment, matching or exact-cover encodings, try the proof-producing counter before CDCL. It reads ordinary DIMACS, not a named problem format. On a miss it executes the unchanged host; models must satisfy the entire original CNF. Give it a fresh proof path in a private directory.

```sh
uv run --no-project scripts/cnf-hall.py --modular --host "$PWD/target/release/sat-solver" INPUT.cnf /tmp/new.drat
# If exit code 20: independently verify against INPUT.cnf.
target/release/sat-bench check-proof INPUT.cnf /tmp/new.drat
```

`scripts/cnf-mod3.py --linear --host HOST INPUT PROOF` also tries arbitrary overlapping signed exactly-one equations over GF(3). Neither wrapper is the default. A [native counting prefilter](docs/experiments/cnf-hour-router.md) avoids Python startup on ordinary misses; a [VeriPB certificate producer](docs/experiments/cnf-hour-pb.md) is available for consumers accepting arithmetic rather than clausal proofs. [Evidence and limits](docs/experiments/2026-11-24-cnf-hour.md).

### Optional single-worker portfolio

The portfolio uses a native prefilter to send pure parity to a checked model/proof path and counting hints to the original-CNF certificate engine. Everything else runs the same Rust host. On a **3-second development screen** it decided 362/550 case-orders versus 350/349 for two identical hosts, with 5.3–5.5% lower PAR-2. All models and all selected/new UNSAT proof obligations checked. This was not the long default-promotion gate; gains were concentrated in a few families. [Protocol, results, proof coverage and limitations](docs/experiments/cnf-plus-combined.md).

On Linux, with `cc`, `make`, `git`, `unzip`, and `uv`, the following builds an isolated directory. The script checks the dense archive SHA-256 and exports only the pinned PGPBS revision, not modifications to its checkout. No Cargo feature, system installation, or network access is needed by the builder itself.

```sh
cargo build --release -p sat-cli -p sat-bench
curl -fL https://zenodo.org/api/records/24443907/files/dense-solver-v0.0.4.zip/content -o /tmp/dense-0.0.4.zip
git init -q /tmp/pgpbs-src
git -C /tmp/pgpbs-src fetch --depth 1 https://github.com/rebryant/pgpbs-artifact 15e66b90873061e80cbb1c908a38b511c49f71e8
scripts/build-cnf-portfolio.sh /tmp/dense-0.0.4.zip /tmp/pgpbs-src target/release/sat-solver /tmp/cnf-portfolio
/tmp/cnf-portfolio/sat-portfolio INPUT.cnf /tmp/fresh-portfolio.drat
# Exit 20: verify the artifact on the same input, or use sat-bench run --proof-check.
target/release/sat-bench check-proof INPUT.cnf /tmp/fresh-portfolio.drat
```

For the standalone, polarity-independent capacity path with **no external detector**, run `uv run --no-project scripts/cnf-hint.py --discover --host "$PWD/target/release/sat-solver" INPUT.cnf FRESH.drat`. [Independent register-allocation transfer](docs/experiments/cnf-plus-allocation.md). Both interfaces are one-shot; do not use their prepasses for incremental assumptions.
