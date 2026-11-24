# Direct-CNF DSATUR with recovered color symmetry

## Frozen protocol

Evaluate existential SAT model finding only. Freeze sources before any extraction or solver timing. Use all four public SATLIB DIMACS large-graph CNFs (`g125.*`, `g250.*`), first four numeric members of each public SATLIB `flat125-301` and `flat150-360` archive, and all five linked SATLIB small-world `cnf-orig` at `b295c5ebddbc691788fdc356c44f7175599c6e0a`; also the available first two SAT-labeled development competition `coloring` cases by `(published clause count, GBD ID)` after compressed SHA and native decoded-size checks. These are at least three separate public graph lineages (DIMACS challenge, flat, and small-world), not generated fixtures; include all selected outcomes even when graph recovery misses. LE450 is not present in the linked four-file direct-CNF DIMACS family; do not generate a replacement `.col` conversion or claim LE450 results. No structured input metadata, solution comments, filenames or labels can influence recovery or search.

Recover only disjoint, same-width literal ALOs (3–32, distinct variables) from the complete native CNF. All long clauses must define those rows; duplicated canonical rows may be merged. Binary mutexes between row pairs are edges only when the original clauses certify a full bijection of same-color slots. Anchor a color permutation in each connected component, propagate across certified edges, and abstain on incompatible cycles. Internal pairwise AMOs are optional evidence, not needed to try exactly-one assignments. Units, extra binaries and variables outside the recovered graph are residual, not crammed into edges: choose a fixed default for unseen variables and independently verify all original clauses for each candidate. No UNSAT inference, even if the recovered graph search is exhausted. Use the unchanged host on any miss, under the shared 2 s outer process deadline; 100 ms front cutoff is cooperative (not a hard I/O watchdog). No proof emission in timing arms, so all fallback UNSAT is `unsat_unchecked`.

Compare ordinary host, native one-worker DSATUR with all colors, and the same native DSATUR with only the next unused color admitted (global canonical introduction). Both use the same saturation/degree/row ordering and ascending legal colors, 2M deterministic work units, 25k nodes, ≤8 MiB regular native DIMACS, 250k clauses/200k variables. Charge cold parsing, graph recovery, verification, failed stages and fallback. Use `sat-bench` exact original-model checks for every reported SAT. Record vertices/edges/colors, source clause coverage, residuals, nodes, verified stage hits, deadline/work caps, paired verified-SAT counts and wall/CPU totals. Run one worker; use the shared queue.
Decision rule: require at least two distinct public parents for which a DSATUR arm yields a verified stage hit and either a new SAT within 2 s or ≥0.10 s paired wall saving vs host, without losing a host SAT. To credit the symmetry mechanism, also require ≥20% fewer nodes from symmetry vs identical no-symmetry on two successful parents, or a verified stage hit instead of a capped no-symmetry search on two successful parents. Only if both hold, validate on the qualifying parents under five fixed signed permutations (`seed=8621..8625 flip=1`) and require a majority per parent to repeat the gain. No work/cap or panel retuning after timing; freeze outcome and stop on failed gate. Any invalid model stops the lane; independent review before any shipping. Deadline 00:01 CET.

### Independent review boundary

First-use pruning is exact for global renaming of the recovered graph-color assignments. Only when the certified clauses cover the entire formula does that imply another original-valid model within that candidate class. With residual clauses, color permutations can invalidate a previously valid candidate; the symmetry arm is then only an incomplete model-finding heuristic. For example, a residual unit can forbid the canonical first color on the first vertex even though an otherwise identical noncanonical model exists. This cannot authorize a wrong SAT or UNSAT result: exact individual validation and unchanged fallback still apply. All primary stage hits were fully covered, so this limitation does not explain the measured no-go.

## Result: no-go on hard-coloring transfer or symmetry

All three arms independently verified the same 13 of 18 publisher-SAT originals; all five remaining parents timed out in every arm. Both DSATUR arms returned 12 original-verified stage models (seven flat, five small-world), no new solved parent and no ≥100 ms paired improvement. Symmetry and unrestricted search had identical node counts on all 12 stage hits. The gate failed, so there was no signed **performance** expansion, cap tuning or shipping.

| Public source | Parents | Recovered / full original clause coverage | Host / sym / plain verified SAT | Sym / plain stage hits |
|---|---:|---:|---:|---:|
| SATLIB DIMACS large | 4 | 3 / 3 | 0 / 0 / 0 | 0 / 0 |
| SATLIB flat125 | 4 | 4 / 4 | 4 / 4 / 4 | 4 / 4 |
| SATLIB flat150 | 4 | 4 / 4 | 4 / 4 / 4 | 3 / 3 |
| SATLIB small-world | 5 | 5 / 5 | 5 / 5 / 5 | 5 / 5 |
| Development competition coloring | 1 | 0 / 0 | 0 / 0 / 0 | 0 / 0 |
| **Total** | **18** | **16 / 16** | **13 / 13 / 13** | **12 / 12** |

