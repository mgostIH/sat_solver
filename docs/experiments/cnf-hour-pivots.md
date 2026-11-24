# Sparse Hall certificate pivot order

## Frozen design before generation

One-worker scratch experiment only, after the walk study. Use the unmodified eager emitter from the [Hall eager snapshot](cnf-hour-hall-eager.tar.xz) (SHA-256 `ea4cadcfa82b05b4bd1b6b517c722235bed3793753b60954b01220a8f20bb336`) and `sliced.py` from the [proof-slicing receipt archive](cnf-hour-proof-slicing-data.tar.xz) (`eae2ebfc288516c0bf00703fb02098d1984123537f3a9e8195e6fb52941db0d1`). Reuse both recognizers, their unchanged adjacent-pivot contraction code and unchanged RUP/RAT proof emission; vary only pivot scheduling. These graph contractions are on a certified deficient row/hole witness, not applied to arbitrary CNFs. Pure schedule comparison does not infer UNSAT: every complete proof used as evidence must pass canonical `sat-bench check-proof` on the exact original.

Four arms: eager and dependency-sliced proof emission, each with original matched-only score and with all-incident Markowitz. Markowitz minimizes `(row_degree-1)*(hole_degree-1)`, exact extension fanout under the unchanged loop, then the original pair-cost estimate and row/hole IDs. The resulting pivot may not belong to the matching; each removes one row and one hole, and absence of edges or an empty active row supplies an empty ALO. Retain the existing 2,000,000 proof work units, 500,000 steps, 16 MiB output cap, 5 s outer generation timeout and 20 s canonical checker timeout. Charge the original matched score `row_degree + 1` per candidate; Markowitz pays per inspected incidence plus every adjacency used for a needed pair-cost row sum. Report common index setup incidence count separately as the original budget does not charge initial construction, and all setup is inside outer elapsed. Record selection and remaining contraction/dependency graph-work, attempts on capped streams, bytes, pivots and total generation/check cost. No preprocessing or proof optimizations beyond the schedule.

Cohort: original `chessboard12.cnf` and `chessboard16.cnf` as positive controls, and all six `chessboard32*.cnf` originals/renames from `/dev/shm/cnf-hour/scratch/hall/panel`; no other CNFs. Footprint-only budgeted generation first, then verify complete proof streams. Require ≥1 additional verified board32 certificate against its same emitter's matched control, no loss of an existing board32 certificate and both positive controls still verified to treat the new order as promising. Otherwise reject. Do not do nested dissection unless the gate shows an actual board32 gain and time remains; leave the production scripts untouched. No long sweep or cap change.

## Result: reject as a board32 certificate improvement

All 32 generation cells completed within 5 s. All eight complete control streams passed canonical checking against their individual original CNFs; none of the 24 board32 cells produced a complete stream. The Markowitz gate therefore failed on both emitters and no nested dissection was attempted.

| Control | Eager steps: matched → Markowitz | Sliced steps: matched → Markowitz | Canonical proofs |
|---|---:|---:|---:|
| Board12 original | 17,930 → 13,668 | 13,432 → 10,183 | 4/4 |
| Board16 original | 89,670 → 48,738 | 66,496 → 35,703 | 4/4 |

The control proof reductions were 24–46%, with Markowitz spending more on pivot selection but less total proof work. Board32 initial witnesses have 511 rows, 510 holes and 1,978 incidences. The following are medians of six attempts per arm, not completed-proof metrics:

| Emitter, pivot order | Board32 checked / eligible | Limiting cap, all six | Pivots attempted | Extensions attempted | Steps attempted | Bytes attempted | Selection work | Contraction/dependency work |
|---|---:|---|---:|---:|---:|---:|---:|---:|
| Eager, matched | 0/6 | steps | 420.5 | 17,219 | 500,001 | 9,106,151 | 960,869 | 330,501 |
| Eager, Markowitz | 0/6 | steps | 450.5 | 15,948.5 | 500,001 | 9,104,232.5 | 1,006,278.5 | 321,911 |
| Sliced, matched | 0/6 | steps | 473.5 | 51,213.5 | 500,001 | 9,314,702 | 1,080,469.5 | 846,579.5 |
| Sliced, Markowitz | 0/6 | graph work | 492.5 | 33,690 | 470,745.5 | 8,512,771.5 | 1,068,413 | 931,588 |

