# Hard frontier: structure and external reasoning

## Hypothesis and scope

The stage-1 hard screen (`2026-11-23-hard-transfer.md`) found no paired gains
in rooks, perfect-matching, interval-matching or tournament from any of four
arms; sgen had one SBVA gain. A family flip is at least three new solves
against plain kissat at 120 s. Here we characterize the same five sorted-hash
instances per family, add cutting-planes, PR and CaDiCaL BVA, and use Gaussian
elimination on the two control families where parity was detected. The sgen
baseline was **not** zero for every arm: SBVA solved `245e9b5c` in stage 1.
No held-out instances or Rust solver changes.

## Structural evidence first

The table aggregates all five instances per family (45 total), rather than
pretending the numbers are per-instance. Exact per-instance histograms and
structure counts are saved in `2026-11-23-hard-structure-features.jsonl`.
GBD filenames and author fields are from `candidates-v2.tsv` and `.cache/gbd/meta.db`;
the input CNF headers of these 45 instances contain no description comments.
The filename identifies the task; where more precise semantics cannot be derived
from it, the interpretation is explicitly an inference. V/C ranges are minimum
to maximum variables/clauses (the harness can increase the declared variable
count if an input refers to a larger variable). Histogram is `length:total`,
across five inputs; for interval-matching long lengths are summarized as `3+`.
The exact histogram is in the raw feature records. A=number of greedily packed,
variable-disjoint negative-binary AMO cliques of size ≥3; E=how many of those
also have a matching positive clause of length ≤12 (exactly-one); K=complete
negative-triple at-most-two encodings on four variables; X=complete CNF parity
patterns of length 3 or 4. These are conservative lower bounds, not complete
cardinality/XOR detection; AMOs sharing variables, mixed-sign constraints,
longer XORs, and AMK other than size-four at-most-two are missed. A pattern
may be a redundant accidental constraint; 4-XOR counts can overlap. Symmetry
reports stage-1 Satsuma `dejavu_gens`, row and symmetry-unit ranges across the
five inputs; orbits are not printed by the tool in this configuration.

| Family (GBD author; filename evidence) | V / C range | Clause histogram, summed | A / E / K / X | Symmetry: generators; rows; units | Natural next reasoning [INFERENCE] |
|---|---|---|---|---|---|
| rooks (manthey; `rook-46`…`rook-59`) | 101473–212220 / 391269–824754 | 1:5, 2:816824, 3:2404870, 46:92, 54:108, 55:55, 59:118 | A279 sizes 3–59; E0; K0; X0 | 0; 0; 0 | counting/extended resolution for placement; long clauses exceed E detector limit |
| perfect-matching (reeves; `randomG-*n16`…`n18`) | 305–417 / 513–824 | 2:3275, 5:4, 6:9, 7:12, 8:25, 9:25, 10:16, 11:15, 12:1 | A118 sizes 3–13; E1 size 6; K0; X0 | 0; 0; 0 | counting, matching parity/odd-set, or PR; do not equate AMO alone with complete matching |
| interval-matching (gao; `intervals*`) | 2449–2630 / 52709–64446 | 1:8, 2:302508, 3+:410 | A386 sizes 3–51; E0; K0; X0 | 98–223; 1–22; 38–221 | counting and symmetry; many binary incompatibilities |
| tournament (heule; `TT7F-33-*`) | 5984 / 307868–577080 | 2:24254, 3:12543, 25:390024, 31:1173795, 34:732438, 35:135000 | A0 E0 K0 X0 | 6–9; 0; 4–6 | structural/PR rather than simple counting or XOR; [INFERENCE] transitive-tournament avoidance from TT7F name |
| sgen (spence; `sgen*-unsat`, `s117`, `s97`) | 85–181 / 180–372 | 3:1188 | A0 E0 K92 size 4; X0 | 0; 0; 0 | 3-SAT with visible local at-most-two patterns; PR/extended resolution or counting are hypotheses, not established origin |
| cellular-automata (harder; `ecarev-110-*`) | 42271–127069 / 248471–741919 | 1:11291, 3:1848300, 4:369660 | A0 E0 K0 X0 | 0; 0; 0 | [INFERENCE] rule-110 preimage transition reasoning, not simple parity |
| rubikcube (jingchao; `rubikcube*`) | 2754–3426 / 56262–69294 | 1:1112, 2:7095, 3:279104, 4:1602, 5:31065, 6:87, 24:3 | A608 sizes 3–6; E85 sizes 4/6; K0 X0 | 2; 0; 0 | planning/permutation constraints, with local exactly-one counting |
| multiplier-equivalence-checking (yalun; 16×16 Booth/Wallace/Dadda `bit28`) | 2729–3124 / 9022–10065 | 1:5, 2:20100, 3:27352 | A0 E0 K0 X3981 size 3 | 0; 0; 0 | Gaussian elimination plus nonlinear multiplier reasoning |
| circuit-multiplier (shunyang/unknown; `Circuit_multiplier*`) | 1013–1186 / 18719–22688 | 1:7, 2:1684, 3:8672, 4:9595, 5:16160, 6:16817, 7:17062, 8:15996, 9:11538, 10:6372, 11:1273, 12:16, 22:1, 23:2, 25:2, 26:3, 27:2 | A2 size 3; E0 K0 X492 size 3 + 476 size 4 | 0; 0; 0 | Gaussian elimination plus nonlinear circuit reasoning |

