# Modulo-three exact-cover controls

## Preregistration (before generating or timing controls)

**Question.** Does the same unannotated exact-cover inference certify irregular connected non-grid bipartite graphs and preserve the original signed clause facts, while abstaining on inputs where the modulo-three argument does not apply? Separate generation, canonical checking, receipt custody and SAT-fallback time. Do not tune or edit either proof backend during this lane.

**Freeze.** Analyze copies in `/dev/shm/cnf-hour/scratch/mod3-controls/bin/`: `cnf-mod3.py` SHA-256 `f1318f1dac6d85e04c3e415acd62df1a4072afddbe50c0a341eae4366cb312fe`, sibling `cnf-hall.py` `eae2ebfc288516c0bf00703fb02098d1984123537f3a9e8195e6fb52941db0d1`. Pinned `sat-bench` `04c42e3fe7cf237b56d342881a03abe69f0a65b01421776418255ae73a46fefc`, `drat-trim` `b85e025e00784cce12619c02c003191ec0586c782fca9c302e2fe50fb9cd2ac4`, `sat-scramble` `1d99c9a30385e326af2dd15660b7eb6dbe6ecca3b0b29c2732267e364075452c`, and fallback `sat-solver` `b0ddf49250e990e00882bd1b1cf1e08924a92e9e4b3cf01b4c568f8c35d459fa` in `/dev/shm/cnf-hour/bin`. Canonical proof checks on exact native DIMACS, not status manifests. Machine queue with 13 workers, TMPDIR on tmpfs, 5 s generator and 20 s checker limits. One unlocked solver process maximum if debugging a single case.

**Non-grid parents.** Generate size 20×21 at seeds 71011–71013 and size 54×56 at seeds 71021–71023 using `scripts/cnf-mod3-fixtures.py`. Construct a randomly labelled alternating cycle through the whole smaller side and equally many larger-side vertices, attach each extra larger-side vertex to two random distinct smaller vertices, force one degree-five smaller vertex (not embeddable as a subgraph of the square lattice), then add seeded random chords until each larger-side vertex has degree at least three. Hard maximum degree five. Verify connectivity, degrees, absence of parallel edges, and all original node ALO/AMO facts before measuring. The alternating cycle includes a planted smaller-side-saturating matching. 20×21 and 54×56 give different nonzero residues; they are one graph-generator lineage, not independent families or six independent algorithm confirmations. Require proofs at both sizes for a positive scale-transfer result; report each of the three seeds at each size even if proof or checker bounds fail.

**Signed/adversarial controls.** From `20×21/71011`, make one signed literal/variable/clause permutation (71101), a duplicated-row/tautological/repeated-literal-noise copy of it, and two exact mutations of that signed CNF: remove the extra right-side ALO, or remove the single signed AMO pair needed to allow the extra right vertex's chosen edge. Each mutated file has a planted model checked by the generator and then independently by `sat-bench` on the fallback path. `24×24/71031` is balanced with planted perfect matching and must abstain and fallback to independently verified SAT. `20×23/71041` and `33×36/71042` are imbalanced but equal modulo three: must abstain, not claim SAT. An exact cover of the nonbipartite K4 (triangles and a planted perfect matching) must abstain and fallback to checked SAT. Strict malformed inputs: leading-zero token, unterminated clause. Size cap: header declaring 200,001 variables. Bounded attempt cap stress: irregular `330×331/71051`, with no increase to proof/checker limits; report actual cap or verdict if it does not cap. These are recognizer negatives, not a demand to solve every negative control.

**Fresh linked signs.** Take exact originals `dense-solver-synthetic-chessboard/cnf-orig/{chessboard16,chessboard32}.cnf.xz` from linked pin `b295c5ebddbc691788fdc356c44f7175599c6e0a`. Decoded SHA-256 respectively `d5fed1b12dd979aca6eb764c1f096e10f370ce2fec73ca7b29e4f4c83eb0f7d0` and `9334c0baff5f27c1203a6016c2154cd0d5b72df4d2b34fda98a7894000bfdbc2`. Generate five new `sat-scramble flip=1` copies each (16: seeds 31911–31915; 32: 31921–31925), changing variable, clause and literal order and flipping variable polarities. Run on parent authorization to confirm while the primary checker is in progress. A verified subset is reported as such; incomplete verification or timeout is never a solve or a reason to replace a seed.

