# SweepEvidence — early zero is not a safe stopping signal

**Decision: reject both prespecified stop rules.** Outside the original G3 leads, zero yield after the 100k-mini-tick startup pass missed 2/10 instances with meaningful later yield. Waiting for a second query-bearing pass missed 1/10, but that miter later produced 139 units and 488 equivalences, a severe miss. On the old G3 equivalence-chain lead, both rules would stop on all five orders; four had meaningful late hits, three severe. Neither rule qualifies for intervention. No solver or default changes.

## Fresh fixed-profile result

[Preregistered design](2026-11-24-SweepEvidence-prereg.md): frozen G3 `c87b8cb`, sweep enabled with a 100k floor, through 40k host conflicts or terminal exit. P0 decides after a startup pass with at least one mini-query. P2 waits for the second query-bearing pass by 10k conflicts and at least 100k mini+setup ticks spent across those two passes. Both predict stop only if all measured early sweep units and equivalences are zero. At least one unit or ten equivalences in the remaining baseline trace is meaningful; at least ten units or 100 equivalences is severe. This is a prediction of additional **sweep counter yield**, not solver time or a proof that the consequences were needed for a terminal result.

The outcome-neutral seed-1001 panel has **22 distinct instances in 21 families** (12 expected SAT, 10 expected UNSAT; the manifest-only amendment was applied before any solver outcome). There were 18 cap exits, four terminal reports (one SAT, three UNSAT), no guard exits and no incomplete traces. Nine instances already yielded at startup, two yielded only later, ten were tested with zero through the endpoint, and one had no mini-query at any point. That last ramseycube `044eced3` had no candidates in three executed passes, but still paid 1.67M sweep work ticks. Neither rule treats it as tested negative.

| Rule | Checkpoints | Meaningful late instances | Stop with a paid suffix | Misses (any / meaningful / severe) | Baseline suffix work / all sweep work |
|---|---:|---:|---:|---:|---:|
| P0 | 22 (1 empty, abstains) | 10 | 12 | 2 / 2 / 1 | 44.09M / 93.39M (47.2%) |
| P2 | 21 (1 no second pass, abstains) | 10 | 11 | 1 / 1 / 1 | 22.67M / 93.39M (24.3%) |

Both pass the ≥20% sweep-work proxy and the minimum counts of positive and eligible paid-stop instances. P0 fails the ≤10% miss limit and the no-severe-miss limit; P2 meets the miss fraction exactly but fails the severe-miss limit. Of P2's 22.67M predicted saved ticks, only 19.22M come from truly zero-yield suffixes; this is an oracle decomposition, not a third rule. That single miss contains 139/341 of the panel's P2-late units and 488/1,347 of its P2-late equivalences. The 22.67M proxy is only 0.30% of the panel's 7.47B total work ticks. Sweeping actually took 1.017 s of 27.026 solver-reported seconds (3.76%); time per pass is not available. Neither the tick fraction nor that whole-feature time share is a measured speedup. All startup passes offered 100k mini+setup ticks; in this panel the entire pass cost 189k–670k work ticks because the offer excludes other sweep work.

### Real early opportunities, then late hits

- **Miter `bd402997`, seed 1001:** at conflicts 0 and 230, each pass built five environments; together they made 126 mini-queries and spent 200,109 mini+setup ticks (860,021 total sweep ticks), with no units or pairs. The next pass at conflict 18,000 built 246 environments at the **same depth 2**, found 139 units and 488 pairs, and cost 3,456,618 sweep work ticks. This is not an empty-queue miss or merely the result of treating one pair as meaningful. On the four additional orders (11/12/13/14), all four already yielded at startup, so both rules spared them. One instance supplied five orders; the severe miss is order-dependent rather than universal on this formula.
- **Crafted CEC `0876c518`, seed 1001:** 37 startup environments and 423 queries found nothing. The second pass found three pairs at 386 conflicts, preserving the 94 more that followed under P2. All five orders had no startup yield and went on to find 97–115 pairs, first hit in round 2 at conflicts 386–907. P0 missed 5/5, four severely; P2 preserved 5/5. These four additional orders of each missed instance were selected after the main panel and never added to its denominator.
- **G3 equivalence-chain `9cd3acdb`:** five of five had real early opportunities (931–942 startup queries and another 1,306–3,115 queries in round 2). All five were zero at P2, and all had another executed pass. Seeds 11/12/13/14 first hit at 18,000–18,004 conflicts, finishing with respectively **1/0, 54/134, 76/99, 153/68** units/pairs; seed 1000 was still zero at 40k. P2's nominal suffix saving is 47.68M ticks, but only 7.09M of that comes from the zero-yield order. G3's zero through 10k was correct at that horizon, not a zero-yield instance classification.
- **Other G3 leads:** multiplier `ce4345ce` and xor-chain `37382b66` both hit at startup and still had meaningful later yield on 5/5 orders each. The old two-positive/one-zero picture cannot calibrate an early rule: here the apparent zero becomes a late positive on four orders. The two new misses and three G3 leads each have five orders, but each is still one formula.