`116bae11` has a declared CNF header of 306 variables but GBD metadata lists
305; use the 306 actual header count when reproducing. `scripts/hard-structure.py`
scans actual clauses. The OPB translator replaces only the complete set of binary
edges inside each recovered clique by `sum x_i <= 1`, preserving all other
clauses as linear inequalities on original variables. This translation is
intended to be equivalent; conclusions about equisatisfiability and UNSAT
depend on verification of both the translation and the external reasoning.
SAT output is independently checked against the original CNF by the wrapper
and by `sat-bench`.

## Setup and commands

Ryzen 9 9950X; four arms per input, default seed, 120 s outer wall time
including preprocessing, 16 jobs, `/usr/bin/flock` per batch. SAT models are
checked against original CNF; all UNSAT claims are `unsat_unchecked`, including
PR-derived clauses (not necessarily DRAT). One seed, no proof checker; no claim
of generalization. Stage-1 kissat 120 s runs are the baseline, not paired in
the same invocation. RoundingSat is built without SoPlex, from commit
`d4edbf7908a9bb951fd181940919e0f3ac7ab1ee` with Boost 1.87.0, SHA-256
`af57be25cb4c4f4b413ed692fe378affb4352ea50fbe294a11ef548f4d527d89`.
PReLearn is `9b95dc85432f82141e22e7efb7f9e7b0d7436e64`, one iteration and
30 s external preprocessing cap; no timed-out or crashed preprocessor is
silently counted. CryptoMiniSat 5.18.0 is
`857f5ea37e7b9a83557b2b2322d246669765baf5`, GMP 6.3.0 SHA-256
`a3c2b80201b89e68616f4ad30bc66aee4927c3ce50e33929ca819d5c43538898`,
`--autodisablegauss 0`, CaDiBack disabled at build. Full
`scripts/fetch-tools.sh` was not rerun end-to-end; the individual build paths
were executed separately. No VeriPB or DPR proofs were checked.

All stage-2 arms receive canonical one-clause-per-line CNF from the shared
wrapper. An initial partial batch was discarded after finding that RoundingSat
returns exit status 0 even on SAT: `sat-bench` correctly labelled those outputs
`inconsistent`. The corrected wrapper maps a successfully returned explicit
SAT/UNSAT status to competition exit codes 10/20. The final raw records are
from restarted batches, not the discarded partial run.
The shell supervisor's one-hour deadline interrupted the final batch after
four complete instance blocks; the remaining five were rerun as a separate
locked batch and recorded in `runs/hard-structure-stage2-rest.jsonl`. The
recovery used the same solver arguments above, `--instances
/tmp/hard-structure/remaining` and `--out runs/hard-structure-stage2-rest.jsonl`;
`remaining` contained `4801c06f`, `60e9b195`, `d1a23527`, `d3a1b763`, and
`f4ca5fca`.

