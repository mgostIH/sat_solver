# Benchmarks

| Path | Content | In git |
|---|---|---|
| `generated/dev/` | 29 random and crafted smoke instances (`scripts/gen-dev-suite.sh`) | no (regenerated) |
| `sets/*.tsv` | SAT Competition instance lists, pinned by GBD hash and sha256 | yes |
| `sets/candidates.tsv` | The pool the sets were selected from | yes |
| `gbd/pool/{dev,heldout}/` | Downloaded candidate pool (`<hash>.cnf.xz`) | no |
| `gbd/<set>/` | One directory per set, hard-linked from the pool | no |

```sh
scripts/fetch-gbd.sh benchmarks/sets/dev.tsv benchmarks/gbd/dev       # likewise dev-wide, heldout, heldout-wide
target/release/sat-bench run ... --instances benchmarks/gbd/dev ...
```

`sat-bench` reads `.cnf.xz` directly and caches decompressed copies in `.cache/sat-bench`.

## Sets

| Set | Instances | Families | SAT / UNSAT | Kissat time (calibration) | Use |
|---|---:|---:|---|---|---|
| `dev` | 80 | 47 | 49 / 31 | 0.5–60 s | development, full A/B tests (100 s timeout) |
| `dev-quick` | 36 | 36 | 21 / 15 | ≤ 20 s; one per family, seeded hash order (`select-gbd.py quick`) | quick A/B per change (60 s timeout) |
| `dev-wide` | 73 | 73 | 38 / 35 | any; 38 kissat timeouts, 3 under 0.5 s | startup costs, hard cases |
| `heldout` | 38 | 26 | 24 / 14 | 0.5–60 s | milestones only |
| `heldout-wide` | 55 | 55 | 24 / 31 | any; 29 kissat timeouts | milestones only |

## How the sets were selected

The source is the [Global Benchmark Database](https://benchmark-database.de) (GBD), main tracks 2022–2025. Instances with unknown status or more than 2 million clauses were excluded, and isomorphic duplicates (same GBD `isohash`) were dropped.

1. **Split by family.** `scripts/select-gbd.py candidates` assigns each GBD family wholly to `dev` (about 60%) or `heldout`, using a hash of the family name. It then takes up to 4 instances per family, in a seeded hash order. Result: 365 candidates from 128 families.
2. **Calibrate.** Pinned kissat 4.0.4 ran on every candidate (120 s timeout, `--jobs 16`), producing 104 verified SAT, 73 UNSAT (proofs not checked) and 188 timeouts. Every kissat answer agreed with GBD's recorded result; `finalize` aborts otherwise. The raw records are in [`docs/experiments/2026-11-22-gbd-calibration.jsonl`](../docs/experiments/2026-11-22-gbd-calibration.jsonl).
3. **Finalize.** `scripts/select-gbd.py finalize` writes two kinds of set:
   - `dev`/`heldout`: candidates kissat decided in 0.5–60 s, at most 3 per family;
   - `*-wide`: one candidate per family with no timing filter, so very easy instances and kissat timeouts are not systematically excluded.

The timed sets are a kissat-defined cohort (medium difficulty *for kissat*), not a sample of the main track. Say so when reporting results, and confirm milestone results on the wide sets.

`dev-quick` is chosen from kissat timings only. Its first version kept instances *our* solver of the day solved in 0.5–60 s. That biased every later A/B toward that build, because on SAT instances its lucky fast solves are lost by almost any change; subsumption + vivification looked like 25 → 14 solved on it.

## Rules

- Develop and tune on `dev`/`dev-wide` only. Run `heldout*` for milestone results, and do not inspect per-instance held-out results while developing (AGENTS.md, "Avoid overfitting"). Once a held-out result has influenced a decision, the set is no longer fresh; say so.
- Family results are not general results. Report per-family counts next to totals.
- One run per instance is a lottery on SAT instances: the same build with another `--seed` turned a 1.8 s solve into a 30 s timeout. Base merge decisions on `REPEAT=3 scripts/ab.sh --full` with `--seed {seed}` in each command, and compare totals over the repeats.
