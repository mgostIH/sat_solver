# Agent guide: sat_solver

Research SAT solver in Rust. We explore CPU CDCL techniques, GPU-assisted components and their combinations. Later, the solver will serve incremental queries from concolic execution. Several agents and models work here concurrently, so everyone follows the conventions below. Read `README.md` for the layout and `docs/research-directions.md` for the current agenda.

## Non-negotiables

1. **No unverified answers.** Every SAT answer is checked against the original input formula, which `sat-cli` and `sat-bench` both already do. Every UNSAT claim used as evidence comes from a run whose DRAT proof `drat-trim` verified, or is explicitly labelled `unsat_unchecked` (no proof checked) or `unsat_proof_inconclusive` (the checker timed out or could not run). Only `unsat_proof_failed` means drat-trim rejected the proof.
2. **No undefended performance claims.** See "Benchmarking and claims". A number without its setup is not a result.
3. **New inference must be provable.** Any change that derives or deletes clauses must emit proof lines that `drat-trim` accepts, or be explicitly off when proofs are requested. This covers learning, inprocessing, GPU-derived clauses and imported clauses. GPU and heuristic results are hints until the CPU validates them. Never add a "probably implied" clause as a permanent fact.
4. **Incremental soundness.** Assumptions are decisions, never root units. Anything learnt under assumptions must still be valid without them. Inprocessing must stay correct when clauses are added later. Compare against fresh solves.
5. **Preserve negative results.** A failed idea gets an experiment note, just like a successful one.

## Workspace

| Crate | Role | Notes |
|---|---|---|
| `sat-types` | `Var`/`Lit`, `Cnf`, DIMACS parse/write, solver-output parsing, `check_model`, `Status` | Trusted base. Keep it small and independent of any solver. |
| `sat-cdcl` | Baseline CDCL solver (`Solver`, `Config`) | Invariants are listed at the top of `src/solver.rs`. |
| `sat-cli` | `sat-solver` binary (competition I/O, exit codes 10/20/0, error 1) | Checks every model before printing it. |
| `sat-testkit` | Frozen RNG, generators, `sat-gen` binary, brute-force oracle, naive DRUP checker, metamorphic transforms | Must not depend on solver internals. |
| `sat-bench` | `run` / `race` / `summarize`: supervised runs, paired sequential races, verdicts, JSONL, PAR-2 | |

Add a crate when a real ownership or dependency boundary appears. A planned GPU crate (`sat-gpu`) must sit behind a cargo feature, so the default build needs no ROCm.

## Commands

```sh
cargo build --release                     # binaries in target/release/
cargo test --workspace                    # unit + differential + CLI tests (seconds)
cargo clippy --workspace --all-targets
cargo fmt --all                           # rustfmt.toml: width 120
scripts/fetch-tools.sh                    # pinned kissat, cadical, drat-trim -> tools/bin
scripts/gen-dev-suite.sh                  # regenerate benchmarks/generated/dev
scripts/fetch-gbd.sh benchmarks/sets/dev.tsv benchmarks/gbd/dev   # competition sets, see benchmarks/README.md
scripts/setup-worktree.sh [DIR]           # once per checkout/worktree: target/ on tmpfs, no sccache, shared .cache
target/release/sat-gen php holes=9 > /tmp/x.cnf
target/release/sat-solver /tmp/x.cnf /tmp/x.drat && tools/bin/drat-trim /tmp/x.cnf /tmp/x.drat
target/release/sat-bench run --solver 'ours=target/release/sat-solver {input} {proof}' \
  --solver 'kissat=tools/bin/kissat -q {input} {proof}' --instances DIR --timeout 60 \
  --proof-check --out runs/NAME.jsonl --tag NAME
target/release/sat-bench summarize runs/NAME.jsonl
```

Python is allowed only where it is clearly the better tool, for example plotting or reproducing a paper's reference code. Always run it via `uv` (`uv run`, `uv add`), never a global pip.

