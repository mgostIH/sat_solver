# Factoring transfer to the unchanged solver

## Method

SBVA is pinned in `scripts/fetch-tools.sh` and `tools/VERSIONS` to
`35e74d02aa1b0970d53fef1c86171e596d0da453`; Eigen 3.4.0 is downloaded with
its SHA-256 checked. SBVA's upstream README documents `-p` as a DRAT proof,
`-t` as a graceful time cap, `-s` as a replacement cap, and `-n` as disabling
heuristic tie-breaking in favor of variable order. There is no random seed
option. `-t` is checked between iterations using whole-second wall-clock time;
its stopping point can therefore change under load even with identical input.
The experiment uses the default structural tie-breaking, `-t 10`, and an outer
20-second subprocess timeout. An externally killed or failed preprocessing run
is not treated as a successful preprocessing result.

The full `fetch-tools.sh` invocation was stopped by the harness's 300-second
command timeout while rebuilding the reference tools; it did not reach SBVA.
For this run SBVA was built directly from the pinned checkout with upstream
`make`, after downloading and SHA-256-checking the same Eigen archive. The
existing pinned reference binaries were used. Thus the new fetch-script path
itself has not been exercised end to end in this run.

The lost cohort is `/tmp/lost81/*.cnf.xz`. The 40 controls are selected by
round-robin over sorted family names and hashes among the `now` dev-race runs
reported `sat_verified` or `unsat_unchecked` within 20 seconds, excluding the
lost instances. Five lost instances from distinct families are renamed with
Python `random.Random(20261122)` and their clauses shuffled. The precise cohort
and per-instance results are written under `/tmp/factor/experiment/`.

Each original arm has a 60-second subprocess wall limit. For preprocessed arms,
measured preprocessing wall time is subtracted from the solver's 60-second
budget; preprocessing is performed once and shared across hosts. The preprocessing
cost includes output creation, but not benchmark decompression or independent
validation. Our solver uses `-q --seed 0`; CaDiCaL is run both normally and
with `--factor=false`; Kissat is a reference. SAT assignments are checked
against the original input, not merely against SBVA's CNF; for renamed inputs,
the inverse permutation is applied before checking against the source.
CaDiCaL may print a partial witness because its default witness printer omits
extension variables. For such a witness, the postprocessing step fixes all
printed original-variable values as units on the original formula, requests a
completion, and checks that completion against the original plus units. A
failure or timeout in completion is not counted as a verified SAT witness.
This CaDiCaL 3.1.0 build reports `--factor=bool ... [false]` in `--help`,
so its default and explicit `--factor=false` arms are the same configuration;
their difference is only run-to-run wall-time noise, not a factor ablation.
UNSAT remains unchecked except where a composed proof is explicitly verified.
Work-ticks are printed even with `-q`; conflicts require separate non-quiet
replays, which may time out under shared-machine load. Wall times include
contention and are exploratory, not CPU-normalized.

Commands (from the worktree root):

```sh
nice -n 10 scripts/fetch-tools.sh
nice -n 10 uv run scripts/factor-transfer.py > /tmp/factor/experiment.log 2>&1
nice -n 10 uv run scripts/factor-transfer.py --post > /tmp/factor/post.log 2>&1
```

The proof replay uses `sbva -i ORIGINAL -o REDUCED -p PREP.drat -t 10`, then
`main-ede338a -q --seed 0 --proof-format text REDUCED SOLVER.drat`; the text
proofs are concatenated in that order and checked with `drat-trim ORIGINAL
PREP.drat -t 3000`. A checker exit status alone is not a pass: only an explicit
`s VERIFIED` is counted. Proof files are deleted immediately after checking.

## Results

The table counts claims, with UNSAT claims unchecked unless covered by the
proof checks below. Column order throughout is ours original (O), ours SBVA
(OS), CaDiCaL original (C), CaDiCaL SBVA (CS), CaDiCaL factor-off (CF), and
Kissat original (K). Preprocessing failures count as unsolved, not as fallback
to the original.

| Cohort | N | O | OS | C | CS | CF | K |
|---|---:|---:|---:|---:|---:|---:|---:|
| Lost | 81 | 14 | 25 | 39 | 44 | 38 | 66 |
| Already solved controls | 40 | 35 | 36 | 36 | 35 | 35 | 37 |
| Renamed lost | 5 | 1 | 2 | 2 | 3 | 2 | 5 |

