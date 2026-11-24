# Typed proof panel: pre-registration

Freeze: 2026-11-24, before executing any solver on these rows. This is a small purposive census, not a statistical sample of SMT-LIB. Hypothesis: real proof obligations preserve enough native bitwise structure to merit a typed candidate investigation; measure actual operator prevalence and identify the end-to-end ≥0.1 s discovery frontier, not a win over any baseline. Stop after the native discovery census and an untouched, provenance-separated transfer panel. No transfer solve or per-row feature inspection before the director releases it.

## Source and row rule

Use the exact standard non-incremental QF_BV archive of [SMT-LIB release 2025.08.04](https://doi.org/10.5281/zenodo.16740866), object `QF_BV.tar.zst` (Zenodo metadata: 1,732,883,333 bytes, MD5 `9bb268ced812a004edfd9876aea025bb`). `typed-proof-archive.tsv` below the same directory pins its locally computed SHA-256 before timing. `typed-proof-fetch.tsv` names the exact members chosen by these rules using paths relative to the QF_BV root. No new encodings, filters on status, runtime, or XOR prevalence, or replacements for timeouts or parse failures. All sources are benign compiler, circuit, or ISA verification; file contents and submitter caveats apply.

| Split | Source lineage / target | Frozen sample |
|---|---|---|
| Discovery | [Buchwald–Fried](https://explore.smt-lib.org/family/234.html), compiler instruction selection synthesis with counterexample checking | Include the sole `counterexample.dump.*` QF_BV row, not the three `synthesis.dump.*` rows (their query purpose is different). |
| Discovery | [Brummayer–Biere 2](https://explore.smt-lib.org/family/82.html), formal VCs for signed/unsigned hardware multiplication-overflow units | Each distinct `smulov{1,2,3,4}` and `umulov{1,2}` property template exactly once, width 32 irrespective of zero padding. These are six templates from one research lineage, not six independent systems. |
| Discovery | [Goel hwbench](https://explore.smt-lib.org/family/4.html), Averroes 2 safety verification | Six named hardware models across arithmetic/state machines and peripheral/control designs: `counter_v`, `h_CRC`, `h_Rrobin`, `h_TicTacToe`, `usb_phy`, `v_Unidec`. Use the unique non-incremental SMT2 for each, except `v_Unidec` where the no-width-prefix query breaks the tie; preserve each archived width/one-shot query mode. Treat the six as one generator block even if the underlying designs differ. These are safety-verification subqueries, not certificates for whole-design properties. |
| Transfer | [Gurtner](https://explore.smt-lib.org/family/220.html), Rosette-encoded RV32I reductions | One unsuffixed query per property/opcode group, matching 32-bit width and bound 32 for `SRAI-SAFE`, `SRL-SAFE`, `SRLI-SAFE`, `AND-NESTED`. For `SLL-NESTED` the largest available unsuffixed width at most 32, still bound 32. Width/unroll variants or counterexample-cause alternatives not sampled. Five queries are one project; the results concern the recorded bounds, not an unbounded ISA proof. |
| Transfer | [Calypto](https://explore.smt-lib.org/family/133.html), sequential equivalence VCs | Three smallest positive `problem_<n>.smt2` IDs. Designs are anonymized; count as a single project, and do not infer independence among them or assume the underlying IP provenance is known. |

Catalog correction before any timing: the explorer family table mixed archive partitions. The original unprefixed CRC, Tic-Tac-Toe and b02 paths were present only in the incremental archive; kept the first two designs with the available non-incremental variants, replaced b02 with round-robin, and refroze the exact names in `typed-proof-fetch.tsv`. No model or solve observation went into this correction.

No shared named generator or project across the split. Goel’s public designs are identified by model labels but not all exact source commits are known; Calypto’s anonymization prevents ruling out common underlying design provenance on that arm. Use Gurtner as the demonstrably different transfer project. The multiplicity of rows within a project is not the number of independent replications. The library is the archived source of the original SMT2 VCs; benchmark names and SMT-LIB metadata supply correspondence (not a rebuild of proprietary systems or a fresh LLVM/Rosette translation).

## Protocol

- Hash raw archive and selected untouched bytes, keep the actual inputs under `/dev/shm/typed-study/proof`; deliver only path/hash manifests. For discovery, count SMT-LIB operation occurrences in source syntax outside comments/strings and record checks/assertions. Counts are not distinct typed DAG nodes or a semantic parity analysis.
- Native Bitwuzla `0.11.0`, binary SHA-256 `e9eff4f5a1d31d68100688ef235b65046b514f0ebd5dc14c359e633e59ac1dde`, run each discovery row once sequentially with default options and `--stats --print-model -t 5000`. Measure per-process elapsed time (launch, parse, solve, stats and any model output); external kill at 10 seconds prevents stuck runs. Record solver status, return code, raw outputs in scratch, and whether observed wall exceeds 5 seconds. Discovery census only, not an otherwise-idle performance comparison. Failed parses/timeouts remain rows.
- Native UNSAT without an independently checked certificate is `unsat_unchecked`. SAT output is not correctness evidence unless independently checked against the original SMT-LIB assertions. No solver status or archive `:status` is a proof. If the needed validation is unavailable, label the result accordingly and do not use it for correctness claims.

## Reproduction

Run from the study checkout. The optional second fetch argument reuses a previously downloaded archive; with no argument the fetcher downloads it under the proof input root. The fetched files themselves are not redistributed.

```sh
set -euo pipefail
root=/dev/shm/typed-study/proof
manifest=docs/experiments/typed-proof.tsv
binary=/tmp/ConcolicTrace/research/bitwuzla-381547632149ad52998f8ef202823d67fa694895/build/src/main/bitwuzla
bash scripts/typed-proof-fetch.sh "$root" | diff "$manifest" -
env -u BITWUZLA_SAT_TRACE -u CADICAL_API_TRACE uv run --no-project \
  scripts/typed-proof-census.py "$binary" "$manifest" "$root" "$root/typed-proof-raw" \
  > "$root/typed-proof-native.jsonl"
```