Keep bulk writes off the SSD:

- `scripts/setup-worktree.sh` makes `target/` a symlink into `/tmp` (tmpfs), turns off the global sccache wrapper for the checkout, and links a worktree's `.cache` to the main checkout's, so competition instances are decompressed only once.
- Proofs, CNF scratch and `perf record -o /tmp/... --max-size 512M` output go under `/tmp`. `sat-bench` keeps its proof files there already.
- `/tmp` holds about 46 GB, and DRAT proofs of industrial instances can reach several GB each. Leave `{proof}` out of exploratory timing runs (the harness then marks UNSAT answers as unchecked), and run proof-checked sweeps with fewer jobs.
- Only small results (JSONL, notes) belong in the repository or `runs/`.

## Correctness gates before committing solver changes

- `cargo test --workspace` passes. Its differential tests cover:
  - random tiny formulas against brute force, under eleven configurations, including reduction/GC stress and mode/rephase/walk stress (`phase_machinery_runs_on_small_formulas` checks that the latter really runs);
  - proofs checked by the independent naive DRUP checker;
  - assumption sessions with failed-set validation;
  - scrambled (renamed, permuted) formulas.
- A new feature gets a configuration in `configs()` in `crates/sat-cdcl/tests/differential.rs` that forces it to run often on tiny inputs. Code paths that only trigger after thousands of conflicts are otherwise untested.
- For changes to search, learning, deletion or inprocessing, also run a `sat-bench` sweep with `--proof-check` against kissat on the dev suite. The result must show zero wrong verdicts and zero disagreements; `summarize` exits nonzero otherwise.
- Bugs found by fuzzing get a minimized regression test.

## Benchmarking and claims

- Baselines are pinned in `scripts/fetch-tools.sh` and recorded in `tools/VERSIONS`. Changing a pin requires a note in `docs/experiments/`.
- Headline performance runs use `--jobs 1` on an otherwise idle machine.
  - Exploratory screening may use up to `--jobs 16` (one per physical core). Use `scripts/race.sh` for paired sequential races on `dev-race`; see `benchmarks/README.md`. Confirm promoted changes at 100 s on the incumbent's 20 s unsolved frontier. The older `scripts/ab.sh` comparisons are useful for fixed-budget reference measurements.
  - Run cadical 3.x with `--modelalllits=true`. By default it prints only some literals of its model, so the harness rejects many of its SAT answers.
  - `--jobs 32` (SMT) slows runs by up to 1.7×, unevenly, and is unsuitable for wall-time comparisons. See `docs/experiments/2026-11-22-concurrency.md`.
  - Tick-budgeted races (`BUDGET=ticks scripts/race.sh ...`) use deterministic solver work rather than wall time; wall timeout remains a safety limit. Include `--tick-limit {ticks}` in every arm and investigate reported wall timeouts. Tick scores do not establish equal wall-clock speed.
  - The two GPUs share the CPU, memory, PCIe and power with everything else.
- Report solved counts and PAR-2 (penalty 2×timeout for unsolved and wrong) for SAT, UNSAT and combined. Keep timeouts in the data, give the timeout, and state the instance families. Results from a family are not general results.
- **Compare equal resources.** A GPU-assisted result answers one question: given the same CPU, the same thread count and one consumer GPU that would otherwise sit idle, how much faster in wall-clock time is the solver than the CPU-only baseline?
  - The baseline is the same solver configuration without the GPU, on the same CPU with the same thread count. Also report the best CPU-only configuration at that thread count, so the GPU isn't credited for fixing a weak default.
  - Host threads that drive the GPU count toward the thread budget. Otherwise an extra CPU thread hides inside the "GPU gain".
  - The target is consumer hardware like this machine's RX 9070 XT, with ≤ 8 GB of VRAM in use. Datacenter GPUs are out of scope for claims.
  - The metric is wall-clock time: PAR-2 and solved counts. Energy and cost are not the criterion.
  - A k-thread portfolio is compared against k-thread baselines, never against one thread.