The five renamed instances are paired with the same lost inputs: the
bioinformatics instance changes timeout to UNSAT with SBVA both before and
after renaming; three instances time out in both arms in both forms; and the
`unknown` instance times out in both source arms but is SAT in both renamed
arms. The sample is too small to establish rename invariance, and the latter
case shows that variable/clause order alone can change search outcomes.

The lost cohort therefore has 13 paired gains and two losses for ours, net
+11. Three gains are `or_randxor`, two `puzzle`, two `register-allocation`;
other gains occur in bioinformatics, rbsat, battleship, clique-formulas,
hamiltonian, and multiplier-circuits. The two losses are one hamiltonian and
one termination-analysis; the latter is an SBVA outer timeout. CaDiCaL also
gains, so the effect is not exclusive to our host. The original 20-second
race's lost definition should not be confused with these 60-second arms.

The control cohort has two gains and one loss, net +1. The loss is
`31c4aacd83bfd2aa7a9762a5b463b992` (relational-dependencies), where SBVA
exceeded its 20-second external cap; the original arm solved. The controls
were selected from earlier successful runs, but only 35/40 original replays
solved under this shared-machine run. Median SBVA wall time was 7.53 s lost,
0.85 s controls, 2.67 s renamings; six outer preprocessing timeouts occurred
(five lost, one control). Timing and timeout differences are particularly
vulnerable to contention.

Among successful preprocessings, summed variables/clauses/literals changed
from 1,137,972/10,386,607/30,527,609 to
1,147,530/8,220,065/25,510,813 on lost (76 instances), and from
919,918/4,643,200/12,701,176 to 936,757/4,333,863/12,024,243 on controls
(39 instances). Median lost per-instance counts were
2,485/57,725/180,617.5 before and 2,632/46,635.5/138,539 after; median control
counts were 2,200/15,585/47,520 before and 2,430/11,836/36,093 after.
For the five renamings sums were 149,852/1,271,787/3,367,353 before and
155,613/637,293/2,037,954 after.

### Family results

Each cell is SAT/UNSAT solved. Thus `0/0` means neither was solved, not a
claim that the family contains no such instances.