```sh
# Generate same first five hashes by family and scan each decompressed cache file.
mkdir -p /tmp/hard-structure
awk -F'\t' 'BEGIN{split("rooks perfect-matching interval-matching tournament sgen cellular-automata rubikcube multiplier-equivalence-checking circuit-multiplier",a," "); for(i in a) w[a[i]]=1} NR>1 && w[$3] && n[$3]++<5 {print $1, $2}' benchmarks/sets/dev-hard.tsv > /tmp/hard-structure/cohort.txt
cat /tmp/hard-structure/cohort.txt | xargs -P4 -n2 /usr/bin/bash -c 'timeout 180 uv run scripts/hard-structure.py "/tmp/sat-bench-cache/$1.cnf" > "/tmp/hard-structure/$0.json"'
mkdir -p /tmp/hard-structure/batch{0,1,2,3}
n=0; while read -r h sha; do ln -s "$PWD/benchmarks/gbd/dev-hard/$h.cnf.xz" "/tmp/hard-structure/batch$((n/12))/$h.cnf.xz"; n=$((n+1)); done < /tmp/hard-structure/cohort.txt
for n in 0 1 2 3; do
  /usr/bin/flock /tmp/sat-machine.lock target/release/sat-bench run \
    --solver 'pb-cnf=uv run scripts/hard-reason.py pb-cnf {input}' \
    --solver 'pb-opb=uv run scripts/hard-reason.py pb-opb {input}' \
    --solver 'prelearn=uv run scripts/hard-reason.py prelearn {input}' \
    --solver 'cadical-factor=uv run scripts/hard-reason.py cadical-factor {input}' \
    --instances "/tmp/hard-structure/batch$n" --timeout 120 --jobs 16 \
    --cache-dir /tmp/sat-bench-cache --out "runs/hard-structure-stage2-$n.jsonl" --tag hard-structure-stage2 || exit $?
done
mkdir -p /tmp/hard-structure/parity
awk -F'\t' 'NR>1 && ($3=="circuit-multiplier" || $3=="multiplier-equivalence-checking") {print $1}' benchmarks/sets/dev-hard.tsv | while read -r h; do grep -q "^$h " /tmp/hard-structure/cohort.txt && ln -s "$PWD/benchmarks/gbd/dev-hard/$h.cnf.xz" "/tmp/hard-structure/parity/$h.cnf.xz"; done
/usr/bin/flock /tmp/sat-machine.lock target/release/sat-bench run \
  --solver 'cryptominisat=uv run scripts/hard-reason.py crypto {input}' \
  --instances /tmp/hard-structure/parity --timeout 120 --jobs 10 \
  --cache-dir /tmp/sat-bench-cache --out runs/hard-structure-parity.jsonl --tag hard-structure-parity
```

## Smallest observed kissat failures

These are smallest by actual variable count among the five selected dev-hard
members, not a proven threshold or the smallest possible family member.
Every listed kissat run timed out at 120 s. Parameters are from filenames.

| Family | Hash | Filename | Variables / clauses |
|---|---|---|---:|
| rooks | `9ebe01fa` | `rook-46-1-1` | 101473 / 391269 |
| perfect-matching | `116bae11` | `randomG-n17-d05` | 306 / 675 |
| interval-matching | `262009b8` | `intervals788` | 2449 / 52709 |
| tournament | `1f1ab0fd` | `TT7F-33-26` | 5984 / 307868 |
| sgen | `107e43f3` | `sgen1-unsat-85-100` | 85 / 180 |
| cellular-automata | `4da0a6b2` | `ecarev-110-1031-23-40-8-sc2018` | 42271 / 248471 |
| rubikcube | `9f103bae` | `mp1-rubikcube512` | 2754 / 56262 |
| multiplier-equivalence-checking | `98a991c9` | `16_16_booth_dadda_origin_and_and_dadda_mapped_bit28` | 2729 / 9022 |
| circuit-multiplier | `30c44e60` | `Circuit_multiplier34` | 1013 / 18719 |

## PR mechanism on perfect matching

On three examples plain kissat timed out, while PReLearn plus kissat returned
unchecked UNSAT. The preprocessor log shows these are primarily binary PR
clauses, not the input AMO detector. Times below include canonicalization and
solving; preprocess time includes canonicalization. PR clauses are not
necessarily DRAT derivable, and their proof witnesses were not checked.

| Hash | PR preprocess s | PR units / binaries reported | Total clauses emitted | Pipeline s | Kissat |
|---|---:|---:|---:|---:|---|
| `116bae11` | 0.165 | 1 / 1152 | 1154 | 20.83 | timeout |
| `9a296539` | 0.156 | 2 / 1251 | 1255 | 21.74 | timeout |
| `b5c3e33e` | 0.202 | 0 / 493 | 498 | 7.12 | timeout |

The emitted count also includes non-PR propagated units. The strengthened
formula is equisatisfiable only if the translation and the PR reasoning are
correct; neither has been independently proof-verified. The original screen
also forwarded an upstream empty-clause artifact, so its PR column is weaker
evidence than the cutting-planes column. The fixed pipeline filters empty
artifacts and the three PR claims were reproduced, still without checked proofs.
Confirm the PR derivation and complete refutation with DPR checking.

