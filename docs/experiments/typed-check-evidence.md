# Independent evidence for the typed-caller study

`source_sat_verified` means a Z3 engine established every original SMT-LIB assertion after substituting the witness actually captured from the solver. The checker requires one ground value per declared constant, even unused ones; no values are synthesized or completed. It accepts BV/Boolean literals and BV-to-BV arrays with a default and stores, including `let`-shared values. A missing value is `rejected` with `failure_kind=model_incomplete`, not a disagreement or a SAT success. An unsupported or false witness also rejects. This checks the SMT assertions, not the software or hardware frontend that produced them.

Z3's own reference witnesses go through the same ground-value checks, but are not an independent-engine cross-check.

`clausal_unsat_verified` means fresh Kissat solved our independently generated CNF and `sat-bench check-proof` successfully replayed DRAT against its canonicalization. Z3 simplifies, bit-blasts, and Tseitin-encodes one precise subgoal. Array reads have distinct auxiliaries and explicitly enforced congruence for potentially identical indices; an observed finite function extends to a total array. Residual arrays and non-propositional literals are rejected. Generated CNF and proof digests must match the canonical replay's reported identities. This verdict checks only the clausal level: the source-to-CNF translation is not independently certified by DRAT.

`source_cpc_unsat_verified` separately means Ethos proved `false` at assumption level zero with exactly `correct` and no trusted steps. It checks against a literal `(reference ...)` of the original bytes, not Ethos's CLI `--reference`. The wrapper removes only the solver envelope and type-checked duplicate original declarations; it rejects unexpected commands, extra assumptions inside pushed scopes, and unbalanced scopes. This is source-level SMT evidence relative to the pinned CPC signature/checker, not a claim about the original C, binary, or HDL. The proof producer is cvc5; that is a separate solve and its time is evidence overhead, not native solver time. Unsupported source/proof syntax, Ethos errors, `incomplete`, size caps, and timeouts remain `cpc_inconclusive`. The eager-array diagnostic has its own deadline and does not rewrite the primary 10-second CPC results.

The batch runner accepts only native claim rows bound to capture-time source and stdout SHA-256. It snapshots the matched bytes privately and compares the checker's returned identity before assigning verification. Identical source+SAT stdout or identical UNSAT source is checked once per lane and settings in one invocation; `reused` records the shared receipt, not a zero validation cost. Old preliminary KLEE native records lacking capture-time stdout digests are not admitted. Each receipt records wall time and per-stage wall/CPU (including child CPU). `not_requested` marks nondecisive native cells. Clipping or interrupted evidence never promotes an unchecked claim.

The proof tools and CPC signatures are hashed as they are copied and then used only from private copies. Captured source, stdout, and tool files must be regular files; FIFOs are rejected without blocking. Confirmation timing rows marked `private_snapshots` replay against the actual saved timed input snapshot. Earlier race timings assumed the original corpus paths remained static between preflight and solver open; their post-hoc evidence does not establish the timed open.

Detailed receipts: [primary, confirmation, references, copies and controls](typed-check-evidence.jsonl.gz), and the separate [outside-deadline eager CPC supplement](typed-cpc-eager-evidence.jsonl.gz). These are evidence receipts and content fingerprints, not a bundle of the original SMT or proof bytes.

## Pinned tools

