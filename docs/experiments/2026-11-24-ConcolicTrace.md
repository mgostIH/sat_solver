# Incremental SAT traces from symbolic execution

## Plan

**Hypothesis.** Genuine path-feasibility traffic from a symbolic executor will expose clause growth and assumption lifetimes absent from the fixed-formula IPASIR application traces. Capture complete ordered SAT calls, not just independent CNF snapshots. Seek two benign workloads of different character, each with at least 100 solves if available; measure rather than assume that either character exercises different solver costs.

**Baseline and budget.** Use a pinned release build of main (`58d41b366e46d8665bcaffb1687f57e2237ddbc0`) and the repository's CaDiCaL rel-3.1.0 and Kissat rel-4.0.4 pins. Survey for up to 30 minutes within the two-hour minimum effort; use user-space dependencies, at most four build jobs, one solver at a time unless scheduled through the machine queue. Put builds, logs and downloads in `/tmp/ConcolicTrace`.

**Checks and stop criteria.** Inspect how the incremental SMT frontend scopes clauses and assumptions, and ensure no skipped solver operation changes the meaning of replay. Re-run capture to check for deterministic ICNF, verify every replayed SAT model and verify UNSAT failed cores from fresh Kissat proofs with `scripts/verify-ipasir-trace.py`, and compare full ordered status sequences to the capture and both timing arms. Record first/final sizes, growth, assumption counts, and paired total and per-query timings; treat unlocked timing as descriptive. Finish once the two full traces and reproduction procedure have been validated and the effort floor is met, or report a precise root-only prerequisite if no pipeline is feasible.

## Pipeline survey

Ranked by fidelity to an existing incremental stream, then setup effort and ability to redistribute the derived trace:

