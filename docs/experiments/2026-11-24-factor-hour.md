# Factor cost at a fixed conflict horizon

## Plan

Test the SpeedCensus S1 observation (~16.55% factor self-symbol samples on each of two dev instances) using `2dcc525ccb3eb88be9dcd4fbed1bab6c` (cryptography) and `5cf0eee780d34bf1fd2cb3bc97146e2d` (termination-analysis). Verify the original and regenerated renamed copies s11, s12, s13, s14, and s1000. For each file, run the frozen Rust default and `--no-factor`, and pinned Kissat default and `--factor=0`, starting at a 1,000-conflict cap and recording actual conflicts, early solves, per-pass counters and user-space cycle/instruction counts. The four arms run sequentially, one unlocked solver at a time, pinned to CPU 14 (physical core 14, sibling CPU 30); only development data is used. Prefer same-trajectory evidence for removable work; treat work ratios from unequal trajectories as descriptive only. Use cycle samples mapped to source, including call stacks where necessary, to separate duplicates, candidate discovery, and successful extensions; use reference source and observable pass ordering to identify the first factor scheduling divergence. SAT answers require model validation; call any UNSAT without a checked proof `unsat_unchecked`. No build or production-code changes.

## Inputs and commands

Used the existing `/tmp/sat-bench-scr/s{11,12,13,14,1000}/H.cnf` files. For both `H`, the dev-race manifest's compressed SHA-256 matched `benchmarks/gbd/dev-race/H.cnf.xz`, `xz -dc` matched the corresponding `.cache/sat-bench/SHA.cnf`, and `sat-scramble .cache/sat-bench/SHA.cnf seed=N` reproduced each of the ten named copies byte for byte (`flip=0`). All four arms read the same file at each `(H,N)`. The manifest rows, headers, SHA-256s and exact per-run commands are in the [raw archive](2026-11-24-factor-hour-raw.tar.xz).

| Binary | SHA-256 |
| --- | --- |
| `/tmp/sat-hour-c87b8cb/solver` (c87b8cb) | `de55954cf0247d20b5de21ae62e16367ea6fa873d2a61162a2245e6e383bc912` |
| Main checkout `tools/bin/kissat` (4.0.4, source `8af8e56f174b778aef3aa45af9f739b2a5f492c2`) | `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c` |
| `/tmp/review-bins/sat-scramble-8c7d812` | `1d99c9a30385e326af2dd15660b7eb6dbe6ecca3b0b29c2732267e364075452c` |

For each `F=/tmp/sat-bench-scr/sN/H.cnf`, in the order below, with a distinct `P` per arm:

```sh
timeout 90s taskset -c 14 perf stat -x, -o "$P.perf" \
  -e cycles:u,instructions:u,cache-misses:u -- COMMAND >"$P.out" 2>"$P.err"
# COMMAND, in order:
/tmp/sat-hour-c87b8cb/solver -n --conflicts 1000 "$F"
/tmp/sat-hour-c87b8cb/solver -n --conflicts 1000 --no-factor "$F"
tools/bin/kissat -v -s --conflicts=1000 "$F"
tools/bin/kissat -v -s --conflicts=1000 --factor=0 "$F"
```

The wrappers capture exit status in `P.rc`. The Rust CLI checks the model before printing the SAT status even with `-n` (`crates/sat-cli/src/main.rs:500–519`). `uv run --no-project python /tmp/factor-hour/panel.py` independently checked each Kissat SAT witness against every clause of the exact paired copy and wrote `panel.tsv`. `sat_verified` is rc 10; all `cap` rows below are rc 0 and `s UNKNOWN`, not losses or unsolved-to-completion comparisons. No UNSAT claim occurred; without proof checking a claim would be `unsat_unchecked`. The concurrent race was not paused and sibling CPU 30 was not reserved. Cycle counts below describe these runs, not isolated timing.

## Results at the 1,000-conflict cap

Each cell is **status/actual conflicts; decisions; billion user cycles**, not a ratio to solve. Every cryptography run returned SAT before the cap. Kissat can finish conflict analysis before checking its limit (`search.c:194–219`), and two copies reached 1,001 in both reference arms.