| Lost family | N | O | OS | C | CS | CF | K |
|---|---:|---:|---:|---:|---:|---:|---:|
| argumentation | 2 | 0/0 | 0/0 | 1/0 | 1/0 | 1/0 | 1/0 |
| battleship | 3 | 1/0 | 2/0 | 2/0 | 2/1 | 2/0 | 2/1 |
| bioinformatics | 1 | 0/0 | 0/1 | 0/0 | 0/1 | 0/0 | 0/1 |
| cardinality-constraints | 1 | 0/0 | 0/0 | 1/0 | 1/0 | 1/0 | 0/0 |
| cellular-automata | 1 | 0/0 | 0/0 | 0/1 | 0/1 | 0/1 | 0/1 |
| clique-formulas | 1 | 0/0 | 0/1 | 0/0 | 0/1 | 0/0 | 0/1 |
| clustered-random | 1 | 0/0 | 0/0 | 0/0 | 1/0 | 1/0 | 1/0 |
| coloring | 1 | 0/0 | 0/0 | 0/0 | 0/0 | 0/0 | 0/0 |
| crafted-cec | 2 | 0/0 | 0/0 | 0/0 | 0/0 | 0/0 | 0/0 |
| cryptography | 2 | 0/0 | 0/0 | 1/0 | 1/0 | 1/0 | 1/0 |
| edge-matching | 1 | 0/0 | 0/0 | 1/0 | 0/0 | 1/0 | 1/0 |
| ensemble-computation | 1 | 0/0 | 0/0 | 0/0 | 0/0 | 0/0 | 1/0 |
| equivalence-chain-principle | 1 | 0/0 | 0/0 | 0/0 | 0/0 | 0/0 | 0/0 |
| fermat | 1 | 0/0 | 0/0 | 0/0 | 0/0 | 0/0 | 0/0 |
| hamiltonian | 5 | 2/1 | 2/1 | 2/1 | 3/1 | 2/1 | 4/1 |
| hardware-model-checking | 4 | 1/0 | 1/0 | 1/3 | 1/3 | 1/3 | 1/3 |
| miter | 1 | 0/0 | 0/0 | 0/1 | 0/1 | 0/1 | 0/1 |
| multiplier-circuits | 6 | 1/0 | 2/0 | 5/0 | 3/0 | 4/0 | 4/0 |
| mutilated-chessboard | 1 | 0/1 | 0/1 | 0/1 | 0/1 | 0/1 | 0/1 |
| oddball-weighing | 1 | 0/1 | 0/1 | 0/1 | 0/1 | 0/1 | 0/1 |
| or_randxor | 6 | 0/0 | 0/3 | 0/0 | 0/4 | 0/0 | 0/5 |
| ordering-principle | 4 | 0/0 | 0/0 | 0/4 | 0/4 | 0/4 | 0/4 |
| phnf | 1 | 0/1 | 0/1 | 0/1 | 0/1 | 0/1 | 0/1 |
| polynomial-multiplication | 1 | 0/0 | 0/0 | 0/0 | 0/0 | 0/0 | 1/0 |
| puzzle | 8 | 0/0 | 0/2 | 0/0 | 0/0 | 0/0 | 0/6 |
| random-circuits | 4 | 0/0 | 0/0 | 3/0 | 2/0 | 2/0 | 3/0 |
| random-graph-xorsat | 2 | 1/0 | 1/0 | 2/0 | 2/0 | 2/0 | 2/0 |
| random-modularity | 1 | 1/0 | 1/0 | 1/0 | 1/0 | 1/0 | 1/0 |
| rbsat | 1 | 0/0 | 1/0 | 1/0 | 1/0 | 1/0 | 1/0 |
| reg-n | 4 | 0/0 | 0/0 | 0/0 | 0/0 | 0/0 | 0/4 |
| register-allocation | 3 | 0/0 | 0/2 | 0/0 | 0/2 | 0/0 | 0/3 |
| subgraph-isomorphism | 1 | 0/0 | 0/0 | 1/0 | 1/0 | 1/0 | 1/0 |
| summle | 1 | 0/0 | 0/0 | 0/0 | 0/0 | 0/0 | 1/0 |
| termination-analysis | 1 | 0/1 | 0/0 | 0/1 | 0/0 | 0/1 | 0/1 |
| unknown | 3 | 1/0 | 1/0 | 1/0 | 1/0 | 1/0 | 1/1 |
| xor-chain | 3 | 0/1 | 0/1 | 0/2 | 0/1 | 0/2 | 0/3 |

Each control family has one instance. All six arms solved the instances in
alloy-vpn-models, battleship, bioinformatics, bounded-model-checking,
brent-equations, coloring, cover, cryptography-cbmc, diagnosis,
dining-philosophers, fdmus, fpga-routing, genurq, glassy-gen, hgen,
matrix-multiplication, minimal-disagreement-parity, modcircuits, mosoi-289,
mutilated-chessboard, oddball-weighing, ordering-principle, p-center,
parity-games, prime-testing, ramseycube, random, random-modularity, scheduling,
and set-covering. The remaining family counts (one instance each) are:

| Control family | O | OS | C | CS | CF | K |
|---|---:|---:|---:|---:|---:|---:|
| clustered-random | 1 | 1 | 1 | 0 | 0 | 0 |
| edge-matching | 1 | 1 | 1 | 1 | 1 | 0 |
| minimal-superpermutation | 0 | 1 | 0 | 0 | 0 | 1 |
| miter | 0 | 1 | 1 | 1 | 1 | 1 |
| multiplier-circuits | 0 | 0 | 1 | 1 | 1 | 1 |
| planning | 0 | 0 | 0 | 0 | 0 | 1 |
| polynomial-multiplication | 1 | 1 | 0 | 0 | 0 | 1 |
| random-csp | 1 | 1 | 1 | 1 | 1 | 0 |
| random-graph-xorsat | 0 | 0 | 0 | 1 | 0 | 1 |
| relational-dependencies | 1 | 0 | 1 | 0 | 1 | 1 |

The renamed-family rows in order bioinformatics, crafted-cec, puzzle,
summle, unknown are respectively `0/0 0/1 0/0 0/1 0/0 0/1`,
`0/0 0/0 1/0 0/0 1/0 1/0`, `0/0 0/0 0/0 0/0 0/0 0/1`,
`0/0 0/0 0/0 1/0 0/0 1/0`, and
`1/0 1/0 1/0 1/0 1/0 1/0` in O/OS/C/CS/CF/K order.

