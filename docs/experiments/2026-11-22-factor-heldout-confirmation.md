# 2026-11-22: held-out confirmation of native factoring (withdrawn before any data)

Status: **withdrawn after design review; nothing was downloaded, calibrated or run.** The draft below is kept as written. `--factor` stays opt-in and the v2 held-out split stays unused.

## Review outcome

An adversarial design review ([report](2026-11-22-factor-heldout-review.md)) reproduced every pilot number and found:

- **Power.** Family bootstraps over the pilot data give a 2–6% chance of passing (about 2–5% with the time veto); even an optimistic normal model gives 7–16%. The coverage effect is sparse: 201 of 224 pilot blocks are zero, 11 of 65 families have any flip, and one family supplies 6 of the 7 net gains (without it, z_B falls from 0.87 to 0.19). The sample rule yields about 242 inputs before calibration and an estimated 24–30 eligible families, not 50–65.
- **Validity.** A family-clustered normal z (CR0) is not a valid p-value for such sparse scores: in a constructed mean-zero example with eight-block families, z ≥ 2.28 rejects 16.5% of the time. The Holm arithmetic (2.28 for 0.0228 overall) is correct only given valid marginal p-values.
- **Integrity details** the draft left open: crash and missing-row disposition, arm ordering inside one `sat-bench run`, the 1.10 bound being a descriptive veto rather than a non-inferiority test, and 34 sampled inputs (21 families) that appeared in an older reference-only kissat calibration.

Next: close the gap to kissat's factoring benefit on dev data first (kissat B +0.107 vs ours +0.031 on the same instances). Kissat factors in every probe round, gated by eliminations (`probe.c:41`, `factor.c:1068–1085`), and its factoring benefit depends on elimination; ours runs once, and `--factor --eliminate` was the worst of four arms on the 8 instances where only kissat gained.

## Draft (as written, not run)

Status: draft for review. Nothing below has been downloaded, calibrated or run. After review this file is frozen and committed before the first download.

## Why a second confirmation

`--factor` failed its first pre-registered confirmation ([plan and result](2026-11-22-factor-confirmation.md): 43/37 over 224 blocks, z = 0.49) while solving more (dev-confirm 91 → 95, dev-control 69 → 72). Kissat's own factoring scores z = 0.90 under the same rule on the same 112 instances, while solving 100 → 112 (`runs/kissat-factor-confirmset.jsonl`); per instance, our factoring's wins and losses agree in sign with kissat's (both negative on 11 instances, both positive on 14, opposite on 8). The per-block sign rewards speed on instances both arms solve; factoring's claimed benefit is coverage. Both the new metric and the fresh data are fixed here, before any held-out instance is looked at. The dev-split evidence is not reused.

## Sample

1. Population: rows of `benchmarks/sets/candidates-v2.tsv` with `split = heldout` (440 instances, 68 families, family-disjoint from every dev set by the family-hash split), minus the 75 instances of the v1 held-out sets (`heldout.tsv`, `heldout-wide.tsv`), which stay unused.
2. Per family, sort by GBD hash and keep the first 4. Download only these into `/tmp/heldout-v2/` (tmpfs, no SSD writes) with `scripts/fetch-gbd.sh`.
3. Calibration: kissat 4.0.4 `-q`, 100 s, `sat-bench run --jobs 16`, quiet machine, one run.
4. Cohort C: instances kissat solves in 10–100 s whose answer matches the GBD `result` column (mismatches are excluded and reported). If C has fewer than 60 instances, the lower bound drops to 5 s; nothing else changes.

## Run

Binary `/tmp/ab-bins/main-ec51f51`, arms `base` (`-q --seed {seed} {input}`) and `factor` (`-q --factor --seed {seed} {input}`), one `sat-bench run` over C, wall time, 100 s, uncapped, seeds 0 and 1 (`--repeat 2`), `--jobs 16`, no other solver processes on the machine.

## Analysis (one look)

Blocks are (instance, seed) pairs. Two primary statistics, each a mean over all blocks with a family-clustered standard error, z = mean / SE:

- **A, speed:** the race sign of `factor` vs `base` (+1 win, −1 loss, 0 tie; tie = both unsolved, or both solved within 1 s or 10% of the slower run; an unsolved run counts as 200 s).
- **B, coverage:** +1 if only `factor` solves the block, −1 if only `base` solves it, else 0.

Decision, one-sided, Holm over the two hypotheses at overall α = 0.0228 (the single-test level of the previous z ≥ 2.0 rule): promote `--factor` to default if max(z_A, z_B) ≥ 2.28 and all guardrails hold. A statistic with SE = 0 cannot promote. The other z is reported against 2.0 without decision weight.

Guardrails (all required):
- no wrong answers: every SAT model verified by `sat-bench`, no SAT/UNSAT disagreement between arms, none against GBD `result`;
- time non-inferiority on C: geometric-mean ratio (factor + 0.05 s) / (base + 0.05 s) over blocks both arms solve ≤ 1.10;
- `dev-control` from the first confirmation (already run): solved 69 → 72, ratio 0.927, which passes the existing rule.

Reported without decision weight: solved counts and PAR-2 per arm, SAT/UNSAT split, per-family flips, kissat's solved count on C.

## Results

(Filled in after the run.)
