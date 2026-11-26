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
| `sat-ipasir` | IPASIR v1 C ABI over `sat-cdcl`; `ipasir-replay` binary for `.icnf` query streams | Maps the user's variable numbers to dense internal ones; exported learnt clauses never contain internal extension variables. |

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
target/release/sat-solver /tmp/x.cnf /tmp/x.drat; echo "exit $?"  # require UNSAT, exit 20
target/release/sat-bench check-proof /tmp/x.cnf /tmp/x.drat
target/release/sat-bench run --solver 'ours=target/release/sat-solver {input} {proof}' \
  --solver 'kissat=tools/bin/kissat -q {input} {proof}' --instances DIR --timeout 60 \
  --proof-check --out runs/NAME.jsonl --tag NAME
target/release/sat-bench summarize runs/NAME.jsonl
```

Raw drat-trim on the original input is not accepted as evidence: it can parse a different formula than the project parser.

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
  - Solver processes run with glibc's huge-page tunable (`GLIBC_TUNABLES=glibc.malloc.hugetlb=1`): `sat-bench` sets it for every solver command it starts and writes what it set into each record (`launch_glibc_tunables`), and `sat-solver` restarts itself with it when started by hand. The search is unchanged and large instances take 6% to 7% less wall time (`docs/experiments/2026-11-26-spectral-uses.md`, section M). `--no-huge-pages` switches it off in either program, also inside a `--solver` template. Wall times are comparable only between records with the same `launch_glibc_tunables`; `screen-compare.py --wall`, `sat-bench confirm` and wall races refuse to pair others, and a race does not reuse cached incumbent runs without the field. Records from before 2026-11-26 lack it: the harness set nothing then. Tick comparisons are unaffected. A program that links the IPASIR library has to set the variable itself. To see what the kernel granted: `grep AnonHugePages /proc/<pid>/smaps_rollup`.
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

## Promoting defaults (since the 2026-11-23 review)

The reasons are in `docs/experiments/2026-11-23-project-review.md`. CPU time buys understanding first; a benchmark number is a by-product.

- **Two evidence classes.**
  - *Parity*: a technique that kissat or CaDiCaL already ships. Promote on mechanism parity, verified proofs and the non-inferiority gate below. No superiority test and no held-out data.
  - *Novel*: a claim about something the references lack. Compare against kissat and CaDiCaL on instances they do not solve, with the full protocol in `benchmarks/README.md`. Held-out sets are opened only for these and for milestones.
- **Mechanism before measurement.** A feature note starts with a counter table against the reference solver on at least three named instances (for example eliminated variables, equivalences found, restarts, propagations per conflict). A race lost by an implementation whose counters are far from the reference says nothing about the technique. The same holds for screens: a screen's pre-registration cites the counter table or code difference that motivates each arm. A parameter value is not screened because the reference uses it (2026-11-24: kissat's elimination effort value cost a screen and was the wrong lever; per-round tracing found the real one, rounds skipped for a budget measured in the wrong unit).
- **Compare counters at the same point.** Compare two solvers' counters at the same conflict count (or the same tick count), never one run's end-of-run counter with the other's at a fixed horizon.
- **Check the premise first, on copies.** Before diagnosing or building anything from an observation ("family F needs feature X", "the reference loses instance I without Y"), rerun that observation on five renamed copies of the named instances. It takes minutes. On 2026-11-23 a vivification branch and a "10× effort" lead, several agent-hours together, rested on observations that held only for the original variable order.
- **Find mechanisms by ablating the reference.** Switch the reference solver's features off one at a time on the named instance until it behaves like ours, compare counters, and read its code against ours at the point of divergence. Every finding of 2026-11-23 that held up came this way (congruence, the constant-phase focused intervals, the sweeping mini-solver's phases); none came from racing a tweak.
- **Know what a run count can show.** On `dev-race` at 20 s: the same binary twice on one copy differs in about 1 status; a change that only perturbs the search flips about 20 instances per copy, net standard deviation about 4.5. So a gain of five per copy needs about four copies, two or three per copy needs thirteen or more, and two copies only suffice for additions that lose almost nothing. Of the 292 instances the default solves 223 on every run and 21 on none.
- **Do not rerun what is already known.** Screen with tick budgets: one `sat-bench run` per renamed copy under the lock, `--tick-limit` in every arm, analysed once at the end with `uv run scripts/screen-compare.py`. The outcome is deterministic, so the incumbent's cells on a copy are reused for every later arm of the same binary, or of a binary shown to search identically with its new switch off; the script refuses to pair cells whose binary sha256 or command differ. Three arms on four copies of `dev-race` take about 25 minutes at 13 jobs. Wall-clock runs are for gates only. (The adaptive `sat-bench explore` on branch `Explore` was shelved on 2026-11-24 after three review rounds.)
- **Measure the prize before building.** If the reference has the feature, switch it off there first and see what it is worth on copies. Chronological backtracking cost about 570 lines before that was done properly, and was worth nothing measurable.
- **Non-inferiority gate for a new default.** One locked run each on `dev-race` (20 s, four copies) and `dev-confirm` (100 s, two copies), incumbent arm run twice, **on renamed copies** (see the next rule); analyse with `uv run scripts/screen-compare.py --wall`:
  - solved count: a set fails if the candidate is significantly worse there (one-sided sign test on that set's discordant pairs, p < 0.10), and the net over both sets together must not be negative. A plain "not lower" has no margin: on `dev-confirm`'s 144 instance-copies a change that only perturbs the search flips about 17, so a candidate with no effect failed that line about half the time (gate G1, 2026-11-24: −1 on 8 gained against 9 lost). Per-copy counts are reported, not a veto (with four copies, requiring every copy to be non-negative rejects a true gain of 2.5 per copy about three times in four); family changes are reported and investigated (see "Report family flips" below), not a veto;
  - geometric-mean time ratio on commonly solved instances ≤ 1.10, for SAT and UNSAT separately, wherever at least 50 instances are commonly solved; with fewer (SAT run times are heavy-tailed: 13 instances gave 2.7 on a branch that improved every other measure) pooled PAR-2 per status at most 1.05 times the incumbent's, with the twin arms' ratio reported next to it;
  - the unlabelled GBD bucket (`unknown`) is not a family; an UNSAT instance the incumbent solves and the candidate does not is named in the note and diagnosed afterwards;
  - every UNSAT answer the candidate reaches in under 3 s on `dev-race` proof-checked (`--proof-check --proof-timeout 600`: at 120 s a few large instances come back inconclusive and need a second pass), plus the usual correctness gates;
  - the `dev-confirm` part runs only for arms that pass the `dev-race` part; the rule says so before the run.
- **Gate on renamed copies, pooled, not on one variable order.** One order is one draw: on 2026-11-23 the same binary solved 255 of 292 `dev-race` instances in the original order and 242 and 251 on two renamed copies, and 38 instances (31 SAT) changed status across the three; kissat went from 291 to 265 and 266. The original order also favours the incumbent, which was promoted on it. Generate at least two copies per set with `sat-scramble <file> seed=N` (polarities kept) using seeds chosen after the candidate is frozen, record the seeds, pool the copies, and report gains and losses per copy: a difference that changes sign between copies is noise. Report the original order as a separate number. Use renamed copies, not `--seed`, whenever repetitions are needed: the seed does not change short runs of this solver.
- **Fix the rule before the run.** The note states sets, copies, arms, limits and criteria before results exist. An amendment found necessary afterwards applies to later runs; the run at hand is reported against the rule it started with.
- **Proof lane.** A change to an inference rule is tested with proofs on inputs built by hand for that rule's degenerate shapes (repeated, complementary, constant and aliased inputs; every size the rule supports), with the pass counters asserted so a skipped rule cannot pass. Random volume does not replace this: 486 checked proofs and 1,232 miters missed a two-pair XOR cancellation that a seven-variable formula exposes.
- **Report family flips, do not veto on them by default.** List every family whose solved count changes by three or more and look at its instances across copies. Pooled statistics hide whole-family effects, but a search change flips about 20 instances per copy at random, so a per-family or per-status veto line needs its own evidence of being outside noise (the family moves the same way on every copy, or a named mechanism). On 2026-11-23 two gates failed on such lines for a change with 32 gains against 10 losses over six copies.
- **Ablate from the full configuration.** Features interact. Screen a feature as leave-one-out from everything-on, as well as add-one to the default.
- **Multi-process runs go through the machine queue:** `scripts/queue.sh add PRIORITY NAME COMMAND...` (1 gate, 2 screen, 3 diagnosis), one job per copy of one set (about 20 minutes at most), and `scripts/queue.sh run` started once to work through it. Jobs run one at a time in priority order, each holding `/tmp/sat-machine.lock`; do not race for the lock with separate `flock` loops (2026-11-24: three such loops ran in arbitrary order, a 13-minute screen took 80 minutes and a gate verdict came two hours late). `scripts/race.sh` and `scripts/ab.sh` take the lock themselves above one job; queue them like any other command. Without the lock an agent runs one solver process at a time. While other agents are active, locked runs use `--jobs 13` so that three single processes still have a core each: on 2026-11-23 three agents with four unlocked processes each slowed a 16-job locked run by 1.25 to 1.29 times and cost its default arm 9 of 292 instances. Absolute counts are comparable only within one invocation. Run the incumbent arm twice in the same invocation, on every set of the gate: the twins may differ in at most two statuses per copy, each within 2 s of the limit, otherwise the run is invalid. Give every criterion a tolerance and report the twins' value next to it; "not worse" without a margin fails on noise. Gates are judged by `uv run scripts/screen-compare.py --gate`, which encodes these lines, not by criteria written anew for each run.
- **Diagnosis does not wait for long gates.** When a gate holds the machine for more than an hour, enqueue its copies and the agents' short diagnosis jobs (at most 15 minutes each) alternately at the same priority, so the runner serves them in that order: the gate is delayed by a few percent and the diagnosis is not delayed by the whole gate (2026-11-24: an agent's premise ran one process at a time for 1 h 45 min because its queue jobs were held back behind gate G2).
- **A queue job fills the machine.** It holds the lock for all 16 cores, so it runs one `sat-bench` invocation with `--jobs 13` over a directory holding every instance and copy it needs (symlinks), not one job per instance with a few processes (2026-11-24: ten five-process jobs would have held the lock for 20 minutes for work that fits in five). Single-instance traces of a few minutes run unlocked, one process at a time.
- **Do not review what is cheaper to run.** An experiment on dev data under one machine-hour needs a hypothesis and a stop criterion, not a design review.
- **Prototype novel techniques on a strong host first** when that is cheaper: a CNF preprocessor in front of kissat, CaDiCaL's IPASIR-UP, or a patch to `tools/src/kissat`. Port what works.

## Code conventions

- Keep the hot path (propagation, analysis) concrete and allocation-free. Put abstractions at policy boundaries: branching, restarts, inprocessing passes, GPU jobs.
- `unsafe` only with a `// SAFETY:` justification and a test that exercises the path. Prefer `debug_assert!` for invariants. Tests run with debug assertions at opt-level 2.
- Keep one statement per line and functions that read top to bottom. Dense one-liners slow down every later reviewer.
- Deterministic by default: no wall-clock-dependent decisions in search, and seeds are recorded.
- `sat-testkit`'s `Rng` output is frozen (it has a test). Generated instances are named by (family, params, seed).

