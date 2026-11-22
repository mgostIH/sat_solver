# Native bounded factoring

## Method

The mechanism and original outcome tables below are for commit `2f1f92415e`,
before the subsequent review fixes. The final-code outcome replay is reported
in the review follow-up.

The opt-in root pass follows the occurrence-ordered candidate and quotient-growth
scheme in Kissat 4.0.4 `src/factor.c:151–175,211–235,325–497`. Like its
non-structural default, tied next factors prefer larger occurrence lists; the
best strictly decreasing quotient is selected by clause reduction
(`factor.c:607–643`). Eligible irredundant clauses are at most five literals
(`src/options.h:60`). Unlike Kissat's dynamic heap, the initial occurrence
order is fixed for the pass. Our 100-million-tick initial budget is lower than
Kissat's default 700 million (`options.h:59`); the pass runs once at initial
preprocessing, not on subsequent probe rounds (`src/probe.c:26–42`,
`factor.c:1068–1129`). The global work counter includes the pass's ticks.

Each fresh literal is introduced by the divider clauses with the fresh pivot
first, followed by quotient clauses with the opposite pivot, then the replaced
clauses are deleted (`factor.c:708–745,822–838`). The public variable map
keeps later user variables distinct from internal extensions. Models project
away extensions after the existing elimination reconstruction; incremental
restoration operates on internal indices.

Machine: Ryzen 9 9950X, shared with a concurrent confirmation run. Commands use
`nice -n 19`; work-tick limits are deterministic work limits, not wall-time
comparisons. Baseline is `cf29b6d`, frozen binary `/tmp/ab-bins/main-ede338a`.

## Mechanism

The table covers every puzzle, or_randxor, reg-n and register-allocation
instance whose `no-factor` Kissat ablation timed out in
`runs/kissat-ablation-lost81.jsonl`. Native counts are fresh variables and net
clauses/literals removed by the pass after our regular subsumption. SBVA counts
are the final-minus-original variable count and original-minus-final
clause/literal counts from `/tmp/factor/experiment/*/prep.json`, with the
10-second wall-capped transfer setup in
[the transfer note](2026-11-22-factor-transfer.md); preprocessing effects and
budgets are not identical. Kissat counts are `factored` from fresh replays with
`tools/bin/kissat -s INPUT` (180-second wall cap). SBVA `—` denotes
preprocessing failure or timeout.

| Family | Hash prefix | Native vars | Native clauses | Native literals | SBVA vars | SBVA clauses | SBVA literals | Kissat factored |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| puzzle | 0a5ae0d5 | 2552 | 131581 | 263162 | 5 | 301471 | 602926 | 1623 |
| or_randxor | 0be1e12a | 490 | 4549 | 18984 | 496 | 4549 | 19008 | 495 |
| or_randxor | 0ef029cb | 414 | 3872 | 16112 | 421 | 3873 | 16146 | 421 |
| reg-n | 1ea68d00 | 2 | 16374 | 49132 | — | — | — | 318 |
| reg-n | 1f44da35 | 9 | 25566 | 76732 | — | — | — | 294 |
| register-allocation | 246afd75 | 77 | 704 | 1408 | 77 | 704 | 1408 | 77 |
| reg-n | 303ba611 | 9 | 25308 | 75960 | — | — | — | 294 |
| puzzle | 4262cde7 | 1506 | 58770 | 117540 | 41 | 170381 | 340747 | 914 |
| puzzle | 4dc92cc9 | 1482 | 56680 | 113360 | 357 | 243367 | 486723 | 887 |
| or_randxor | 4fdcf424 | 418 | 3931 | 16472 | 422 | 3931 | 16488 | 420 |
| reg-n | 4ffb80a0 | 2 | 16374 | 49132 | — | — | — | 318 |
| or_randxor | 758f9ed6 | 514 | 4878 | 20304 | 517 | 4878 | 20316 | 516 |
| or_randxor | 828e1066 | 465 | 4247 | 17732 | 471 | 4247 | 17756 | 469 |
| puzzle | 9e272266 | 1535 | 56720 | 113440 | 39 | 179084 | 358154 | 1029 |
| register-allocation | af1e84bc | 168 | 3024 | 6048 | 168 | 3108 | 6216 | 182 |
| register-allocation | b09585f2 | 77 | 1287 | 2574 | 77 | 1287 | 2574 | 77 |
| puzzle | b5ad6953 | 1266 | 131589 | 263178 | 0 | 367800 | 735580 | 2026 |
| puzzle | bcb2104a | 2219 | 105638 | 211276 | 23 | 269066 | 538115 | 1295 |
| puzzle | c76f3c6c | 1446 | 51235 | 102470 | 64 | 179513 | 359013 | 855 |
| or_randxor | e6d24729 | 444 | 4089 | 17064 | 448 | 4089 | 17080 | 446 |