**Measurements and stop.** Proof-capable arms run frozen mod3 without fallback, so misses are explicit UNKNOWN/0, not inferred SAT. Use the pinned incumbent fallback only for named planted-SAT controls. Every emitted UNSAT proof is submitted to canonical `sat-bench`; record proof digest, byte count, gen/solver elapsed and checker elapsed separately. Direct malformed/cap checks record failed gates and whether any final or staged path was published. Timing is exploratory at 13 workers; distinguish worker time from elapsed queue cost. Stop after fixed panel or deadline, retaining negative or not-run dispositions.

**Linked gate amendment (before any signed runs).** The initial original
board16 certificate verified, but the board32 original generator finished
and the independent 20 s checker was inconclusive. On director instruction,
time/check the five board16 signs and materialize all five board32 signs
without charging five unresolved checker caps. Board32 stays not run
under this freeze unless separately released. A later optimized freeze
is a different experiment, not a replacement of these results.

**Lifetime freeze amendment (before timing any of it).** Parent released
the scoped-deletion build after the original board32 canonical check
finished within 20 s. Copy `/dev/shm/cnf-hour/mod3/live/{cnf-mod3.py,cnf-hall.py}`
to a new scratch freeze, mod3 SHA-256
`8d761eb2f058c3ed2c4c5025ed716562b5db4a3ce227fbedcb6066576b134bd7`
and unchanged Hall digest above. Reuse all ten signed board inputs and
all 18 generated fixture inputs, same solver/checker budgets, signatures
and fallback rules. Keep unscoped proof/control outcomes separately.
Because the fixed 330×331 stress case produced a complete unscoped proof,
add separate deterministic **forced cap fixtures** on the signed parent:
set only the loaded Hall budget constants `PROOF_STEPS=32` or
`PROOF_BYTES=128` in the scoped Python runner before invoking its
unchanged `main`. The byte cap interrupts serialization after writing
a prefix. Require UNKNOWN and no published prefix; these are cap
fixtures, not production timings or candidate implementation edits.

## Fixture construction and negative cases

The fixture generator emits only `p cnf`, the whole vertex choice rows
and their pairwise complementary mutexes. Its graph construction checks
incidence and matching independently of the proof backend. The signed
parent permutes actual used edge variables and clauses, has 32 positive
and 31 negative choices, and declares seven spare IDs. The noisy variant
duplicates original signed ALO rows and adds clauses using spare IDs.
The two one-clause mutations remove raw signed `(30 -63 -19)` (an
extra right-vertex ALO) or `(63 -66)` (the mutex between a planted
edge and the additional degree-relevant edge). They change the
original DIMACS checksum, not just a recovered graph or sidecar.
The fixture generator verifies each planted assignment in the exact
changed clauses, and `sat-bench` independently checks the actual
unchanged host's SAT outputs on these two mutations, the balanced
24×24 graph and the nonbipartite K4. For the two unequal
multiple-of-three graphs the pure prepass abstains; no SAT is reported.

The strict scanner rejected both malformed inputs and the declared
variable cap; there was no staged or published proof. For the scoped
wrapper, lowered step and byte constants reached the corresponding
cap (`proof-step-cap`, `proof-byte-cap`), returned UNKNOWN, and
published neither final proof nor partial stage after unwind. A stale
file and an input symlink were rejected with exit 2; the existing path
and content were left untouched. These guard outcomes are not solver
timings. Steady setup was 0.03 s elapsed to generate all 18 fixtures
via `uv run`, and 0.01 s elapsed for the ten pinned-board scrambles.