| Dev instance/copy | Rust default | Rust `--no-factor` | Kissat default | Kissat `--factor=0` |
| --- | --- | --- | --- | --- |
| `2dcc525c` s11 | SAT early 88; 12,096; 19.20 | SAT early 88; 12,096; 13.99 | SAT early 262; 956; 15.89 | SAT early 262; 956; 15.94 |
| `2dcc525c` s12 | SAT early 47; 18,100; 18.57 | SAT early 47; 18,100; 14.27 | SAT early 157; 3,064; 13.76 | SAT early 157; 3,064; 13.59 |
| `2dcc525c` s13 | SAT early 98; 15,284; 21.82 | SAT early 98; 15,284; 18.43 | SAT early 50; 907; 5.43 | SAT early 50; 907; 6.14 |
| `2dcc525c` s14 | SAT early 31; 20,898; 19.53 | SAT early 31; 20,898; 11.88 | SAT early 73; 1,506; 11.33 | SAT early 73; 1,506; 9.57 |
| `2dcc525c` s1000 | SAT early 177; 13,745; 20.13 | SAT early 177; 13,745; 13.37 | SAT early 261; 844; 7.40 | SAT early 261; 844; 6.95 |
| `5cf0eee7` s11 | cap 1,000; 7,214; 29.99 | cap 1,000; 7,418; 22.93 | cap 1,001; 11,433; 14.25 | cap 1,001; 11,433; 13.19 |
| `5cf0eee7` s12 | cap 1,000; 5,870; 34.70 | cap 1,000; 7,932; 28.41 | cap 1,001; 10,145; 21.57 | cap 1,001; 10,145; 17.80 |
| `5cf0eee7` s13 | cap 1,000; 5,855; 42.88 | cap 1,000; 6,981; 30.80 | cap 1,000; 7,091; 16.97 | cap 1,000; 7,091; 14.61 |
| `5cf0eee7` s14 | cap 1,000; 6,600; 26.58 | cap 1,000; 6,739; 21.45 | cap 1,000; 10,154; 13.35 | cap 1,000; 10,154; 13.21 |
| `5cf0eee7` s1000 | cap 1,000; 6,188; 32.15 | cap 1,000; 4,126; 20.43 | cap 1,000; 11,736; 17.52 | cap 1,000; 11,736; 17.18 |

Cryptography's Rust arm pairs agree on status, conflicts, decisions, total propagations and search propagations, consistent with no material search change here (aggregate equality is not a full trace proof). Default added 3.39–7.64 G user cycles in these five pairs. Termination-analysis's Rust arm pairs differ in decisions and propagations in every copy; default has 11.30–16.59 M search propagations vs 6.48–13.26 M off. Their end-of-run cycle deltas mix factor cost and changed search, so do not estimate removable cost. The observed cycle variation even in Kissat's zero-work ablation is another reason not to read the paired deltas as precise phase timings.

### First factor scheduling divergence

The divergence is at **root, before search**, not a difference in bounded-variable-addition kernels already running. Rust reaches `self.factor()` after its enabled root probe/congruence/substitution/sweep and before initial elimination, with no active-variable/elimination gate (`crates/sat-cdcl/src/solver.rs:688–736`). Rust calls factoring only here on this invocation. In Kissat, `search.c:179–193` tries early lucky assignments, then preprocessing, then late lucky assignments; `preprocess.c:59–74` invokes the initial probe, whose last optional step calls factor (`probe.c:45–67`). `--factor=0` returns at the option check. Default enters the same function but `factor.c:1068–1092` returns when `floor(log10(active)) > eliminations + factordelay`.

The same capped s11 runs repeated with `-v -v` (both reference arms for both IDs), and the outputs matched the original status, decisions, conflicts, propagations, search ticks, and factor counters. The on-arm logs explicitly show `log10(active)` truncated to 5 for 120,039 and 210,028 active variables, vs `0+4=4`. Later factor is at the end of a probe (`probe.c:26–41`), but `kimits.c:39–53,88–131` scales the nominal 100/500 conflict intervals by `4.5*(log10(C+10)-5)^2+25`. Measured first probe/elim limits were 2,787/13,937 (cryptography s11) and 2,835/14,179 (termination-analysis s11). Neither initial nor later factor work reaches dense-mode entry at this horizon. Across all ten Kissat pairs, both arms have 0 factorizations, 0 factor ticks, 0 factored variables and 0 elimination rounds, with equal within-pair status, conflicts, decisions, propagations and search ticks. The data do not say that Kissat never factors these instances at a longer horizon.

### Rust factor work and yield

Two quantities are conflated by the rolled-up `factor_clauses_removed` counter. The pre-candidate scan commits duplicate **binary** deletions at `factor.rs:149–192`, keeping the first ref per unordered literal pair in occurrence visitation order. Matrix replacement installs `f+q` clauses for `f*q` old clauses and adds one fresh internal variable; `factor.rs:351–441` adds its *net* reduction to the same counter. Both outcomes were read separately from the frozen binary with batch GDB breakpoints at the disassembled counter writes and tick boundaries (`commits.gdb` in archive). Arithmetic and exit status/counters agree with the no-debugger run on every copy. No source instrumentation, proof, or rebuilt binary was used.