### Search and model checks

All 238 SAT claims were checked against the original: 199 directly and 39
after completing CaDiCaL's partial witnesses with the printed values fixed.
All completions were checked against the original plus those units. SBVA's
fresh variables were projected away; renamed assignments were inverted.

On instances solved by ours in both arms, median SBVA/original work-tick
ratios were 1.000 (12 lost), 1.000 (34 controls), and 0.261 (one renamed).
For separate non-quiet replays, median SBVA/original conflict ratios were
1.000 (12 lost), 1.000 (31 nonzero-conflict controls), and 0.396 (one
renamed). The median conceals large instance-level changes: on lost `f4215829`
ticks fell from 15.21 billion to 0.57 billion and conflicts from 1,185,612
to 104,818, while on `d4e5e0a5` ticks rose from 9.06 billion to 18.69
billion and conflicts from 772,889 to 1,246,207. This shows search effects
as well as formula-size reduction, but does not isolate either mechanism as
the sole cause of the gained solves. Ticks below are from the measured quiet
arms; conflicts are from separate uncharged non-quiet replays.

The underlying structured BVA approach is described by Haberlandt, Green and
Heule, SAT 2023, [DOI:10.4230/LIPIcs.SAT.2023.11](https://doi.org/10.4230/LIPIcs.SAT.2023.11).

| Cohort | Hash prefix | Original ticks | SBVA ticks | Original conflicts | SBVA conflicts |
|---|---|---:|---:|---:|---:|
| lost | 2dd79829 | 25738024717 | 30315965369 | 1540035 | 1891049 |
| lost | 2e587b60 | 36750326081 | 36750326081 | 3431961 | 3431961 |
| lost | 32f9e6d8 | 4796127875 | 4796127545 | 409809 | 409809 |
| lost | 362d153b | 8323495414 | 2237798196 | 345826 | 71054 |
| lost | 546f8e06 | 3275972184 | 3275972184 | 328696 | 328696 |
| lost | bbfed897 | 8712898064 | 3430794638 | 568662 | 235639 |
| lost | c569d4b2 | 9015536046 | 2990082334 | 694552 | 287572 |
| lost | d4e5e0a5 | 9060394210 | 18693063741 | 772889 | 1246207 |
| lost | dea0f4c1 | 9801492004 | 9801492004 | 1042504 | 1042504 |
| lost | e7343148 | 9390904632 | 9390904632 | 289818 | 289818 |
| lost | f296fe70 | 7171943683 | 4846598320 | 519109 | 332818 |
| lost | f4215829 | 15209614942 | 573494820 | 1185612 | 104818 |
| control | d7f01fd4 | 127656927 | 95775252 | 4877 | 2148 |
| control | 58e73745 | 259818412 | 210859790 | 65872 | 40700 |
| control | 47e6da5b | 355607196 | 185877188 | 58071 | 33538 |
| control | 0b2619b4 | 19960810 | 20389046 | 4361 | 4390 |
| control | 18babbd2 | 1052200683 | 1052200683 | 153627 | 153627 |
| control | 8d6d41e7 | 1369143596 | 1687836787 | 208367 | 248126 |
| control | 9c343006 | 1356893 | 1356893 | 2128 | 2128 |
| control | 0928111a | 8500 | 8500 | 27 | 27 |
| control | 437a986d | 206622398 | 150406627 | 24638 | 18570 |
| control | 378a11a9 | 160926854 | 158271647 | 1790 | 1790 |
| control | 137ce786 | 45208 | 44848 | 5 | 5 |
| control | 20002310 | 717772094 | 310306023 | 57944 | 23738 |
| control | 3339c8f9 | 135500747 | 135500747 | 42907 | 42907 |
| control | 10f58658 | 10916898 | 7554058 | 2887 | 2751 |
| control | 039b45f4 | 1288249 | 1288249 | 1020 | 1020 |
| control | 3f9eb8a8 | 111689595 | 111689595 | 34622 | 34622 |
| control | 072785fd | 455129744 | 455129744 | 91013 | 91013 |
| control | 037d21e0 | 56408684 | 26573713 | 10893 | 2516 |
| control | 2ecabde9 | 807260 | 807260 | 0 | 0 |
| control | b1afc919 | 39644714 | 230254985 | 13025 | 62805 |
| control | 1167631f | 2688531 | 2688531 | 617 | 617 |
| control | 5e4c0a8e | 205108748 | 205108748 | 56511 | 56511 |
| control | 8f391f2b | 1617162617 | 1617162617 | 122950 | 122950 |
| control | 7a02ff85 | 495454649 | 495454649 | 213493 | 213493 |
| control | 1a936d41 | 144439 | 80539 | 0 | 0 |
| control | 3daaf7b1 | 580536 | 498188 | 116 | 142 |
| control | cf71149e | 78792096 | 155841559 | 1132 | 15535 |
| control | 3aa8748c | 782291790 | 782291790 | 28244 | 28244 |
| control | 02b69d0e | 789291 | 789291 | 0 | 0 |
| control | 29b9cdc4 | 1185874342 | 1185874342 | 190017 | 190017 |
| control | 39d298a2 | 719696299 | 1985222234 | 175139 | 338119 |
| control | 4a208e84 | 1482116 | 1481849 | 949 | 949 |
| control | 829d75d6 | 1682410750 | 1269216142 | 90335 | 81107 |
| control | 75cc1f02 | 2988759905 | 3971626704 | 294060 | 342852 |
| rename | 0bc5a5c4 | 8772146413 | 2293044340 | 730128 | 288938 |

### Proofs

Sixteen distinct composed UNSAT proofs were checked with explicit `s VERIFIED`
and checker exit 0: nine lost and seven controls. All are SBVA followed by
our solver; these are proof-mode replays, not the exact no-proof measured runs.
The SBVA proof, reduced CNF and solver proof were deleted after checking.
Verified lost hashes:

`246afd75cb97a21144f368c00252a656`,
`4fdcf4248a332c1c9a89d37439c879a9`,
`049072033960eab882a3b0933d414f36`,
`758f9ed67b4d2068c209157335e07266`,
`b09585f2346c207e9e14a3daf0de46cf`,
`587ac25d93492c61eebb72cb258ba173`,
`2e587b60ddaab9f66380b045119e5086`,
`4dc92cc97ebbe9230020a89efbbdcfb1`, and
`cb2e8b7fada420c5046f587ea754d052`.

Verified control hashes:
`0928111a3d5d5ce05dffb83cb5982eba`,
`3daaf7b12568b19f3ff4a8916de749a7`,
`9c34300615109a8f111055a9b48c13d6`,
`0b2619b4f0508bd2c53b2d1122825cc4`,
`4a208e84509d3715094eed49ff3b5ec3`,
`58e73745a4af8955a05855fb416bc1a7`, and
`1a936d41e3439d602c3ddcf96458a38c`.

## Interpretation of the host implementation

Kissat's `src/factor.c` connects eligible irredundant short clauses in dense
mode, filters candidates by occurrences, schedules candidate literals, grows
matched quotients, and chooses a quotient maximizing clause-count reduction
(`best_quotient`, lines 607–643). It adds a fresh literal, binary divider
clauses and quotient clauses before deleting the old clauses (`apply_factoring`,
lines 708–839). Structural path scores can break candidate ties (lines 256–322).
It bounds effort in factoring ticks, marks changed literals, delays passes, and
returns to sparse mode (lines 897–955 and 1068–1130). A native pass would also
need proof logging and model extension, plus safe integration with our existing
inprocessing and indexing; external SBVA evidence alone cannot establish the
cost or benefits of that integration.

**Recommendation:** build an experimental, disabled-by-default native factor
pass with a tight deterministic tick budget, rather than enabling broad
preprocessing by default. The net 11/81 transfer and 13 paired gains justify
a focused prototype, especially on `or_randxor`, puzzles and register
allocation. Prioritize short irredundant-clause rectangles and bounded
clause-reducing replacements, proof/model correctness, and control-cohort
regressions; then rerun paired tick-limited races and composed proofs. Do not
assume the pass will reproduce external SBVA: it runs at a different stage,
uses different scheduling and tie-breaking, and has nontrivial startup and
integration cost. The no-gain `reg-n` subset and the order-sensitive
renaming control limit generalization.
