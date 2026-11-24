# Benchmarks

| Path | Content | In git |
|---|---|---|
| `generated/dev/` | 29 random and crafted smoke instances (`scripts/gen-dev-suite.sh`) | no (regenerated) |
| `sets/*.tsv` | SAT Competition instance lists, pinned by GBD hash and sha256 | yes |
| `sets/candidates.tsv`, `sets/candidates-v2.tsv` | The pools the sets were selected from | yes |
| `gbd/pool/{dev,heldout}/`, `gbd/pool-v2/dev/` | Downloaded candidate pools (`<hash>.cnf.xz`) | no |
| `gbd/<set>/` | One directory per set, linked from a pool | no |

```sh
scripts/fetch-gbd.sh benchmarks/sets/dev.tsv benchmarks/gbd/dev       # likewise dev-wide, heldout, heldout-wide
target/release/sat-bench run ... --instances benchmarks/gbd/dev ...
target/release/sat-bench run ... --stat conflicts --stat sweep_seconds --stat subsume_seconds
```

`run --stat NAME` retains requested numeric `c NAME VALUE` comments in the JSONL `solver_stats` object, avoiding a second run just to recover counters. A colon-form reference statistic (`c NAME: VALUE ...`) may include a rate or unit after the value. Missing, repeated, malformed and nonfinite measurements are `null`, never zero. Omit `-q` when the solver suppresses these comments. These are solver-reported diagnostics, not harness timings, and they never affect verification or verdicts.

`sat-bench` reads `.cnf.xz` directly. Races use `--cache-dir /tmp/sat-bench-cache`
for decompressed copies, avoiding bulk SSD writes.

To budget reruns, `uv run scripts/experiment-cost.py runs/NAME.jsonl` reports measured solver wall/CPU and proof-checker worker seconds by arm, including time consumed by timeouts. It accepts disjoint `sat-bench run` logs only: cached or simulated race timings are not fresh work. Summed worker seconds are neither elapsed experiment time nor PAR-2. Use queue start/finish times or an outer timer for elapsed time.

## Sets

| Set | Instances | Families | SAT / UNSAT | Kissat time (calibration) | Use |
|---|---:|---:|---|---|---|
| `dev` | 80 | 47 | 49 / 31 | 0.5–60 s | development, full A/B tests (100 s timeout) |
| `dev-quick` | 36 | 36 | 21 / 15 | ≤ 20 s; one per family, seeded hash order (`select-gbd.py quick`) | quick A/B per change (60 s timeout) |
| `dev-wide` | 73 | 73 | 38 / 35 | any; 38 kissat timeouts, 3 under 0.5 s | startup costs, hard cases |
| `heldout` | 38 | 26 | 24 / 14 | 0.5–60 s | milestones only |
| `heldout-wide` | 55 | 55 | 24 / 31 | any; 29 kissat timeouts | milestones only |
| `dev-race` | 292 | 69 | 149 / 143 | ≤ 20 s (pool v2), up to 8 per family | race screening (20 s) |
| `dev-confirm` | 72 | 43 | 34 / 38 | 20–60 s (pool v2), up to 8 per family | 100 s confirmation of race winners |
| `dev-control` | 40 | 35 | 15 / 25 | 20 under 1 s, 20 at 1–20 s (subset of `dev-race`), one per family, chosen by kissat time and hash order | easy/negative-control slice of every confirmation |
| `dev-hard` | 294 | 70 | 144 / 150 | kissat timeout at 60 s (pool v2) | novel-technique transfer against strong hosts |

## How the sets were selected