Tick columns: **initial** is before first heap pop (includes index, duplicate scan/commit, and its charged cleanup); **candidate** is everything thereafter except charged matrix commits; **tail** is ticks after the final matrix commit, or the whole candidate phase when no matrix commits. Tick counts are deterministic work estimates, not instructions. `commit` is the exact charged difference across the matrix installation/occurrence maintenance boundary and excludes best-snapshot creation. Uncharged watch cleanup and allocation/free work are not included as separate ticks. All default runs ended below the 100 M initial allowance (which grows slightly after replacements); the observations do not indicate the solver hitting the allowance.

| ID / copy | Duplicate binaries removed | Fresh vars | Matrix clauses gross removed / added / net | Initial / candidate / tail Mticks | Commit ticks | `factor_with_budget` / anchor-match self % |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `2dcc525c` s11 | 7,632 | 0 | 0 / 0 / 0 | 7.140 / 79.631 / 79.631 | 0 | 21.32 / 12.44 |
| `2dcc525c` s12 | 7,632 | 0 | 0 / 0 / 0 | 7.142 / 79.634 / 79.634 | 0 | 23.24 / 13.68 |
| `2dcc525c` s13 | 7,632 | 0 | 0 / 0 / 0 | 7.140 / 79.637 / 79.637 | 0 | 17.00 / 10.18 |
| `2dcc525c` s14 | 7,632 | 0 | 0 / 0 / 0 | 7.141 / 79.639 / 79.639 | 0 | 24.28 / 14.31 |
| `2dcc525c` s1000 | 7,632 | 0 | 0 / 0 / 0 | 7.139 / 79.630 / 79.630 | 0 | 22.34 / 12.85 |
| `5cf0eee7` s11 | 9,293 | 7 | 44 / 36 / 8 | 7.832 / 85.833 / 84.444 | 3,387 | 18.16 / 11.76 |
| `5cf0eee7` s12 | 9,202 | 8 | 50 / 41 / 9 | 7.820 / 85.934 / 80.040 | 3,464 | 16.65 / 10.49 |
| `5cf0eee7` s13 | 9,238 | 7 | 44 / 36 / 8 | 7.814 / 85.986 / 84.593 | 3,385 | 16.86 / 10.87 |
| `5cf0eee7` s14 | 9,265 | 8 | 50 / 41 / 9 | 7.841 / 85.991 / 25.018 | 3,461 | 18.01 / 11.42 |
| `5cf0eee7` s1000 | 9,289 | 8 | 50 / 41 / 9 | 7.826 / 85.976 / 28.153 | 3,460 | 18.39 / 11.48 |

The raw archive includes `stage-counters.tsv`, the compact exact observation lines in `profiles/*.debug.out`, `stage-periods.tsv`, and the leaf samples and their source-address aggregates. For each Rust default copy, `perf record -e cycles:u -F 997 --call-graph dwarf,8192` recorded the same capped invocation, and the wrapper logged actual exit status and timing. `perf script -i P.data -G -F period,ip,sym,dso,dsoff` recovered raw leaf samples from the existing records; DWARF callchain output was incomplete for this Rust executable, so there is **no** inclusive allocation attribution. `perf report --stdio --no-children --sort symbol` reported zero lost samples on every recording (3,800–8,340 samples/copy). `uv run --no-project python /tmp/factor-hour/diagnose.py` verifies sample period sums against `perf report`, translates file offsets to ELF VAs (`+0x1000` for the executable segment), resolves inline source lines with `llvm-symbolizer`, and groups period weights by source stage. All profiling runs matched the base run on exit status, conflicts, decisions, propagations, factor counters and deterministic aggregate work ticks. Percentages are exclusive self-sample shares of all user-space cycles in the profiling run.

**The premise holds.** The named Rust factor function accounts for 16.65–24.28% of sampled cycles, and 91.6–91.8% of accounted factor ticks are candidate work rather than initial work or commits. In cryptography, all of that candidate work found no profitable matrix; removing duplicates was real, but not the costly part. In termination-analysis, at least 25.0–84.6 M charged ticks per copy were spent scanning after the last successful extension, and net matrix yield was only 8–9 clauses per copy on top of 9,202–9,293 actual duplicate removals. Anchor matching (`factor.rs:243–288`) by itself is 10.18–14.31% of whole-process self samples, versus 2.90–4.77% first-quotient construction/heap, 0.72–2.63% winner recovery, and 0.85–1.26% duplicate scan/commit. Out-of-line factor-specific helpers add 0.66–1.24%; shared allocation/free costs are not assigned.