## Unscoped freeze results

| Group | Checked outcome | Solver including launch (ms) | Canonical checker (ms) | Proof additions / bytes |
|---|---:|---:|---:|---:|
| 20×21, seeds 71011–71013 | 3/3 UNSAT | 43.83–44.78 | 47.77–53.18 | 5,375–5,941 / 79,379–88,410 |
| 54×56, seeds 71021–71023 | 3/3 UNSAT | 64.29–65.37 | 186.04–211.95 | 19,771–20,577 / 340,109–355,286 |
| Signed parent and noisy signed copy | 2/2 UNSAT | 43.42–43.96 | 37.49–46.93 | 5,092 / 74,932 |
| Five fresh `flip=1` board16 orders | 5/5 UNSAT | 98.46–102.76 | 1,464.97–1,708.68 | 52,105–55,616 / 948,889–1,016,765 |
| 330×331 stress, seed 71051 | UNSAT proof inconclusive | 250 | 20,578.78 (checker `s TIMEOUT`) | 203,295 / 4,144,298 |
| Five fresh `flip=1` board32 orders | Not run as registered for unscoped build | — | — | — |

The 330×331 stress input is 661 vertices and 993 edges. It is not a
generator cap: a complete proof was published and checked, but it
did not certify within budget. `sat-bench check-proof` exited 3;
`drat-trim` exited 0 after printing `s TIMEOUT`. Do not count that as
verification. No other unscoped proof timed out or was rejected.
All six valid negative inputs in the exact lane returned UNKNOWN, and
all four fallback SAT models were independently verified. In the
unscoped exact phase, summed solver wall was 0.633 s and summed
checker wall 0.835 s (0.30 s locked elapsed). Board16 was 0.501 s
solver and 7.840 s checker (1.83 s locked elapsed). The fallback lane
was 0.100 s summed solver wall and 0.04 s locked elapsed. The
330×331 and malformed/cap probes were separate serial checks.

## Scoped lifetime freeze results

| Group | Canonical coverage | Solver including launch (ms) | Checker (ms) | Charged total (ms) | Proof additions / bytes |
|---|---:|---:|---:|---:|---:|
| 20×21 parents | 3/3 | 45.14–47.13 | 36.23–37.41 | 81.41–84.54 | 5,102–5,693 / 156,414–175,122 |
| 54×56 parents | 3/3 | 82.20–88.72 | 80.59–83.51 | 163.73–172.23 | 18,963–19,727 / 678,750–708,435 |
| Signed parent and noisy copy | 2/2 | 45.60–45.93 | 32.31–37.38 | 78.23–82.99 | 4,832 / 147,239 |
| 330×331 stress | 1/1 | 570.71 | 3,412.54 | 3,983.24 | 197,647 / 8,384,572 |
| Board16, five fresh signed orders | 5/5 | 164.36–182.04 | 293.96–325.86 | 458.32–507.90 | 50,118–53,554 / 1,918,052–2,058,776 |
| Board32, five fresh signed orders | 5/5 | 732.82–748.45 | 5,658.60–5,984.70 | 6,391.71–6,717.52 | 241,030–248,218 / 10,522,205–10,871,199 |

All 19 complete scoped UNSAT proofs verified. All six valid negative
fixtures again abstained and all four named fallback models checked.
The raw signed board CNFs were audited independently of the candidate:
each choice sign occurs twice, its opposite at least three times,
every selected whole ALO has every signed pair mutex in the original,
and all original clauses are accounted for by those facts. The
capacities form one connected bipartite graph with sides 126/128 or
510/512. Positive/literal sign populations vary across copies
(board16: 226–256 positive of 476; board32: 947–1,009 of 1,980).
All ten input digests in the audit match the checked records. These
are mixed signs on actual edges, not only on unused variables.