The source is the [Global Benchmark Database](https://benchmark-database.de) (GBD), main tracks 2022–2025. Instances with unknown status or more than 2 million clauses were excluded, and isomorphic duplicates (same GBD `isohash`) were dropped.

1. **Split by family.** `scripts/select-gbd.py candidates` assigns each GBD family wholly to `dev` (about 60%) or `heldout`, using a hash of the family name. It then takes up to 4 instances per family, in a seeded hash order. Result: 365 candidates from 128 families.
2. **Calibrate.** Pinned kissat 4.0.4 ran on every candidate (120 s timeout, `--jobs 16`), producing 104 verified SAT, 73 UNSAT (proofs not checked) and 188 timeouts. Every kissat answer agreed with GBD's recorded result; `finalize` aborts otherwise. The raw records are in [`docs/experiments/2026-11-22-gbd-calibration.jsonl`](../docs/experiments/2026-11-22-gbd-calibration.jsonl).
3. **Finalize.** `scripts/select-gbd.py finalize` writes two kinds of set:
   - `dev`/`heldout`: candidates kissat decided in 0.5–60 s, at most 3 per family;
   - `*-wide`: one candidate per family with no timing filter, so very easy instances and kissat timeouts are not systematically excluded.

The timed sets are a kissat-defined cohort (medium difficulty *for kissat*), not a sample of the main track. Say so when reporting results, and confirm milestone results on the wide sets.

`dev-quick` is chosen from kissat timings only. Its first version kept instances *our* solver of the day solved in 0.5–60 s. That biased every later A/B toward that build, because on SAT instances its lucky fast solves are lost by almost any change; subsumption + vivification looked like 25 → 14 solved on it.

**Pool v2** (`candidates-v2.tsv`) widens the dev side for races: GBD main tracks 2017–2025 plus anni_2022, at most 1 million clauses, up to 8 per family, with the same family hash split, so no held-out family moves to dev. Its 658 dev candidates (96 families) were calibrated with kissat at 60 s, `--jobs 16`: 183 verified SAT, 181 UNSAT (unchecked), 294 timeouts ([`docs/experiments/2026-11-22-gbd-calibration-v2.jsonl`](../docs/experiments/2026-11-22-gbd-calibration-v2.jsonl)). `finalize --splits dev --per-family 8` with windows 0–20 s and 20–60 s gives `dev-race` and `dev-confirm`; only the dev split was fetched. Their instance directories are symlinks into `gbd/pool-v2/dev/`.

`dev-hard` contains every dev-split pool-v2 candidate whose calibration verdict
was `timeout`, not all missing or unknown results. Reproduce the manifest and
link its already-fetched pool files with:

```sh
uv run scripts/select-gbd.py hard --candidates benchmarks/sets/candidates-v2.tsv --calibration docs/experiments/2026-11-22-gbd-calibration-v2.jsonl --instances benchmarks/gbd/pool-v2/dev --out benchmarks/sets/dev-hard.tsv
mkdir -p benchmarks/gbd/dev-hard
tail -n +2 benchmarks/sets/dev-hard.tsv | cut -f1 | while read -r h; do ln -sfn "../pool-v2/dev/$h.cnf.xz" "benchmarks/gbd/dev-hard/$h.cnf.xz"; done
```

## Rules

- Develop and tune on `dev`/`dev-wide` only. Run `heldout*` for milestone results, and do not inspect per-instance held-out results while developing (AGENTS.md, "Avoid overfitting"). Once a held-out result has influenced a decision, the set is no longer fresh; say so.
- Family results are not general results. Report per-family counts next to totals.
- Screen on renamed copies with deterministic work budgets (AGENTS.md, "Do not rerun what is already known"): copies made with `sat-scramble FILE seed=N` (seeds chosen after the candidates are frozen) in `/tmp/sat-bench-scr/s<N>/<gbd-hash>.cnf`; one `sat-bench run` per copy, enqueued with `scripts/queue.sh add 2 NAME ...` (it holds the machine lock per job), with `--tick-limit 5300000000` in every arm; analysis once at the end:
  `uv run scripts/screen-compare.py --set benchmarks/sets/dev-race.tsv --base base runs/screen-*.jsonl`.
  Incumbent cells of the same binary and command are reused across screens; the script refuses mismatched binaries, commands or limits, and prints wrong answers. Example and timings: `docs/experiments/2026-11-24-director-log.md` (screens S1 to S3).
- `scripts/race.sh` (paired sequential races) still works on the original variable order, which is one draw and favours the incumbent; use it only for questions where the order does not matter.
  The default is the kissat-selected `dev-race` set, 20 s and 16 jobs. Each
  instance has one deterministic seed shared by both arms; families are
  shuffled and interleaved. Supply `--set TSV` for family clustering when
  invoking `sat-bench race` directly. GBD TSVs identify compressed files by
  `hash` filename; JSONL records hash the decompressed CNF instead.
- For deterministic work budgets, use `BUDGET=ticks scripts/race.sh` and include
  `--tick-limit {ticks}` in every solver arm. This mode defaults to 32 jobs.
  The default budget is 5.3 billion ticks (about 20 s at the measured
  `dev-quick` median); `TICKS` overrides it and `TIMEOUT` overrides the
  400 s safety timeout (generous, so oversubscription cannot cut runs short). See `docs/experiments/2026-11-22-tick-budgets.md`
  for the broad rate spread and shared-load calibration.
  `--timeout` remains a wall-clock safety limit, whose expirations are warned
  about and treated as unsolved. Tick scores compare measured work, not wall
  speed, and their calibration varies by instance and solver configuration.
  Tick capping uses the incumbent's work and the `--cap-min-ticks` floor.
  Replay requires work-tick records; wall-time records cannot be converted.
  Work limits are polled between operations, not inside every scan: overshoot
  is input-dependent and may include a complete propagation, clause-database
  maintenance operation, atomic rewrite, or sweep round. Input loading is
  completed before the first limit check.
- Which budget: race **algorithmic** changes (inprocessing, heuristics,
  restarts, clause management) in tick mode, but **per-operation cost** changes
  (data layout, watch schemes, bounds checks, build flags) in wall-time mode.
  Ticks charge each literal scanned as one unit, so a change that trades scans
  for extra memory traffic looks better in ticks than in time:
  `--watch-saved-position` runs at 0.86× the default's ticks per second.
  Screens and races select candidates; they do not promote defaults. Promotion
  is the wall-clock non-inferiority gate in AGENTS.md (`dev-race` 20 s on four
  copies, `dev-confirm` 100 s on two, twin incumbent arm, `screen-compare.py --wall`).
  Adjudicate with `--wall --gate --twin NAME` and pass only the registered timing JSONLs.
  Exit 0 means all selected arms passed, 1 a completed comparison failed a criterion, and
  2 the run or inputs were invalid (no candidate verdict). Check the registered copy IDs:
  a copy absent from every input file cannot be detected from the records alone.
- The current promotion policy is authoritative in [AGENTS.md, Promoting defaults](../AGENTS.md#promoting-defaults-since-the-2026-11-23-review).
  `sat-bench confirm` is the older statistical confirmation analysis, not the
  parity gate. It requires complete primary and control cohorts, fixed seeds
  (`--repeat`) and worker count (`--jobs`), and matching uncapped budgets.
  Controls can veto promotion but cannot provide primary evidence.
  Supply `--plan plan.json`, prepared before reading results. The JSON has
  `set` and `control` file paths, `timeout` (seconds), `jobs`, `seeds` (the
  consecutive repeat indices starting at zero), and `incumbent` and `candidate`
  objects, each with `name`, exact `command`, and executable `sha256`. The
  corresponding command-line arguments must match the plan; its SHA-256 is
  printed with the decision.
- Use `sat-bench summarize --manifest benchmarks/sets/dev-race.tsv FILE.jsonl`
  for status-specific PAR-2. Without a manifest those columns are unavailable.
  The recorded `max_rss_kb_including_pre_exec_harness` includes the forked
  harness image before exec and is not suitable for solver memory comparisons.
- The race observes blocks in their fixed random order, never in completion
  order (fast blocks finish first and would bias decisions toward easy
  instances), and applies the stopping rule only after each complete wave of
  `--wave` blocks (default 32) and once at the end. The statistic is the
  family-clustered mean block sign (+1 win, −1 loss, 0 tie: net wins per
  block); `z=3` is a conservative boundary for these repeated looks, not a
  formal anytime-valid guarantee. No decision before `--min-nonties` (20)
  informative blocks: an all-tie prefix has zero estimated variance. A 95%
  interval within ±0.05 net wins per block gives an equivalence decision,
  checked before better/worse. The tie band (1 s or 10% of the slower run) is
  symmetric. An undecided race is not evidence of equivalence. The sign is the
  decision statistic because capping preserves it exactly, while a capped
  run's runtime is unknown: the log-ratio is reported only as bounds, with
  capped challengers scored as unsolved (low) and at their cap (high). Using
  either bound alone biased the first races by up to ±0.07. The
  incumbent cache keys the binary hash, complete command, instance hash,
  seed, timeout and job count. Timing is exploratory and UNSAT without a proof
  is explicitly unchecked. Confirm promoted changes at 100 s on the
  incumbent's 20 s unsolved frontier and use proof-checked sweeps for
  correctness.
- Replay past records with `sat-bench race --incumbent NAME --timeout 100
  --set benchmarks/sets/dev.tsv --replay FILE.jsonl`; recorded `repeat` is
  the paired seed. Simulated capping uses recorded wall times and cannot
  predict what a solver would have done after a different timeout. The table
  reports wall-clock core-seconds for one-core solvers; incumbent cost is
  attributed to each pair, so costs across arms must not be summed. Live cap
  savings are saved timeout budget, not measured runtime; replay savings use
  observed full-run durations.