Native preprocessing command: `target/release/sat-solver --factor --seed 0
--write-simplified /tmp/factor2/reduced.cnf INPUT`. The four reg-n instances
hit the 100-million-tick pass budget. Raw records:
[`native`](2026-11-22-factor-native-mechanism.jsonl) and
[`Kissat`](2026-11-22-factor-native-kissat.jsonl).

## Original tick-budgeted outcome

Paired sequential arms, four concurrent pairs, seed 0, 5,300,000,000
work-ticks per arm and a 900-second safety timeout. The 81 lost inputs are
the transfer cohort; the 40 controls are `benchmarks/sets/dev-control.tsv`,
which is a different control selection from the transfer note. SAT models are
checked by the CLI against the input; UNSAT outcomes here are unchecked
claims, apart from the separate proof replays below. No run hit the wall
timeout or lacked a work counter, and there were no paired status
disagreements. The reported total ticks include unsolved runs and overshoot.

| Cohort | Arm | SAT | UNSAT unchecked | Solved | Total work-ticks | Median solved work-ticks |
|---|---|---:|---:|---:|---:|---:|
| Lost (81) | default | 2 | 0 | 2 | 426773703485 | 4036050029.5 |
| Lost (81) | factor | 8 | 11 | 19 | 366807843809 | 1906197872 |
| Control (40) | default | 10 | 19 | 29 | 78192003316 | 100742550 |
| Control (40) | factor | 10 | 20 | 30 | 69297842181 | 57451745.5 |

There were 17 paired gains and zero losses on lost; control had one gain and
zero losses. Among instances solved by both arms, the median factor/default
tick ratio was 0.993 for the two lost and 1.003 for the 29 controls. Lost gains
were battleship 2, bioinformatics 1, clique-formulas 1, edge-matching 1,
hamiltonian 3, oddball-weighing 1, or_randxor 3, phnf 1,
random-graph-xorsat 1, register-allocation 2, and unknown 1. Neither arm
solved the eight puzzle or four reg-n inputs at this budget.

The earlier SBVA transfer's lost result was 14 to 25 solved with a 60-second
wall budget (13 gains, two losses); this tick-budgeted 2 to 19 is not a
head-to-head comparison of methods or wall speed. The raw paired records are
[`factor-native-ticks.jsonl`](2026-11-22-factor-native-ticks.jsonl). Commands:

```sh
<bin> -q --tick-limit {ticks} --seed {seed} {input}
<bin> -q --factor --tick-limit {ticks} --seed {seed} {input}
```

These findings justify retaining factoring as an opt-in experiment, not making
it the default; the puzzle and reg-n mechanism gaps remain visible above.

## Correctness

`cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, and
`cargo test --release` passed. Differential tests include 200 random small
formulas with a forced factoring matrix, checked against brute force for factor
alone, with elimination, with probe and substitution, and with sweep; a
separate test exercises later user variables, assumptions and failed cores
under the same combinations.

The original and modified default binaries produced identical common counters
and statuses at `--conflicts 5000 --seed 13` on the four designated `/tmp/diag`
inputs. Their paired work ticks were 28811644, 15395126, 9344721 and 12005315.

On that generated matrix, additional `drat-trim` replays with `--factor
--no-subsume` combined separately with `--eliminate`, `--probe --substitute`,
and `--sweep` also reported `s VERIFIED`; each introduced one variable.

For generated matrix UNSAT, `drat-trim -t 3000` returned `s VERIFIED` and exit
0. Five factor-sensitive UNSAT replays used `--factor --no-subsume --seed 0
--proof-format text`, followed by `tools/bin/drat-trim ORIGINAL PROOF -t 3000`.
All returned exit 0 and explicit `s VERIFIED`; their factor-variable counts
were: `04907203` 615, `246afd75` 77, `4fdcf424` 418, `758f9ed6` 514 and
`b09585f2` 77. The no-subsume setting ensures factoring was actually exercised
in these proof runs. A checker timeout with exit 0 was not counted as verified.

## Review follow-up

The follow-up fixes cache the projected model at solve time, avoid growing an
already-unsatisfiable solver, and keep the identity failed-assumption fast
path. Factoring now charges index setup and quotient snapshots, uses
literal-indexed factor marks, and polls a latched interruption during scans and
immediately before the atomic replacement. Regression tests cover these paths.

After the fixes, fmt, clippy with `-D warnings`, and release tests passed; the
four default-trajectory replays again matched. The generated matrix and
factor-sensitive `4fdcf424` and `758f9ed6` proofs all returned explicit
`s VERIFIED` and checker exit 0; their fresh-variable counts were 1, 418 and
514. On the review's 1,200-variable clique, `--time-limit 0.5` returned
UNKNOWN in 0.540 seconds under shared load; `--tick-limit 3597001` stopped with
3,597,001 total work-ticks and one factoring tick. Timing is a responsiveness
observation, not a performance comparison.

A further review found that scan-cap exhaustion discarded the best completed
matrix. Commit `cacb27cc57` reserves its installation work when the snapshot
is recorded; deadline, termination and user-limit checks still guard the
atomic rewrite. On the 1,200-variable clique, the revised pass spent exactly
100,000,000 factoring ticks, introduced one variable and removed 25,871
clauses; `1ea68d00` again introduced two and removed 16,374. The cap-expiry
and external-interruption paths have regression tests.
Fmt, clippy, release tests and the four default-trajectory replays passed
again. The generated proof and the `4fdcf424` and `758f9ed6` proofs were
rechecked with explicit `s VERIFIED` and exit 0.
The measurement binary SHA-256 was
`2d3cf43986cc83fc042234369214326d168704572d8788793826772c5f1bd704`.
The final clique deadline and work-limit replays returned UNKNOWN in 0.547 s
and at 3,597,001 work-ticks respectively, with no replacement in either run.

### Final-code tick-budgeted outcome

The paired 5.3-billion-work-tick, seed-0 experiment was rerun on code commit
`cacb27cc57` with the same 81 lost and 40 `dev-control` instances, commands,
four-worker concurrency and 900-second safety timeout as above. There were no
wall timeouts, missing tick counts or paired status disagreements. The CLI
checked SAT models; UNSAT claims in this table are unchecked.

| Cohort | Arm | SAT | UNSAT unchecked | Solved | Total work-ticks | Median solved work-ticks |
|---|---|---:|---:|---:|---:|---:|
| Lost (81) | default | 2 | 0 | 2 | 426773703485 | 4036050029.5 |
| Lost (81) | factor | 8 | 11 | 19 | 366846082921 | 1906428027 |
| Control (40) | default | 10 | 19 | 29 | 78192003316 | 100742550 |
| Control (40) | factor | 10 | 20 | 30 | 69447190255 | 57482318.5 |

The final replay again has 17 gains and no losses on lost, one gain and no
losses on controls. Among the two lost and 29 control instances solved by both
arms, median factor/default tick ratios were 0.993 and 1.003 respectively.
These tick-capped results are not directly comparable to the SBVA transfer
table's 60-second wall limits. Raw records:
[`factor-native-final-ticks.jsonl`](2026-11-22-factor-native-final-ticks.jsonl).