## Working alongside other agents

- Use one git worktree per feature (`git worktree add ../sat_solver-<feature> -b <feature>`, then `scripts/setup-worktree.sh ../sat_solver-<feature>`) so concurrent agents do not edit the same checkout. Remove the worktree once it is merged. Commit small and coherent changes, and do not reformat or "fix" code outside your task.
- One directing agent owns the plan and the merges to main. It runs at most three task subagents at a time (raised from two by the user on 2026-11-23; reviewers do not count).
- Every code change gets a reviewer agent before it is committed to main, and so does any complex approach before it is built. For changes to proof logging, clause deletion, inprocessing or incrementality the review is adversarial: give the reviewer the invariants to attack.
- The director appends what it did, and why, to a dated progress log in `docs/experiments/`.
- Research branches start with a short plan in `docs/experiments/`: hypothesis, baseline, budget, correctness argument, stop criterion.
- What worked and what did not when directing subagents (2026-11-23):
  - **Give a diagnosis task a method, a stop criterion and a time box**, not a goal. "Find why we lose family F" came back empty in ten minutes; the same agent with "windowed statistics for both solvers at these milestones, name the first column that diverges, then intervene on each difference" produced results.
  - **Agents stop early and leave the checks to you.** Read the note, not the summary; send the agent back with what is missing. Verify yourself anything you will build on: one agent measured a row on a different file than its label, another benchmarked a stale binary.
  - **Tell agents exactly which binary and which files.** Never the main checkout's `target/release`; pinned copies under `/tmp/review-bins/<name>-<commit>` with the sha256 stated; instance pairings checked against the manifest.
  - **Agents share the machine.** One unlocked solver process each, everything else through the machine lock; otherwise they inflate each other's and the director's timings.
  - **Delegate breadth, keep depth.** Agents are good at running an ablation table, building tooling and attacking invariants as reviewers. The decisive steps of the day (reading the reference's code against ours, deciding what an agent's table means) were the director's, and solver-core changes are the director's by the user's instruction.
  - **A reviewer's findings go back to the author with a numbered list, and the fixes get a second review** before the merge. The first review of a 1,400-line tool found six blockers; the second found five of the fixes incomplete.
  - **Close out every agent result the same day**: merge its note (negative results too), remove its worktree, record in the log what is established and what is only claimed.
  - **A time box is a minimum effort, not only a limit** (2026-11-24: one agent stopped after 20 of 150 minutes, another after 50 claiming it had been told to stop). Say in the brief: stop early only when the stop criterion is met; otherwise use the box and end with what is left undone.
  - **The director keeps a work list that needs no machine time** (code reading, the next change, reviews of agent notes) at the top of the day's log and works on it while runs and agents go, instead of waiting.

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