| Rank | Pipeline | Realism and incrementality | Effort without root | Licensing |
|---:|---|---|---|---|
| 1 | [VectorCAST incremental SMT-LIB sessions](https://explore.smt-lib.org/family/46.html) → [Bitwuzla](https://github.com/bitwuzla/bitwuzla/releases/tag/0.11.0) → CaDiCaL native API capture | Published industrial symbolic unit-test generator workloads. Submission documents Z3 `smtlib2_log` capturing all interactions, including push/pop. Keeps the commands and their order; the SAT encoding is Bitwuzla's, not Z3's. | Official [logic archives](https://zenodo.org/records/15493096) and a Linux wheel; a two-query smoke input produced one native CaDiCaL stream without a rebuild. | Inputs CC BY 4.0; Bitwuzla and CaDiCaL MIT. Credit the contributor and label the encoding changes. |
| 2 | Live [KLEE](https://klee-se.org/releases/docs/v3.3/getting-started/) → [SMT-LIB query log](https://klee-se.org/docs/solver-chain/) → Bitwuzla/Boolector | Can select named benign programs, but the log is of independent KLEE queries; a shared-prefix adapter would impose its own incrementality. KLEE's published [Liew-KLEE family](https://explore.smt-lib.org/family/48.html) is likewise split into individual queries. | Needs a matched LLVM toolchain and solver/runtime build or container, plus explicit query-to-session conversion. | KLEE [UIUC/NCSA](https://github.com/klee/klee/blob/master/LICENSE.TXT); Bitwuzla and [Boolector](https://github.com/Boolector/boolector/blob/master/COPYING) MIT. Boolector lacks the floating-point theory these selected records need. |
| 3 | [SAGE/Sage2](https://explore.smt-lib.org/family/233.html) QF_BV inputs → Bitwuzla/Boolector or [STP](https://stp.github.io/stp/incremental-solving.html) | Genuine concolic predicates, but the catalog's SAGE inputs are non-incremental. Grouping single queries into a session would not recover a documented assertion-stack history. | Easy to bit-blast individually, not a drop-in incremental workload. | Check benchmark metadata per file; STP's license is [MIT](https://github.com/stp/stp/blob/master/LICENSE). |
| 4 | Native incremental SAT apps with the [existing IPASIR shim](2026-11-23-IncrTraces.md) | Direct ICNF but the known clients solve backbone and essentials, not symbolic-execution path queries. No direct ICNF-emitting symbolic engine was identified in this survey. | Already supported. | Existing project and upstream licenses; not a provenance substitute. |

Select VectorCAST: it offers native incremental sessions without substituting a query order or hand-constructing a common prefix. Use separate market directories (distinct input programs), and screen for complete sessions with at least 100 checks and manageable input size. A trace is accepted only if a full frontend replay exits successfully, the native stream converts without unsupported operations, and every backend solve is independently verified.

## Capture

Unmodified inputs from [SMT-LIB's 2025-05-22 incremental release](https://doi.org/10.5281/zenodo.15493096), archive `QF_ABVFP.tar.zst`. The source is Andrew V. Jones's 2021-02-11 submission, generated with VectorCAST 2020sp6 / ATG 2.0c-pre. The `.icnf` and capture CSV files here are adaptations (new SAT encoding and serialization) of those benchmark sessions, distributed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The original programs are not identified beyond their market/programming language in the submission.

| Trace | Source benchmark | SMT checks (SAT / UNSAT) | Push / pop commands |
|---|---|---:|---:|
| `concolictrace-robotics.icnf` | [Robotics_C/3e581fa3.smt2](https://explore.smt-lib.org/benchmark/476867.html) | 100 (100 / 0) | 100 / 0 |
| `concolictrace-automotive.icnf` | [Automotive_C/a99526ab.smt2](https://explore.smt-lib.org/benchmark/476222.html) | 119 (108 / 11) | 119 / 11 |

We screened compact original files by category and SMT check count before looking at timing. The 25-check QF_BVFP smoke input failed with CaDiCaL's singleton `CADICAL_API_TRACE` environment switch when Bitwuzla opened an auxiliary handle. In QF_ABVFP, the smaller Industrial Control candidate `3a767661` had 128 SMT checks but only 2 SAT calls; Aerospace `9f9f0b65` had 138 checks but 71 SAT calls. The selected robotics and automotive sessions each used exactly one backend handle, exceeded 100 SAT calls each, and have different formula growth and pop behavior. The close automotive sibling `5d171fab` was not included as another program.

**Mechanism (source inspection).** In Bitwuzla's [CaDiCaL adapter](https://github.com/bitwuzla/bitwuzla/blob/381547632149ad52998f8ef202823d67fa694895/src/sat/cadical.cpp), a materialized push allocates a fresh selector `s`. A scoped clause is sent as `C ∨ s`; solve sends `¬s` for each active scope, followed by other Boolean assumptions; pop adds the permanent unit `s`. The bit-blaster only materializes levels for pending assertions. With adaptive CNF scoping, definitional clauses needn't all have the level of the first assertion that uses them. There are no `check-sat-assuming` commands in these SMT inputs; all the recorded SAT-layer assumptions come from the frontend's encoding.

The [capture patch](concolictrace-bitwuzla.patch) attaches CaDiCaL's native API log to each handle and logs the result of each backend `solve` on the same stream. It does not replace the solver or feed results back into it. The converter keeps `add`, `assume` and `solve` in order and rejects unsupported operations, incomplete solves and extra handles (the driver detects the latter). Model reads are not ICNF operations; native variable declarations with no literal use and the inactive terminator also have no ICNF representation. The unpatched CaDiCaL build disables Bitwuzla's external-propagator features, and the capture patch rejects any propagator registration. Bitwuzla can stop in preprocessing without a SAT solve; it can also make multiple SAT calls per SMT query when refining its abstraction. Therefore the SMT result stream is not the authority for replay matching: the backend return codes are.

### Reproduction

```sh
scripts/capture-vectorcast-traces.sh /tmp/ConcolicTrace
```

The script prints its unique capture directory, verifies SHA-256 of downloads, builds dependencies without root, keeps the raw `.api` and `.smt-status` there, and checks the output ICNF and per-query CSV against pinned hashes. It needs `cc`/`c++`, Make, Ninja, Git, `pkg-config`, `curl`, GNU tar with `zstd`, `patch`, and `uv` with Python ≥3.10. All builds use at most four jobs. Pins and exact configure/build commands are in the script: Bitwuzla 0.11.0 (`381547632149ad52998f8ef202823d67fa694895`), CaDiCaL rel-3.1.0 (`6b3d70b9ce00ecbce3f829bab76d185f0e92618c`), GMP 6.3.0 with its C++ headers, MPFR 4.2.2, Meson 1.10.1, and SymFPU `40bdec00e99f8ea1b96c3dac0a05eed11c541639` with Bitwuzla's wrap patches. Build logs and archives remain in scratch. Bitwuzla runs with `--sat-solver cadical --bv-solver bitblast --bv-cnf-scope adaptive --seed 27644437` and a 120 s process timeout per input.

Measured on a Ryzen 9 9950X (Linux x86-64 `7.3.4-300.fc45.x86_64`, GCC 16.2.1, Ninja 1.13.2). A second capture rebuilt the frontend and CaDiCaL from pristine archives in `/tmp/ConcolicTrace/capture.Vv1aVQvu`; both ICNF files and both capture CSVs matched byte-for-byte by SHA-256. The native converter also passed a two-query check for one-shot assumption reset and six rejection cases (missing init, missing result, unsupported `constrain`, unknown status, a second handle, and an unfinished clause).

As an SMT-level control, Z3 4.16.0 (`z3-solver==4.16.0.0`) matched all 100 and 119 frontend outcomes after changing only the control input's `(set-logic QF_ABVFP)` to `(set-logic ALL)` and running `z3 -in -smt2`. With the original logic selector, this Z3 version rejects a unary `((_ to_fp 8 24) x)` on a 32-bit bit-vector in the robotics file; the invalid run was not used for agreement. Bitwuzla always received the unmodified input. This status check is not a proof of the SMT encoding.

| Trace | ICNF bytes | SHA-256 |
|---|---:|---|
| Robotics | 102,172 | `3b8f8c1f21e50a55496715e4a123fc0f459cb635081c61e29843ce9609265e87` |
| Automotive | 1,479,735 | `f18d330db500882c9a2bda4f0de18c5a3b2ece3b6fea7df0e3aeb50c5912332e` |

### Measured SAT-layer workload

Variables are distinct absolute literal IDs observed through each solve, not all declares or the solver's internal variable count. Clauses are cumulative additions, including activation units, not live clauses after inprocessing. Per-call counts and backend results are in the adjacent `concolictrace-{robotics,automotive}.csv`.

| Trace | Calls (SAT / UNSAT) | Variables, first → last | Clauses, first → last | Calls adding clauses after first | Assumptions/call, min / mean / max |
|---|---:|---:|---:|---:|---:|
| Robotics | 105 (105 / 0) | 2 → 1,642 | 1 → 4,590 | 13 / 104 | 1 / 27.34 / 110 |
| Automotive | 173 (168 / 5) | 2 → 14,613 | 1 → 66,135 | 66 / 172 | 1 / 51.98 / 134 |

The automotive stream's UNSAT backend queries are 58, 93, 96, 109 and 112. Its adjacent assumption sets lose a total of eight signed literals across five transitions, whereas the robotics sets only grow or stay equal. The robotics stream has no UNSAT backend call and adds fewer clauses; later queries often reuse the encoded formula while growing the active-scope assumption list. Neither is a concatenation of independent SAT instances.

## Verification and timing protocol

The project solver was built from main at `58d41b366e46d8665bcaffb1687f57e2237ddbc0` before any experiment files were added. Rust `1.100.0 (0ef1bc386 2026-11-09)`, `cargo build --locked --release -j 4 -p sat-ipasir -p sat-bench`, default configuration. The verifier uses Kissat rel-4.0.4 (`8af8e56f174b778aef3aa45af9f739b2a5f492c2`) and drat-trim `2e3b2dc0ecf938addbd779d42877b6ed69d9a985`, from the repository's reference tool pins. Binary SHA-256:

| Binary | SHA-256 |
|---|---|
| `libsat_ipasir.so` | `31848b9590a96eb6fff2dffca74202c56ff78fc631a179b980d420ddd4356deb` |
| `ipasir-replay` | `e40efdf304df46f733663107d2d8345aee41bc19b1326e76858fa5eee6441717` |
| `sat-bench` | `d691917703b9ecf98ee339832710ac85d30e4871e0bba5df5fd12f93a1cc5abd` |
| `kissat` | `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c` |
| `drat-trim` | `b85e025e00784cce12619c02c003191ec0586c782fca9c302e2fe50fb9cd2ac4` |
| CaDiCaL `libcadical.a` (rel-3.1.0) | `33f2795f166afc8fcf3eb0b7ec085d04127487a35bc8414fd8641a1a346eb611` |

From a checkout based on that pin with the pinned tools available under `tools/`, prepare the binaries:

```sh
root=$PWD
base=/tmp/ConcolicTrace
pin=$base/pinned
cargo build --locked --release -j 4 -p sat-ipasir -p sat-bench
mkdir -p "$pin/tools/bin" "$base/verified"
cp target/release/{libsat_ipasir.so,ipasir-replay,sat-bench} tools/bin/{kissat,drat-trim} "$pin/"
ln -sf ../../drat-trim "$pin/tools/bin/drat-trim"
```

Queue verification and measurement together. This command uses the committed traces (which match the scratch capture hashes):

```sh
cat > "$base/verify-and-time.sh" <<'SH'
root=$1
base=/tmp/ConcolicTrace
for pair in robotics:105 automotive:173; do
  trace=${pair%:*}
  calls=${pair#*:}
  file="$root/docs/experiments/concolictrace-$trace"
  out="$base/verified/$trace"
  (
    cd "$base/pinned"
    timeout 900 uv run "$root/scripts/verify-ipasir-trace.py" \
      "$file.icnf" "$PWD/libsat_ipasir.so" "$PWD/kissat" "$PWD/sat-bench" "$calls"
  ) | tee "$out.verification"
  "$root/scripts/measure-ipasir-trace.sh" "$file.icnf" "$out"
  awk -F, 'NR>1 {print $1,$2}' "$file.csv" > "$out.capture.status"
  for run in 1 2; do
    for backend in ours cadical; do
      test "$(cat "$out.$backend.$run.exit")" = 0
      cmp "$out.capture.status" "$out.$backend.$run.status"
    done
  done
done
SH
scripts/queue.sh add 3 ConcolicTrace-verified-replay bash -euo pipefail "$base/verify-and-time.sh" "$root"
scripts/queue.sh run
```

The existing measurement script uses the IPASIR C wrapper of CaDiCaL rel-3.1.0 with its default options, not the capture frontend's `ilb=2`, `shrink=0`. In each repetition the same stream runs first on our solver and then on CaDiCaL, one solver at a time, with a 900 s per-process timeout. The per-query timer measures the solve call only; whole-process wall time also includes parsing, clause/assumption submission and output. The queue locks the machine for the job, but other agents may still have unlocked single-solver work.

### Results

The scheduled verification exited successfully for **all 278 backend calls**. The verifier independently checked 105 robotics and 168 automotive SAT models against the accumulated clauses and current assumptions. On the five automotive UNSAT calls it added our solver's failed assumption core as units, obtained a fresh Kissat DRAT proof, and checked it with `sat-bench check-proof`; all five proof records reported `verified=true` and exit 0. All eight replay processes completed, and each ordered status sequence exactly matched the capture status sequence. The raw queue log was `/tmp/sat-queue/logs/ConcolicTrace-verified-replay.log`, SHA-256 `cfdd58e29ddc9d775e2537876010255d11b517feab7f3f3fe0fc3409474b26e5`.

| Trace | Solver | Whole wall s, runs 1 / 2 | Sum of solves ms, runs 1 / 2 | p50 µs, runs 1 / 2 | p95 µs, runs 1 / 2 | Max µs, runs 1 / 2 |
|---|---|---:|---:|---:|---:|---:|
| Robotics | Ours | 0.00 / 0.00 | 1.932 / 1.644 | 13.346 / 13.465 | 32.932 / 23.735 | 75.683 / 96.293 |
| Robotics | CaDiCaL | 0.00 / 0.00 | 3.414 / 3.290 | 31.409 / 31.039 | 53.161 / 35.378 | 107.213 / 60.825 |
| Automotive | Ours | 0.04 / 0.04 | 27.098 / 27.511 | 103.617 / 109.828 | 400.840 / 407.562 | 1366.961 / 1371.991 |
| Automotive | CaDiCaL | 0.05 / 0.06 | 30.778 / 32.427 | 137.200 / 132.231 | 365.733 / 448.360 | 1344.910 / 1324.651 |

Quantiles are nearest-rank; whole wall time has 0.01 s resolution, so the robotics `0.00` readings do not mean zero time. Per-query data are in [`concolictrace-robotics-timings.csv`](concolictrace-robotics-timings.csv) and [`concolictrace-automotive-timings.csv`](concolictrace-automotive-timings.csv); full instrumented replay output was written to `/tmp/ConcolicTrace/verified/`. The summed solve time was lower for ours on both traces in both repetitions; the automotive p95 ordering reversed between repetitions.

## Conclusion

Keep both as incremental regression workloads from a real symbolic test generator. They cover growing formulas, substantial per-call assumption lists, and (automotive) assumption retirement and independently verified UNSAT cores. [INFERENCE] Two short, mostly satisfiable streams do not justify a solver ranking or establish the costs of a live concolic integration. In particular the capture excludes frontend work during replay, and the native SMT check count is a poor proxy for how many SAT solves a frontend produces.