[Fresh cell ledger](SweepEvidence/fresh-cells.tsv) and [pass ledger](SweepEvidence/fresh-rounds.tsv) include all positive, zero and empty observations, actual conflicts, input-byte SHA-256s, scope markers, mini-query outcomes and work. [Follow-up cells](SweepEvidence/replication-cells.tsv) and [passes](SweepEvidence/replication-rounds.tsv) contain only the eight additional executions. The miter, crafted CEC and equivalence-chain observations establish that a startup-zero call and even a subsequent tested-zero call can precede substantial yield. More work and a later host state both change between passes; this diagnostic does not isolate the marginal effect of each.

## Independent checks on what “zero” means

[Archive ledger](SweepEvidence/archive-cells.tsv), 60 cells derived from existing logs, not reruns. Its 1M-floor native and Kissat rows are **not** pooled with the 100k G3 profile; the reference's Kitten work units are not comparable to native whole-pass ticks.

| Existing lane, five orders per instance | Early observation | Later observed outcome |
|---|---|---|
| SweepParity xor-chain `37382b66`, native / Kissat | Startup hit on 5/5 each | 1,698–1,934 / 3,312–4,062 pairs by 100k conflicts |
| SweepParity fpga `10f58658` and Brent `18babbd2`, native / Kissat | Tested startup zeros on all 20 arm-copies | No units/pairs through each endpoint (fpga terminates; Brent 5k). P0 could avoid 13.06M/48.27M and 31.94M/70.37M native sweep ticks respectively. P2 avoids none there because there is no third pass. |
| SweepUnits dense `0c9da400` and `74931e82`, Kissat | Zero queries by 20k, initially no eligible seed | At 120k: 9/10 have 26–167 units, with one pair on one copy; the tenth has still never queried. At checked SAT termination: all ten have 120–477 units. |
| Same dense cases, stock native | Tested startup zero on 10/10 with much narrower environments | Remain zero on all ten through checked SAT termination. The summed 120k-prefix sweep cost is 30.01B work ticks; combined sweep time to the separate terminal endpoints is 615.0 s. |
| Same dense cases, archived wider native with lifted mini conflict cap | Startup empty on 10/10 although index construction costs work | 8/10 yield units by 120k, 10/10 by checked termination (17–149 units); 0.856B sweep ticks at the 120k prefixes. |

Thus a naive rule that stops on an empty startup pass would discard known late units in both dense instances under the reference and wider native profiles, while neither guarded rule makes an early stop decision there. This is **different** from the fresh miter and equivalence-chain misses, where both guarded checkpoints had real tests. Cheap queries on the narrow native lane did not certify that the larger environments would fail. [SweepUnits](2026-11-24-SweepUnits.md) already explains the signed-occurrence eligibility, cap growth, extraction and per-query limits; this study does not re-attribute those effects. [SweepParity](2026-11-24-SweepParity.md) already measured the benefit of raising the floor **after a hit** under another profile; the present negative result about stopping after no hit does not contradict that experiment.

## Reproduction and scope

From the research worktree on the frozen project snapshot `68f767f`:

```sh
script=docs/experiments/SweepEvidence
manifest=benchmarks/sets/dev-race.tsv
copies=/tmp/sat-bench-scr
solver=/tmp/sat-hour-c87b8cb/solver
root=/dev/shm/SweepEvidence
rep=/dev/shm/SweepEvidence-replication
/usr/bin/time -f 'driver_wall=%e user=%U sys=%S' \
  uv run --no-project "$script/run.py" "$manifest" "$copies" "$solver" "$root"
/usr/bin/time -f 'driver_wall=%e user=%U sys=%S' \
  uv run --no-project "$script/run.py" --replicate-misses "$manifest" "$copies" "$solver" "$rep"
/usr/bin/time -f 'analysis_wall=%e user=%U sys=%S' \
  uv run --no-project "$script/analyze.py" "$root" /tmp/SweepParity /tmp/SweepUnits "$root/tables" "$rep"
```

The runner verifies solver SHA-256 `de55954cf0247d20b5de21ae62e16367ea6fa873d2a61162a2245e6e383bc912`. Manifest SHA-256: `8534a39feed9b64e985c60b8ea5790d4d6ac890c1c9be450d97a2d4c6aad1b9a`. Inputs are the existing development renamings (seeds in the ledgers). Per-cell command: `sat-solver --sweep --sweep-min-effort 100000 --sweep-trace --conflicts 40000 -n INPUT`, 45 s process guard, one unlocked solver at a time on the shared Ryzen 9 9950X machine. Bulk raw logs and process ledgers are under `$root` and `$rep`. A first attempt in `/tmp` hit EDQUOT on the first cell and left no complete process record; it was replaced by the `/dev/shm` run. Timed driver wall: 73.27 s primary + 25.52 s follow-up; summed child wall/CPU 98.70/97.27 s; archival/trace analysis 0.04 s wall; new checker time **zero**. All 45 fresh pass timelines reconcile with their aggregate sweep work and unit/pair counters. Fresh terminal statuses are **unchecked** (no model/proof emitted, no solve-count or correctness claim); archive verified outcomes inherit the original checker records and are not new checks.

**Stop:** both kinds of prediction were decided by the preregistered gate, archival checks and renaming follow-up are complete, and no dev-confirm intervention was triggered. This rejects these fixed early-zero gates as safe filters under the measured profile and horizon. It does not exclude better forecasts using state or work signals, show that lost yield alters SAT/UNSAT solve time, generalize to all development families, or support extrapolation past 40k. No held-out data, trained classifier, production change or tuned follow-up gate.