- **Hard directly encoded cases:** `g125.17`, `g125.18`, and `g250.15` aligned successfully with 100% clause coverage (125/125/250 vertices, 3,891/3,891/15,581 edges, and 17/18/15 colors). Both searches hit 2M work without a complete color assignment. Sym/plain nodes were 6,033/6,021, 5,899/5,917, and 596/599. Full coverage is not a search advantage. `g250.29` declares 454,622 clauses, above the fixed 250k cap.
- **Competition shape abstention:** only one of four SAT-labeled `coloring` development IDs was available from the local compressed corpus. It began with 313 disjoint width-14 rows then had a width-6 long clause; the driver declined the graph rather than assuming all constraints form a textbook coloring instance. Neither specialized nor host arm obtained its model within 2 s.
- **Easy successes are not transfer:** small-world parent totals were 19.7/9.2/9.3 ms for host/sym/plain, but the largest individual saving was only a few milliseconds. Flat150 case 2 matched the same limit in both specialized stages (12,220 search nodes), and total process time regressed from 5.06 ms to 10.30/10.33 ms on fallback. Ascending legal colors already introduce unused colors in the canonical order on first descent; the explicit symmetry rule can differ only when backtracking reaches an otherwise allowed alternative unused color. It produced no meaningful improvement in this work-budget sample.
- **Costs:** one worker, 54 cells, same 2 s process cap. Outer elapsed 30.23 s, harness plus descendants 29.90 s user + 0.24 s sys. Summed child wall host/sym/plain 10.069/10.057/10.060 s; summed child CPU 10.023/10.014/10.012 s. Host-to-sym median paired both-SAT wall ratio was 1.333× and host-to-plain 0.998×, on 13 very short completed cells, hence not a material result. CNF census took 0.04 s elapsed and compilation 1.27 s. Sum stage time sym/plain 51.05/50.44 ms; 41.25/40.67 ms was stage work on fallback rows. The maximum measured stage was 10.60 ms with no observed cooperative-watchdog overruns.

## Signed correctness smoke

Outside the timing gate, five fixed signed renames of one SATLIB flat125 parent and one distinct small-world parent (seeds 8621–8625, `flip=1`) produced **20/20 front SAT hits** across the two DSATUR arms. Every rename retained full clause coverage and every model was independently verified on that exact signed original. These ten permutations are correctness checks on two already-easy parents, not independent performance evidence. Additional narrow checks: both arms exhausted the graph search with an uncovered unit and returned only the host's verified model; both abstained on an inconsistent edge-permutation cycle and likewise returned only the host's verified model. All 24 smoke rows verified SAT. Smoke JSONL SHA-256 `4b034576115d9afdf895709d5b40a97fa66d4550d05fc3628b40d61c8f9683d4`.

Independent review confirmed that signed complemented endpoints are matched correctly, aligned permutations use inverse traversal and reject inconsistent cycles, and model decoding and complete original-clause checking precede any SAT output. The candidate is not retained, so incomplete residual symmetry and cooperative I/O are disclosed limitations rather than production interfaces.

## Reproduction

Scratch `/dev/shm/cnf-hour/color` contains `color.cpp`, exact `cover-parser.cpp` (pinned parser/work-budget source from the cover experiment), `acquire.py`, `run.sh`, `report.py`, `inputs.tsv`, `census.log`, `primary.jsonl` and compact `primary.tsv`. `inputs.tsv` records archive/decoded/raw-member SHA-256, source URL/path, and retained bytes for every original. Historical SATLIB `%` end markers, where present, are excluded from the exact timed input bytes; no formula clauses are adjusted. The labels are provenance, not verified answers. SHA-256 source `69390c83cf19bab29b8a9a9d7623618117db11f1558f3c425fb69190bb7f10ec`, parser `c06f8864d7e3e290ac12900c56f7958a9587bd8f9f1cbc79a4cea7b41049231c`, binary `b2ba617c171355d1238ef6a65c20c71b9f4445839fa673766007abfcd3b8aecc`, input manifest `74d43c8b038fb9cfe0f33fd2323c5e6beb53997b57cad4a9a25cf57296deb717`, raw primary `b662122ed31b4f1cc1a471c7ea6efe128bcbe32d21959fd7b2afd29ad01d525a`, compact primary `6a5f8c536c1e46115e70784723a98102965b5f59c0858828a142a9ca5d140d40`.

The [tracked coloring research archive](cnf-plus-color-data.tar.xz), SHA-256 `997faa0daed46e03df8790759ae2905844be02caa2bf75f326a0fee7cce39d8c`, contains the complete implementation, acquisition script, input manifest, both receipt sets and the signed-smoke command; no bulk inputs, binaries or proofs.

```sh
R=/dev/shm/cnf-hour
D=$R/color
export TMPDIR=$D SAT_QUEUE=$R/queue
mkdir -p "$D/sources"
tar -xJf docs/experiments/cnf-plus-color-data.tar.xz -C "$D" \
    color.cpp cover-parser.cpp acquire.py run.sh report.py
satlib=https://www.cs.ubc.ca/~hoos/SATLIB/Benchmarks/SAT
for p in DIMACS/GCP/gcp-large GCP/flat125-301 GCP/flat150-360; do
    curl -fsSL "$satlib/$p.tar.gz" -o "$D/sources/${p##*/}.tar.gz"
done
linked=https://raw.githubusercontent.com/lukehutch/SAT-benchmarks/b295c5ebddbc691788fdc356c44f7175599c6e0a
curl -fsSL "$linked/satlib-sw-gcp/expected.tsv" -o "$D/sources/satlib-sw-gcp.tsv"
# The companion linked tree JSON is obtained as described in cnf-hour-panel.md.
uv run --no-project python "$D/acquire.py"
g++ -std=c++20 -O3 -DNDEBUG -Wall -Wextra -Wpedantic "$D/color.cpp" -o "$D/color"
for f in "$D"/inputs/*/*.cnf; do
    printf 'c input %s\n' "$f"
    "$D/color" --census "$f"
done > "$D/census.log"
scripts/queue.sh add 1 cnf-plus-color-primary "$D/run.sh" "$D/primary.jsonl" "$D/inputs"
scripts/queue.sh run
uv run --no-project python "$D/report.py" --census "$D/census.log" \
    --timings "$D/primary.jsonl" --compact "$D/primary.tsv" --count 18
```