The sign job held the lock 6.74 s (34.75 user + 0.46 sys), with
4.544 s summed solver worker wall and 30.685 s summed checker wall.
The exact-fit job was 4.00 s locked elapsed (4.79 user + 0.29 sys),
1.249 s summed solver and 3.838 s checker. The scoped SAT fallback
job was 0.05 s locked elapsed and 0.105 s summed solver wall.
Checker subprocess wall is reported separately and does not include
canonicalization/harness overhead. These are exploratory 13-worker
measurements. The scoped build and unscoped build differ; the timing
comparison observes whole frozen builds rather than isolating deletion
cost. On the identical board16 signed files, checker wall dropped
from 1.46–1.71 s to 0.29–0.33 s. The proof files are larger because
they contain deletion records. Board32 charged time is above 5 s
on every signed order even though generation and checking each met
their separate limits.

**Decision.** The inference extends to connected degree-five non-grid
bipartite exact covers in this generator lineage and to independently
flipped linked files. The scoped version certifies the large
non-grid stress case and all five fresh board32 orders. Controlled
missing original facts and equal residues force abstention. This
does not establish recognition for arbitrary encodings or a general
solver improvement.

The [68-cell receipt](cnf-hour-mod3-controls-receipts.tsv) retains
checks, the unscoped checker timeout, guards and explicit unscoped
not-runs. [Exact input facts](cnf-hour-mod3-controls-sources.tsv)
bind their source hashes, seeds, signed populations and mutations.
The fixture generator SHA-256 is
`8f16fd7585e099cb3da56ff240138907a2f6223879e2f4e7ceacdc930c7d59b8`.
The [experiment archive](cnf-hour-mod3-data.tar.xz) contains both frozen
source pairs and the original control JSONL under `controls/`. Bulk
inputs and proofs were kept under `/dev/shm/cnf-hour/scratch/mod3-controls`,
not in the archive.

## Reproduction

In the study checkout, materialize linked originals as in
[the Hall source manifest](cnf-hour-hall-sources.tsv). Extract the
recorded backends from the experiment archive, not from current
`scripts/`: keep each `cnf-mod3.py` next to its own `cnf-hall.py`.
The fixture script prints the exact source SHA-256, dimensions,
transformation seed, intent and signed mutations. Start with fresh
output paths:

```bash
D=/dev/shm/cnf-hour/scratch/mod3-controls
B=/dev/shm/cnf-hour/bin
C=/dev/shm/cnf-hour/scratch/hall/src
export TMPDIR="$D/tmp" SAT_QUEUE=/dev/shm/cnf-hour/queue
mkdir -p "$D"/{inputs,tmp,cache,proofs,signs16,signs32}
tar -xJf docs/experiments/cnf-hour-mod3-data.tar.xz -C "$D"
(
    cd "$D"
    sha256sum -c <<'SHA'
f1318f1dac6d85e04c3e415acd62df1a4072afddbe50c0a341eae4366cb312fe  frozen/cnf-mod3.py
eae2ebfc288516c0bf00703fb02098d1984123537f3a9e8195e6fb52941db0d1  frozen/cnf-hall.py
8d761eb2f058c3ed2c4c5025ed716562b5db4a3ce227fbedcb6066576b134bd7  live/cnf-mod3.py
eae2ebfc288516c0bf00703fb02098d1984123537f3a9e8195e6fb52941db0d1  live/cnf-hall.py
SHA
)
uv run scripts/cnf-mod3-fixtures.py "$D/inputs" > "$D/fixtures-manifest.jsonl"
for n in 16 32; do
    for i in 1 2 3 4 5; do
        seed=$((31900 + (n / 16) * 10 + i))
        "$B/sat-scramble" "$C/chessboard$n.cnf" "seed=$seed" flip=1 \
            > "$D/signs$n/board$n-s$seed.cnf"
    done
done
opts=(--timeout 5 --proof-check --proof-timeout 20 --drat-trim "$B/drat-trim"
      --keep-proofs --jobs 13 --cache-dir "$D/cache")
for stat in hit steps deletions bytes nodes vertices edges; do
    opts+=(--stat "mod3-$stat")
done
cmd="$(command -v uv) run $D/live/cnf-mod3.py"
scripts/queue.sh add 2 mod3-controls-live-signs "$B/sat-bench" run "${opts[@]}" \
    --solver "mod3=$cmd {input} {proof}" --instances "$D/signs16" "$D/signs32" \
    --out "$D/live-signs.jsonl" --tag mod3-controls-live-signs
scripts/queue.sh add 2 mod3-controls-live-exact "$B/sat-bench" run "${opts[@]}" \
    --solver "mod3=$cmd {input} {proof}" --instances \
    "$D/inputs"/random-*.cnf "$D/inputs"/signed-*.cnf "$D/inputs"/odd-cycle-k4.cnf \
    --out "$D/live-exact.jsonl" --tag mod3-controls-live-exact
scripts/queue.sh add 2 mod3-controls-live-fallback "$B/sat-bench" run "${opts[@]}" \
    --solver "fallback=$cmd --host $B/sat-solver {input} {proof}" --instances \
    "$D/inputs"/{signed-missing-alo,signed-missing-amo,random-24x24-s71031,odd-cycle-k4}.cnf \
    --out "$D/live-fallback.jsonl" --tag mod3-controls-live-fallback
scripts/queue.sh run
```

