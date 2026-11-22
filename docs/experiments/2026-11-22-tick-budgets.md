# Deterministic work budgets

Hypothesis: a monotone work counter makes paired races less sensitive to load than wall-clock cutoffs, without changing the default CDCL trajectory. Baseline: main `abd5dc3`. The counter is a proxy for memory work, not CPU time; equal ticks do not imply equal wall time.

## Calibration

On the Ryzen 9 9950X shared machine, the 36 `dev-quick` instances were each run with all five arms, `--seed 0`, solver `--time-limit 20`, harness wall safety timeout 25 s and four concurrent workers at nice 19, while another 16-job race shared the machine. `sat-bench run` was given each `benchmarks/gbd/dev/<hash>.cnf.xz` selected by `benchmarks/sets/dev-quick.tsv`; the five solver commands used `-q --time-limit 20 {input}`, with the additional arm options below. Raw JSONL: `/tmp/ticks/calibration-final.jsonl`. SAT results were model checked; UNSAT results are **unchecked**. Times include startup and parsing. Ratios are per-instance (arm ticks/wall second divided by default ticks/wall second); quartiles use inclusive linear interpolation. These shared-load measurements are indicative, not wall-speed claims.

| Metric | N | Median | IQR | Range |
|---|---:|---:|---:|---:|
| Default ticks/s | 36 | 264,133,043 | 170,896,252–369,912,626 | 60,997,789–728,908,712 |
| `--watch-saved-position` rate / default | 36 | 0.856 | 0.726–0.978 | 0.532–1.348 |
| `--probe --substitute` rate / default | 36 | 1.048 | 0.947–1.144 | 0.694–1.514 |
| `--eliminate` rate / default | 36 | 1.056 | 0.991–1.230 | 0.719–2.305 |
| `--sweep` rate / default | 36 | 1.035 | 0.948–1.126 | 0.580–1.822 |

The default 5.3 billion ticks approximates 20 seconds at the median rate, not a fixed equivalent on individual instances. All median arm ratios lie within 15% of default, but the wide IQRs and ranges limit comparability, particularly with saved positions. Four-worker scheduling and the concurrent race contaminate wall rates. The calibration build includes the accounting changes; subsequent harness-only parsing and race changes do not change solver accounting.

## Limitations

Input loading finishes before the first limit check. Propagation, analysis, reduction, preprocessing setup and atomic rewrites can each run to completion before polling; therefore there is no input-independent numerical overshoot bound. Subsumption and elimination poll at intervals of 4096 local effort ticks plus one atomic iteration. Sweep is charged through `stats.sweep_ticks`, but this branch does not modify `sweep.rs`; until its separate sweep implementation adds the parent work-limit poll, overshoot can include an entire sweep round and its atomic setup/query work. A wall safety timeout is unsolved, warned about, and may be load-dependent. The scheduler's historical counters are kept separate from total work.

## Trajectory and determinism

Compared `/tmp/ab-bins/main-abd5dc3` to the instrumented release solver at `--conflicts 5000 --seed 13`, on `/tmp/diag/<hash>.cnf`. All three final statistics matched exactly:

| Instance hash | Conflicts | Decisions | Propagations |
|---|---:|---:|---:|
| 65138afdf7eb054be5131f2b0de84369 | 5000 | 17399 | 2878070 |
| 02066c116dbacc40ec5cca2067db26c0 | 5000 | 38876 | 791286 |
| 2d0c041c0fe72dc32527bfbf34f63e61 | 5000 | 6300 | 268530 |
| a38affaa741c958fc32769d5fe89b06c | 5000 | 9657 | 489856 |

Two nice-19 runs on the first instance with `--seed 13 --tick-limit 50000000 -q` produced identical `s UNKNOWN` and `c work-ticks 50002106` output. Shared system load was present.

## Verification and decision

- `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --release` passed (91 tests).
- A generated pigeonhole 8/7 UNSAT instance was solved with a binary DRAT proof; `tools/bin/drat-trim /tmp/ticks/php.cnf /tmp/ticks/php.drat -t 300` reported `s VERIFIED` and exited successfully.
- A one-instance live race with identical arms, `--tick-limit 50000000`, `--timeout 60`, `--jobs 1` and `{ticks}` in both commands completed as a tied, undecided block. Unit tests cover tick replay and capping sign.

Continue as an exploratory work-budget tool, not as a substitute for wall-time performance confirmation. In particular, integrate sweep's in-round limit poll before relying on tight caps for that arm.