- **Avoid overfitting.**
  - `benchmarks/generated/dev` is a smoke suite: random and crafted instances only, no industrial structure.
  - Competition sets are described in `benchmarks/README.md`. Tune on `dev`/`dev-wide` only, and do not look at per-instance results on `heldout*` while developing.
  - The SAT Competition 2026 organisers flagged exactly this memorisation risk for LLM-generated solvers.
- Record everything in `docs/experiments/YYYY-MM-DD-slug.md`:
  - hypothesis; baseline; exact commands; commit (clean tree); hardware;
  - summary table; conclusion; continue/stop decision;
  - the path to the raw JSONL. Raw runs live in `runs/` (gitignored); copy small JSONL files you cite next to the note.
- GPU numbers report cold end-to-end time separately from warm and kernel-only times. They include transfers and validation, give peak VRAM in bytes, and use at most 8 GB of VRAM (the 16 GB cards are not a licence to exceed it).

## Code conventions

- Keep the hot path (propagation, analysis) concrete and allocation-free. Put abstractions at policy boundaries: branching, restarts, inprocessing passes, GPU jobs.
- `unsafe` only with a `// SAFETY:` justification and a test that exercises the path. Prefer `debug_assert!` for invariants. Tests run with debug assertions at opt-level 2.
- Keep one statement per line and functions that read top to bottom. Dense one-liners slow down every later reviewer.
- Deterministic by default: no wall-clock-dependent decisions in search, and seeds are recorded.
- `sat-testkit`'s `Rng` output is frozen (it has a test). Generated instances are named by (family, params, seed).

## Working alongside other agents

- Use one git worktree per feature (`git worktree add ../sat_solver-<feature> -b <feature>`, then `scripts/setup-worktree.sh ../sat_solver-<feature>`) so concurrent agents do not edit the same checkout. Remove the worktree once it is merged. Commit small and coherent changes, and do not reformat or "fix" code outside your task.
- Major features and any change to proof logging, clause deletion or incrementality get an adversarial review (a reviewer agent) before merge. Give the reviewer the invariants to attack.
- Research branches start with a short plan in `docs/experiments/`: hypothesis, baseline, budget, correctness argument, stop criterion.

## Papers

- Run `scripts/fetch-papers.sh` to download the PDFs into `papers/<YYYY-firstauthor-keyword>.pdf`. They are gitignored and pinned by sha256 in `papers/manifest.tsv`. New papers need a manifest row.
- Notes are in `papers/notes/<slug>.md`, with the sections Citation, Problem, Method, Claims, Evidence & setup, Limitations, Relevance, Reproduction idea. BibTeX is in `papers/bib/{cpu,gpu}.bib`.
- Overviews are in `docs/literature/README.md` (start here), `cpu.md` and `gpu.md`. Notes separate the authors' claims from verified facts. Mark anything not read as `[unverified]` and your own extrapolation as `[INFERENCE]`.
- Never bypass paywalls, and never commit PDFs: most aren't ours to redistribute. List unobtainable papers in `papers/README.md` so the user can fetch them.

## Environment

The machine has a Ryzen 9 9950X (16C/32T), 96 GB RAM, and 2× RX 9070 XT (gfx1201, RDNA4, 16 GB) on Fedora. Installed GPU tooling:
- ROCm/HIP 7.2 under `/usr/bin/hipcc` and `/usr/lib64/rocm`;
- AMD Loom via `uvx --from hrx-loom ...`; prior experience is in `~/Desktop/Coding/loom_test/REPORT.md`;
- Rust ROCm/Vulkan experiments in `~/Desktop/Coding/Rust/ROCm_test/ASSESSMENT.md`.

`sudo` does not work; use `run0` (see the user-level AGENTS.md).