**Specific trajectory-preserving target, not a pass ablation.** The anchor loop charges `db.len(cref)+1` for *every* visited occurrence, before any width, live, or match check (`factor.rs:251–256`); it repeats dependent random arena reads for the same refs when different remainders share an anchor. The heaviest instruction is `0xbd975`, immediately after the indexed clause-size load at `0xbd971`; sampling skid precludes assigning its entire weight to the load. Cache immutable width in the factor occurrence records: a 32-bit `2-bit (size−2) + dense clause ID` entry and a side vector mapping ID to `ClauseRef` keep the per-occurrence footprint unchanged. Eligible clauses have sizes 2–5; a `<2^31`-word arena with a minimum of four words per clause bounds IDs to 29 bits. Populate at index build and on append. In anchor matching, charge the same tick for each entry, poll at the same point, reject a wrong width without touching the arena, and resolve the ID for the remaining live/content checks. Winner recovery can charge from the same cached size. Keep original occurrence order, lazy tombstones, anchor lengths, tie-breaks, snapshot/commit order, and all measured tick/limit semantics; no `--factordelay` port and no skip based on these two instances. Unchanged ordering and logical tick accounting should preserve the deterministic trajectory; proof/event order and budget cut points would still need direct verification in a future implementation.

The charged-anchor visit/tick lines (`251–252`) plus winner-recovery tick line (`306`) are **5.94–9.95% of whole-process user samples**, or **1.42–2.62 G cycles/copy** when scaled by the independent base-run cycle counts. That is the size of the affected source region, not predicted savings. For example, reclaiming half of those cycles would be a 3.0–5.0% full-run cycle opportunity *before* table setup, valid-match indirection and other costs; actual improvement can be smaller or negative. The exact stage to optimize is repeated occurrence-header access during candidate matching; this evidence does not authorize skipping factoring.

## Time accounting

Stage wall spans below use local monotonic durations where captured and filesystem/realtime timestamps for boundaries, in seconds. CPU is user+system. Solver invocations were sequential; offline validation and analysis overlap them where noted, so these rows are not additive to total wall.

| Stage | Stage wall span | Sum of measured per-run wall/proxy | Sum CPU | Accounting detail |
| --- | ---: | ---: | ---: | --- |
| Scope and plan (18:53:58–18:54:52) | ~54 | — | — | Tool/source/input discovery and prescription; not individually timed |
| Verify binaries, inputs and copies | ~2.18 | — | — | Initial hash and byte comparisons, included in the 149.40 s job |
| 40 base solver commands (18:54:54–18:57:21) | 147.22 | 145.77 | 53.09 measured, Rust not measured | Perf-enabled duration is a wall proxy, not task CPU. Default: 53.19 Rust + 27.47 Kissat; ablation: 39.28 Rust + 25.83 Kissat. Rust CLI separately reported 53.00/39.03 wall; Kissat process CPU 27.37/25.72 |
| First debugger attempt | 2.35 | 2.35 | 2.32 | Partial run, aborted in Rust-context GDB expression evaluation; fixed by explicitly selecting C expressions |
| Serial profiles/debug/reference traces (18:58:08–19:00:19) | 131.00 | 130.83 | 129.65 | Debugger 58.22 wall / 57.79 CPU; perf record 60.20 / 59.67; four Kissat trace runs 11.37 / 11.26; perf-script output 1.04 / 0.93. Debugger/perf CPU includes collection wrappers, not solver-only CPU |
| Base counter extraction and model checks | 7.87 | — | 7.84 | Offline, overlapped the profiling stage at 18:59:20–18:59:28; no extra solver |
| Source attribution, reference trace checks, packaging | 7.92 + 1.76 + 0.96 | — | 7.68 + 1.75 + 0.96 | Offline, after profiles; 0.02 s earlier failed extraction from a mismatched Rust counter name fixed without rerunning a solver |

Source reads, breakpoint placement, extractor development, analysis and writing filled the gaps and overlapped the solver jobs; there is no exclusive CPU accounting for that work. No time was spent rebuilding, queuing, or regenerating the pinned solvers. The shared seeded copies and input cache were reused, with ~2 seconds for full byte verification. The 11.37 seconds of trace reruns could have been avoided by using `-vv` on the initial s11 reference cells. A flat `perf record` would have sufficed for the leaf-source diagnosis and avoided the unused DWARF unwind pass and ~460 MB of stack recording. Starting with `task-clock` or `/usr/bin/time` for all arms would have closed the base Rust CPU-time gap. Once stage attribution and exact duplicate/matrix counts were established, no extra solver passes were run.

Wall from first discovery to handoff was about 11 min 42 s. The compressed raw archive is 1.6 MiB (SHA-256 `a9e110ae373624a7db9fec62ead8f1e4a2049ce8114f16a029beb5861f494ec1`); full `perf.data` files remain in `/tmp/factor-hour/profiles` and are not required to read the archived flat samples.