The step-limited arm counts include the first refused step. No bytes cap or wall cap was reached. Markowitz progressed farther and used fewer extensions on board32, but its eager arm still ran out of proof steps and its sliced arm switched the limiting resource to dependency/graph work. An incomplete prefix is not UNSAT evidence, and a reduced footprint at a cap is not a verified win.

Serial generation elapsed 12.15 s (11.53 s user + 0.21 s sys over the 32 commands); canonical checking elapsed 4.60 s (4.39 s user + 0.08 s sys). Approximately 2m18s from scratch setup to checked results, including planning and the phase boundary. No production files changed.

## Reproduction

The [proof-slicing receipt archive](cnf-hour-proof-slicing-data.tar.xz) contains `sliced.py`, `pivots/cnf-hour-pivots-generate.py`, `pivots/identities.tsv`, `pivots/footprints.jsonl`, and `pivots/checks.jsonl`. The [Hall eager snapshot](cnf-hour-hall-eager.tar.xz) supplies the exact eager `cnf-hall.py` and its companion `cnf-hall-fixtures.py`; the current scripts are not used. SHA-256: generator `eddc2727bf27390f58673c1a77425679cbce8be91f727b9202c9fbe503035c7e`, footprints `b99356edf9c6889fc43b16ed3fc4565c3d7bbd49631b2385b8ec3db892717424`, checks `2f3c47e0bab560e56032ba95ebd11b78df734a22bc9f027fae66cc3572f9bb72`. Neither archive contains input CNFs or proofs.

```sh
set -euo pipefail
B=/dev/shm/cnf-hour/bin
printf '%s  %s\n' 1d99c9a30385e326af2dd15660b7eb6dbe6ecca3b0b29c2732267e364075452c \
    "$B/sat-scramble" | sha256sum -c
R=$(mktemp -d /dev/shm/cnf-hour/pivot-repro.XXXXXX)
export TMPDIR=$R
D=$R/pivots
I=$R/inputs
mkdir "$I"
tar -xJf docs/experiments/cnf-hour-proof-slicing-data.tar.xz -C "$R" \
    sliced.py pivots/cnf-hour-pivots-generate.py pivots/identities.tsv
tar -xJf docs/experiments/cnf-hour-hall-eager.tar.xz -C "$D" \
    cnf-hall.py cnf-hall-fixtures.py
printf '%s  %s\n' ab39ca5025795b8fbf996166b069da0b11bfc1008991ff1c54b4dcaec5cbff48 \
    "$D/cnf-hall-fixtures.py" | sha256sum -c
cp "$D/cnf-hall.py" "$D/eager.py"
cp "$R/sliced.py" "$D/sliced.py"
root=https://raw.githubusercontent.com/lukehutch/SAT-benchmarks/b295c5ebddbc691788fdc356c44f7175599c6e0a
for n in 12 16 32; do
    curl -fsSL "$root/dense-solver-synthetic-chessboard/cnf-orig/chessboard$n.cnf.xz" \
        | xz -dc > "$I/chessboard$n.cnf"
done
for seed in 8531 8532 8533 8534 8535; do
    "$B/sat-scramble" "$I/chessboard32.cnf" "seed=$seed" flip=0 > "$I/chessboard32-s$seed.cnf"
done
while read -r digest old; do
    name=${old##*/}
    case "$name" in
        *.py) printf '%s  %s\n' "$digest" "$D/$name" ;;
        *.cnf) printf '%s  %s\n' "$digest" "$I/$name" ;;
    esac
done < "$D/identities.tsv" | sha256sum -c
# Set EAGER_OR_SLICED, MATCHED_OR_MARKOWITZ and CASE (without .cnf) for each cell.
P=$R/$CASE-$EAGER_OR_SLICED-$MATCHED_OR_MARKOWITZ.drat
timeout 5s uv run --no-project python "$D/cnf-hour-pivots-generate.py" \
    "$EAGER_OR_SLICED" "$MATCHED_OR_MARKOWITZ" "$I/$CASE.cnf" "$P"
# Only when generation reports outcome=proof:
"$B/sat-bench" check-proof --timeout 20 --drat-trim "$B/drat-trim" \
    "$I/$CASE.cnf" "$P"
```
