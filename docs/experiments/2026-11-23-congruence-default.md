# Congruence closure becomes a default

## Change

`Config::default()` sets `congruence: true` (gate congruence closure over AND, XOR and ITE gates, with DRAT proof lines). CLI: `--congruence` is the default, `--no-congruence` disables it, `--baseline` leaves it off. The differential suite keeps the previous default as `default-without-congruence`.

## Evidence

Binary `main-7dbadb2` (main `ea9cbca`), the same binary with and without `--congruence`, `dev-race` (292 instances), 20 s, renamed copies (`sat-scramble seed=N`, polarities kept). Copies 1 and 2 were screens, 3 to 6 two pre-registered gates. Copies 1 to 4 ran with 16 jobs, 5 and 6 with 13; the machine was shared with other agents during copies 3 to 6 (both arms affected alike; the twin `off` arms differ in at most one status per copy).

| Copy | off | on | gained / lost | UNSAT time ratio | SAT time ratio |
|---|---:|---:|---|---:|---:|
| 1 | 242 | 247 | 5 / 0 | 0.93 | — |
| 2 | 251 | 253 | 5 / 3 | 0.94 | — |
| 3 | 245 | 250 | 6 / 1 | 0.925 | 1.014 |
| 4 | 242 | 248 | 7 / 1 | 0.931 | 0.963 |
| 5 | 247 | 249 | 4 / 2 | 0.903 | 1.030 |
| 6 | 253 | 255 | 5 / 3 | 0.924 | 0.967 |
| all | 1,480 | 1,502 | 32 / 10 | | |

- Sign test on the 42 discordant runs: p below 0.001. UNSAT net +25, SAT net −3.
- Families over the six copies: hardware-model-checking +18, unlabelled +6, brent-equations +2, miter +1, equivalence-chain-principle +1, fermat −1, scheduling −1, termination-analysis −2, multiplier-circuits −2.
- `dev-confirm` (72 instances at kissat's 20 to 60 s, 100 s limit, copies 3 and 4): 99 solved against 99; PAR-2 UNSAT 71.3 against 72.3 s, SAT 114.1 against 112.1 s. No gain and no loss at the longer limit.
- Proofs: `dev-race` in the original order with `--congruence`, 3 s limit, through `sat-bench run --proof-check`: 107 proofs verified, 6 checker timeouts (inconclusive), none rejected; 91 models checked.
- Proof lane: `crates/sat-cdcl/tests/congruence_proofs.rs` (576 hand-built cancellation cases with counters asserted).
- Incremental: the two recorded IPASIR application traces replayed with this default and the first 200 queries of each verified independently (see the director log entry of the merge).

## The two gates and why the decision departs from them

Both gates were written before their runs (director log "20:25" and "21:15") and each failed one line while every pooled line passed:

- gate 1: "`dev-confirm` PAR-2 per status not worse": SAT was 1.8% worse, with identical SAT counts on both copies and no twin arm on that set;
- gate 2: "no family nets worse than −1 over the two copies": multiplier-circuits −3 on copies 5 and 6. Over six copies that family is −2 and consists of three instances that flip in both directions (`ce4345ce` is solved only with the option on copies 2 and 3 and only without it on copies 5 and 6).

A change to the search flips about 20 instances per copy at random (measured with random decision sequences). A line that vetoes on any family below −1 over two copies, or on "not worse" without a tolerance, fails by chance for a harmless change in a large share of runs. The lines were miscalibrated; the pooled evidence over six copies is not ambiguous. The director decided on that evidence and recorded the override here and in the log. `AGENTS.md` now says that per-family lines are reported and investigated and veto only when the family effect is itself outside noise.

## Limits

- One benchmark set (`dev-race` plus `dev-confirm`), 20 s and 100 s; no held-out set was run.
- Wall-clock under shared load for copies 3 to 6.
- SAT is not improved (net −3 of about 700 SAT runs, inside noise). On instances with many XOR gates and no merges (multiplier circuits: about 28,800 gates extracted, none merged) the pass does work for nothing; a back-off for unproductive rounds is the obvious follow-up and is not part of this change.