## Results and decision

Every cell is solves/5 (verified SAT plus **unchecked** UNSAT); because plain
kissat solved 0/5 in every target family, each listed solve is a paired gain
and there are no paired losses. `—` means the parity arm was not run there.
Times are complete pipeline wall seconds, not just search. These are exploratory
16-job results against a separate stage-1 baseline, not headline timing.

| Family | Kissat | PB CNF | PB OPB | PR + kissat | CaDiCaL factor | CryptoMiniSat | Solves and times |
|---|---:|---:|---:|---:|---:|---:|---|
| rooks | 0 | 0 | 0 | 0 | 0 | — | none |
| perfect-matching | 0 | 0 | 2 | **3** | 0 | — | PB OPB `116bae11` 0.03 s, `50d081a4` 0.04 s; PR `116bae11` 20.83 s, `9a296539` 21.74 s, `b5c3e33e` 7.12 s; all unchecked UNSAT |
| interval-matching | 0 | 0 | 0 | 0 | 0 | — | none |
| tournament | 0 | 0 | 0 | 0 | 0 | — | none |
| sgen | 0 | 0 | 0 | 0 | 0 | — | none here; stage-1 SBVA solved `245e9b5c` unchecked |
| cellular-automata | 0 | 0 | 0 | 0 | 0 | — | none |
| rubikcube | 0 | 0 | 0 | 0 | 0 | — | none |
| multiplier-equivalence-checking | 0 | 0 | 0 | 0 | 0 | 0 | none |
| circuit-multiplier | 0 | 1 | 1 | 0 | 0 | 0 | `36503f7a` SAT verified, PB CNF 69.33 s, PB OPB 67.73 s |

PAR-2 penalizes unsolved and failed runs at 240 s. The parity column has only
the ten multiplier controls (5 SAT, 5 UNSAT); the others cover all 45 (15 SAT,
30 UNSAT). All UNSAT counts are unchecked.

| Arm | SAT solved / N | UNSAT solved / N | Total | SAT PAR-2 | UNSAT PAR-2 | Combined PAR-2 |
|---|---:|---:|---:|---:|---:|---:|
| kissat stage 1 | 0/15 | 0/30 | 0/45 | 240 | 240 | 240 |
| PB CNF | 1/15 | 0/30 | 1/45 | 228.62 | 240 | 236.21 |
| PB OPB | 1/15 | 2/30 | 3/45 | 228.52 | 224.00 | 225.51 |
| PR + kissat | 0/15 | 3/30 | 3/45 | 240 | 217.66 | 225.10 |
| CaDiCaL factor | 0/15 | 0/30 | 0/45 | 240 | 240 | 240 |
| CryptoMiniSat | 0/5 | 0/5 | 0/10 | 240 | 240 | 240 |

Of 190 records, two SAT answers were independently verified on the original
formula (the same instance in both PB arms), five UNSAT claims were unchecked,
158 were outer timeouts, and 25 PR wrapper runs exited 1 and were recorded as
`crash`. The 25 exits occurred at 30–34 s including canonicalization, consistent
with the wrapper's 30-second PR preprocessing cap; they are **not** counted as
solved. There were no invalid SAT models, inconsistent verdicts, or claims
disagreeing with GBD in the final run. Each SAT model was checked against the
original CNF. Earlier discarded runs are not counted.

The only ≥3-gain family is **perfect-matching for PR**; the two immediate PB
OPB results show the recovered cardinality representation is also worth
investigating, but do not meet the prespecified family finding. Inspect and
independently check the DPR refutations for the PR wins and obtain VeriPB
proofs for the PB wins before using either as sound UNSAT evidence. Then test
proof-producing PR or cutting planes on a fresh development family/size
progression. Neither transfer is evidence for a native implementation's speed,
incremental correctness, or proof support. Gaussian elimination found no
solve in its two XOR-rich control families at this budget; this does not show
Gaussian reasoning is useless in other encodings. Rooks, interval-matching,
tournament, sgen, cellular-automata and rubikcube remain open.

Raw evidence next to this note: `2026-11-23-hard-structure-runs.jsonl`,
`2026-11-23-hard-structure-features.jsonl`,
`2026-11-23-hard-structure-pr-telemetry.jsonl`, and
`2026-11-23-hard-structure-replays.jsonl`.