For the unscoped comparison use `"$D/frozen/cnf-mod3.py"` with the same
flags, omit board32, and run the 330×331 generator separately with
the same 5 s cap. Verify its output using standalone
`sat-bench check-proof --timeout 20 --drat-trim "$B/drat-trim"`.
Malformed-control CLI calls intentionally stay out of `sat-bench run`
because strict harness parsing would reject them before the intended
prepass check.

Forced cap reproducer:

```bash
uv run python - "$D/live/cnf-mod3.py" "$D/inputs/signed-parent.cnf" "$D/proofs/force" <<'PY'
import runpy
import sys
from pathlib import Path

module, inp, prefix = sys.argv[1:]
for key, bound in [('PROOF_STEPS', 32), ('PROOF_BYTES', 128)]:
    main = runpy.run_path(module)['main']
    main.__globals__['hall'][key] = bound
    out = Path(f'{prefix}-{key}.drat')
    sys.argv = [module, inp, str(out)]
    assert main() == 0 and not out.exists()
    assert not list(out.parent.glob('.mod3-*'))
PY
```

## Independent 3-set fixture handoff (data only)

`scripts/cnf-x3c-fixtures.py` materializes a separate non-graph
exact-cover cohort. It rejection-samples shuffled degree stubs into
simple connected 3-uniform, 6-regular hypergraphs. The planted sizes
first reserve a random disjoint 3-set cover and sample the remaining
five stubs per vertex. Each original row is an ALO of six set literals;
each original pairwise complementary exclusion is written once. Every
set literal must occur in exactly three distinct ALOs. The script
reparses the actual DIMACS extent, verifies all signed row/mutex facts,
simple connected incidence and the planted assignments, and records
SHA-256 digests, generation attempts and signed choice counts.

```bash
uv run scripts/cnf-x3c-fixtures.py /dev/shm/cnf-hour/linear/x3c \
    --scramble /dev/shm/cnf-hour/bin/sat-scramble
```

The eight originals are 80 vertices at seeds 74011–74013, 161 vertices
at seeds 74021–74023, and plants 81/74031 and 162/74032. Ten signed
copies use seeds 74111–74115 and 74121–74125 on the first parent of each
unplanted size. The modulo-three counting argument rules out covering
80 or 161 vertices exactly once with 3-sets; this is an input
construction identity, not a measured solver verdict. No solving or
timing was run on this cohort in the controls lane.

Generator SHA-256
`00c929923510e38cd000e26109e4f8a28bd3bb5e045ae011177873ece9acae82`;
the scratch `manifest.tsv` over all 18 materialized files is
`557cccc05f55ffb2dbf0b3e82cb7e790832d8dc6732e22a5515fa9ddec680b02`.