- Python 3.12, `z3-solver==4.16.0.0`. Loaded Linux `libz3.so`: `7d8507589c3f5cd194c156d70bfcdc935a713784f7df36553c8f0b8d22347fc8`.
- `/tmp/algebra-prize/{kissat,sat-bench,drat-trim}` exact binary pins in [`typed-check.py`](../../scripts/typed-check.py). `sat-bench check-proof --drat-trim PIN --timeout 30 INPUT.cnf PROOF.drat` uses the canonical independent input parser/check path. The tools may be placed under a different `--tool-dir` for standalone runs, with unchanged SHA-256.
- [cvc5 1.4.2 static Linux x86-64 release ZIP](https://github.com/cvc5/cvc5/releases/download/cvc5-1.4.2/cvc5-Linux-x86_64-static.zip) `7eb18f8c814c36a46c5a7d003983e9cfbc4b0a9828d6dd596239291bd4cc61d8`; [cvc5 source tar](https://codeload.github.com/cvc5/cvc5/tar.gz/refs/tags/cvc5-1.4.2) `795099b277bfa79a3c9a11c8d3fec780452031dc89ddcc170003963aa3521343`. Extract the release and `cvc5-cvc5-1.4.2/proofs/eo/cpc` from the tar under the CPC bundle dir. [`typed-cpc.py`](../../scripts/typed-cpc.py) pins the cvc5 executable and all 51 `.eo` files (sorted relative ASCII path, NUL, raw SHA-256, concatenated and hashed).
- [Ethos 0.2.5 source tar](https://codeload.github.com/cvc5/ethos/tar.gz/refs/tags/ethos-0.2.5) `b4d4bfb69a2a4389c84db9976fd9f9ef68fce89438798070c0fff102d0b66958`. Apply [`typed-ethos-diagnostic.patch`](typed-ethos-diagnostic.patch) to replace `abort()` after a flushed fatal diagnostic with `std::_Exit(EXIT_FAILURE)`. No proof rule or proof acceptance changes. Do not use the stock aborting binary for diagnostic negatives. CPC subprocesses use output pipes and an external watchdog rather than cvc5's abort-prone internal deadline or a file-size signal; the Linux watchdog kills and reaps even detached descendants. These measures do not change global desktop crash reporting.

The soft-rejection Ethos build was GCC 16.2.1, CMake 4.3.0, Ninja, Release (`-O3 -DNDEBUG`, upstream `-Wall -Wno-deprecated -std=gnu++17`), `BUILD_STATIC=OFF` with static GMP 6.3.0 `libgmp.a` SHA-256 `dd122f8d0d3bf66ffa955a86f49b7ccdb46a6c0bd50b4609d8acf6c522091c36`. The pinned checker was built at the default absolute bundle path (source paths can be embedded in diagnostics). With the archive in `$BUNDLE`, the repository root as `$REPO`, and the pinned GMP install as `$GMP_PREFIX`:

```sh
mkdir "$BUNDLE/soft-source"
tar -xf "$BUNDLE/ethos-src.tgz" -C "$BUNDLE/soft-source" --strip-components=1
patch -d "$BUNDLE/soft-source" -p1 < "$REPO/docs/experiments/typed-ethos-diagnostic.patch"
cmake -S "$BUNDLE/soft-source" -B "$BUNDLE/soft-source/build" -G Ninja \
  -DCMAKE_BUILD_TYPE=Release -DBUILD_STATIC=OFF -DCMAKE_PREFIX_PATH="$GMP_PREFIX"
cmake --build "$BUNDLE/soft-source/build" --target ethos
install "$BUNDLE/soft-source/build/src/ethos" "$BUNDLE/ethos-checked-exit"
sha256sum "$BUNDLE/ethos-checked-exit"
# f987a9414c0c1430947d1e29cf06ef12479f3697c16c5ff30505c14d3f2f7747
```

## Replaying evidence

```sh
run() { uv run --python 3.12 --with z3-solver==4.16.0.0 python "$@"; }
run scripts/typed-check.py sat input.smt2 captured-solver.stdout
run scripts/typed-check.py unsat input.smt2 --timeout 30 --artifacts NEW_DIR
run scripts/typed-cpc.py input.smt2 --timeout 10 --bundle "$BUNDLE"
run scripts/typed-cpc.py input.smt2 --raw-proof captured-cvc5.stdout --timeout 45 --bundle "$BUNDLE"
```

The batch driver assumes the default CPC bundle at `/dev/shm/typed-study/shared/cpc`. In the commands below `$STUDY` is the study scratch root, `$SHARED=$STUDY/shared`, and the capture ledgers and raw stdout files have the layout used by [`typed-race.py`](../../scripts/typed-race.py) and the archived native receipts. Run a single worker directly, or enqueue `--jobs 3` using [`queue.sh`](../../scripts/queue.sh) so concurrent evidence work holds the machine lock. Repeating a ledger with different source roots resolves each row by source SHA; copies have their own cohort. The final batch includes the proof-native discovery census as another captured input, without external receipt reuse.

```bash
args=()
for panel in primary-discovery primary-transfer cvc5-discovery cvc5-transfer one-core snapshot-discovery snapshot-transfer; do
  for root in "$STUDY/program" "$STUDY/proof"; do
    args+=(--panel "$SHARED/$panel/runs.jsonl" "$root" "$SHARED/$panel")
  done
done
args+=(--panel "$SHARED/copies-race/runs.jsonl" "$SHARED/copies" "$SHARED/copies-race")
args+=(--panel "$STUDY/proof/typed-proof-native.jsonl" "$STUDY/proof" "$STUDY/proof/typed-proof-raw")
run scripts/typed-check-evidence.py "${args[@]}" --split discovery --split transfer --split copies \
  --lane sat --lane clausal --lane cpc --out final-all-evidence.jsonl
# --lane sat --lane clausal omits CPC entirely.
```

The outside-deadline csplit check uses `--eager-arrays --timeout 45 --max-proof-bytes 33554432` or replays the retained raw proof byte-for-byte. Its cvc5 option is `--arrays-eager-lemmas` in addition to `--dump-proofs --proof-format-mode=cpc --proof-granularity=dsl-rewrite`. Its receipt records time for the producer, binding and verifier separately (a replay has no producer time of its own).

## Checked results

Counts below are claim cells. The main ledger contains 1,059 receipts and 133 fresh checks after sharing identical inputs within each lane: 63/63 SAT witnesses, 28/35 clausal UNSAT, 4/35 CPC UNSAT. No capture hash or checker identity mismatches occurred.

| Batch | SAT witnesses | Clausal UNSAT | Source CPC UNSAT | Nondecisive solver cells |
| --- | ---: | ---: | ---: | ---: |
| Original discovery, including separate cvc5 controls | 61/61 | 98/103 | 24/103 | 22 |
| Original transfer, including separate cvc5 controls | 36/36 | 28/60 | 0/60 | 36 |
| Snapshot confirmation discovery | 61/61 | 98/103 | 24/103 | 22 |
| Snapshot confirmation transfer | 36/36 | 28/60 | 0/60 | 36 |
| One-core controls | 6/6 | 5/5 | 0/5 | 1 |
| Renamed/reordered discovery copies | 20/20 | 20/20 | 0/20 | 0 |
| Descriptive native proof census | 5/5 | 6/7 | 4/7 | 1 |

Of the seven fresh inconclusive clausal checks, one reached the Kissat wall limit, two reached the canonical replay limit, and four got inconclusive canonical exit 3. No rejection is counted as an opposite solver answer. The 31 fresh inconclusive CPC checks include producer deadlines, output caps, and unsupported proof-local names; these do not establish a proof failure or a contradiction at source level.

The separate eager supplement verified six of six original csplit queries. Generation took 11.110–13.116 s and Ethos 0.968–1.014 s, excluding binding; proofs were 6,244,393–6,246,364 bytes. The 000046 producer time is from the retained cvc5 run; its raw proof was accepted again by the hardened checker. All six original csplit queries remained inconclusive in the main ledger's 10-second producer lane.

Integration cases are in `scripts/typed-check-test.py`, `scripts/typed-cpc-test.py`, and `scripts/typed-check-supervise-test.py`. They exercise incomplete or incorrect witnesses, incremental/unsupported input, a satisfiable name collision, a bare CR inside a comment, wrong-source and empty proof, pushed-scope assumptions, digest misbinding, and harmless detached grandchildren/output overflow. These negatives establish fail-closed behavior, not proof-rule completeness.