## Review fixes and replay

After merging main, the wrapper was changed to reject malformed PR clauses and
discard empty PR output clauses, explicitly label all UNSAT as unchecked, and
independently validate every SAT witness against canonical original input.
The scanner now stops at `%`, accepts tab-separated headers and an
unterminated final clause, and emits accurate OPB counts. Optional tool builds
now use temporary build directories and atomic binary publication; failure
does not replace an existing binary or prevent the other optional builds.

`uv run scripts/test_hard_common.py` passed four tests, covering CNF framing,
tab headers/end marker/unterminated clause, OPB counts, empty and invalid
witnesses, and SIGTERM scratch cleanup. The reported PR regression was run:

```sh
printf 'p cnf 5 1\n3 0\n' >/tmp/hard-review-pr-sat.cnf
uv run scripts/hard-reason.py prelearn /tmp/hard-review-pr-sat.cnf
# s SATISFIABLE; v 1 2 3 4 5 0; exit 10
printf 'p cnf 0 0\n' >/tmp/hard-review-empty.cnf
uv run scripts/hard-reason.py pb-opb /tmp/hard-review-empty.cnf
# s SATISFIABLE; v 0; exit 10
```

Optional-build failure handling was reproduced with a fake `checkout` returning
failure for all three tools; the loop warned three times, returned success,
and preserved a pre-existing `prelearn` binary:

```sh
mkdir -p /tmp/hard-review/installer/bin
printf 'previous-binary\n' >/tmp/hard-review/installer/bin/prelearn
/usr/bin/bash -e -c 'set -o pipefail; TOOLS=/tmp/hard-review/installer; ROUNDINGSAT_REPO=x ROUNDINGSAT_REF=x PRELEARN_REPO=x PRELEARN_REF=x CRYPTOMINISAT_REPO=x CRYPTOMINISAT_REF=x; checkout() { return 1; }; source <(awk "/^publish_optional\\(\\)/,/^done$/" scripts/fetch-tools.sh); cat "$TOOLS/bin/prelearn"; test ! -e "$TOOLS/bin/roundingsat"; test ! -e "$TOOLS/bin/cryptominisat5"'
```

The requested five matching runs were replayed with 120 s limits (three jobs
for PR, then two for PB; no machine lock required):

```sh
mkdir -p /tmp/hard-review/{pr,pb}
for h in 116bae11adddfa555f2e21f8ee678de5 9a296539e33398c9ae36663371a63b39 b5c3e33e90f4c95502754c7e2e92a6d2; do ln -sfn "$PWD/benchmarks/gbd/dev-hard/$h.cnf.xz" /tmp/hard-review/pr/; done
for h in 116bae11adddfa555f2e21f8ee678de5 50d081a4b18eecdd0bc120f634d57a26; do ln -sfn "$PWD/benchmarks/gbd/dev-hard/$h.cnf.xz" /tmp/hard-review/pb/; done
target/release/sat-bench run --solver 'prelearn=uv run scripts/hard-reason.py prelearn {input}' --instances /tmp/hard-review/pr --timeout 120 --jobs 3 --cache-dir /tmp/sat-bench-cache --out runs/hard-review-pr.jsonl --tag hard-review-pr
target/release/sat-bench run --solver 'pb-opb=uv run scripts/hard-reason.py pb-opb {input}' --instances /tmp/hard-review/pb --timeout 120 --jobs 2 --cache-dir /tmp/sat-bench-cache --out runs/hard-review-pb.jsonl --tag hard-review-pb
```

All five again returned `unsat_unchecked`: PR `b5c3e33e` 8.32 s,
`9a296539` 23.59 s, `116bae11` 27.51 s; PB `116bae11` 0.045 s and
`50d081a4` 0.045 s. These replays confirm the reported outcomes, not their
proofs; no DPR, DRAT or VeriPB proof was checked.

Follow-up edge-case fixes: canonicalization accepts an unterminated final
clause as the harness's relaxed parser does; a zero-variable CaDiCaL SAT
answer without a model line is emitted with `v 0`; OPB retains the declared
CNF variable bound, and encodes an empty clause as `>= 1 ;` without a new
variable. `uv run scripts/test_hard_common.py` passed all six regression
tests. A separate zero-variable empty-clause replay,
`uv run scripts/hard-reason.py pb-opb /tmp/hard-zero-contradiction.cnf`
with input `p cnf 0 1\n0\n`, returned `unsat_unchecked` (exit 20).
