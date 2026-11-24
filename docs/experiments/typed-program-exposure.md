# Non-KLEE array exposure source-syntax proxy

## Protocol, frozen before scanning

Question: outside the KLEE source, how many known-benign published QF_ABV program/hardware/algorithm checks structurally contain the same immutable pinned array pattern? Use the [versioned SMT-LIB 2025 QF_ABV archive](https://doi.org/10.5281/zenodo.16740866), SHA-256 `e709bac5b6ec9d484f858134f927d0d025514b1b2dcbb8eca9c5dbc16eae0b17`. Count archived rows, not independent programs or mathematical proof attestations. Any sibling parameters, property variants, and equivalent upstream inputs across different encoders remain dependent.

- Stream one `zstd`/tar pass. Enumerate every `non-incremental/QF_ABV/*/*.smt2` member in the archive inventory. Use only the source filters below; skip the formula bytes of other families and subgroups. In particular, skip the entire KLEE family, including all frozen transfer rows. Do not run any solver.
- A cheap byte prefilter requires the substring `Array` and at least nine occurrences of `select`. It is necessary for this specific surface predicate, not sufficient. Comments and strings can pass it; only the structural scan may generate matches. Parse candidate S-expressions, register `declare-const` and zero-arity `declare-fun` arrays of sort `(Array (_ BitVec I) (_ BitVec V))`, and require one standalone `check-sat`. Parse issues are tallied separately, not treated as negative evidence.
- A pin is a literal-index, literal-value select equality on a declared array, in either orientation, whose containing assertion is unconditional. Flatten nested `and` and `!` annotations at assertion roots. Binary `#b`, hexadecimal `#x` and indexed decimal `(_ bvN W)` literals are normalized and their widths checked against the array sort. Equal duplicates count once. Drop arrays with a conflicting pin. A run is at least eight consecutive unsigned indices (not modulo-wrap adjacency) with the same value.
- A read site is a reachable `(select ARRAY INDEX)` in an assertion with `ARRAY` the same unshadowed declared symbol, `INDEX` not itself a BV literal, and an occurrence of a declared symbol reachable from `INDEX` along scoped `let` binding edges. Demand at least one read site on the same array as a qualifying run. Strict exposure additionally excludes a reachable `store` rooted directly (or through a chain of simple lexical aliases) at that array. SMT allows `store` to construct a new array without mutating the base, so report relaxed direct-root exposure before this extra filter too.
- This is conservative and syntactic, not an equivalence check or abstract interpreter. No macro expansion, alias normalization for read roots or pins, simplification of constant expressions, flattening under scoped `let` for pins, or inference of implied equalities; these can miss real exposure. Dead branches, eliminated variables, and symbolic terms algebraically becoming constant can make a structurally eligible row unimportant in practice. Store status refers only to reachable stores in scanned assertions, not transitive macro bodies. The chosen structural count does not establish the optimization is necessary or beneficial on those rows.
- This is not the native range pass's eligibility counter. The native pass checks parser-built nodes, requires an index width ≤64, deduplicates by node identity, need not find a declared-symbol dependency in a non-value index, and can qualify a direct read from the pinned base even if the base is used elsewhere by `store`. The proxy has no native-width cutoff or assertion/node budget; the strict store filter can undercount eligible reads, while the relaxed variant does not require absence of stores. Misses and excess source occurrences are not quantified for this archive without completed native scans of these same rows.
- Save matching paths, relevant array dimensions/run length/site count, and SHA-256. If any strict positives exist, nominate the smallest uncompressed row by `(bytes, path)` in each included family as its prospective representative, before any new solver performance is opened. Representatives from different families are not automatically independent.

## Source scope

Known documented correctness of programs, hardware models or named algorithms is eligible. Algorithm checks and textbook/reference hardware are included in this supplemental structural census, not promoted to production path traffic.

| Included archive family | Member filter and provenance |
|---|---|
| `2018-Mann` | [FIFO and arbiter data integrity](https://explore.smt-lib.org/family/89.html). |
| `2019-Mann` | [RIDECORE](https://explore.smt-lib.org/benchmark/162885.html) and author’s [multiply-decoder functional correctness tutorial](https://github.com/makaimann/ride-core-demo); exact artifact generation is not stated in the benchmark. |
| `2019-Wolf-fmbench` | [Published processor / hardware checks](https://explore.smt-lib.org/family/3.html#QF_ABV), except the `zipmmu` row whose property has not been screened. Includes functional register, bus, cache, TX-length and mutation checks. |
| `20230321-UltimateAutomizerSvcomp2023` | [Ultimate SV-COMP symbolic verification](https://explore.smt-lib.org/family/23.html#QF_ABV), `cs_*` concurrency algorithms and `tree-*` only; exclude SSL and unreviewed device-driver cases. |
| `btfnt`, `pipe`, `calc2` | [Textbook Y86](https://explore.smt-lib.org/benchmark/136428.html), [simple toy processor correspondence](https://explore.smt-lib.org/benchmark/127626.html), [simplified IBM calculator proof](https://explore.smt-lib.org/benchmark/121341.html). |
| `platania` | [Bounded program checks](https://explore.smt-lib.org/family/78.html), named array, sorting, graph or list routines. |
| `brummayerbiere`, `brummayerbiere2` | [Array operations and algorithm verification](https://explore.smt-lib.org/family/81.html), [Hacker’s Delight popcount cross-checks](https://explore.smt-lib.org/family/82.html), including functional off-by-one detectability variants. |
| `bmc-arrays` | [LLBMC](https://explore.smt-lib.org/family/87.html): named sorting and `simple_control_on_input` plus `bfN` (likely Bellman–Ford shared with Platania; matching stem, exact lineage unconfirmed). Omit DES, memory-safety checks and opaque names without verified scope. |

Exclude `klee-selected-smt2` by protocol, `ecc` as a cryptographic target, `sharing-is-caring` and `brummayerbiere3` as theory demonstrations, and `20200415-Yurichev`, `bench_ab`, `dwp_formulas`, `egt`, `jager`, `stp`, `stp_samples` as opaque or mixed-provenance targets without verified benign properties. A zero result is specific to this included archive population and structural grammar, not all software/proof inputs.

Run:

```sh
set -e
uv run --no-project scripts/typed-program-exposure.py \
  /dev/shm/typed-study/program/archives/QF_ABV.tar.zst \
  > /dev/shm/typed-study/program/exposure.json
```

## Calibration on already-unblinded primary discovery only

Compared original program discovery inputs to completed `range` receipts in `/dev/shm/typed-study/shared/primary-discovery/runs.jsonl` from frozen binary SHA-256 `babfa873e9742117f92b570e1ae6bed050e7f52bd66eecccefc3dfb69fe5aadb`. No new solver calls and no transfer rows opened. All 12 KLEE rows were positive even with the strict store filter. Source sites and native unique nodes use different definitions; equality here is measured on these rows only and cannot estimate the false-negative rate in the non-KLEE archive.

| Primary discovery query | Strict source sites | Relaxed source sites | Native reads | Native implications |
|---|---:|---:|---:|---:|
| six `csplit` rows, each | 8 | 8 | 8 | 8 |
| `factor` 000331 | 11 | 11 | 11 | 29 |
| `factor` 000453 | 4 | 11 | 11 | 29 |
| `factor` 000711 | 6 | 13 | 13 | 33 |
| `factor` 004624 | 2 | 8 | 8 | 22 |
| `factor` 004940 | 2 | 8 | 8 | 22 |
| `factor` 004941 | 4 | 10 | 10 | 26 |
| six CBMC QF_BV rows, each (no arrays) | 0 | 0 | 0 | 0 |

The strict store filter excluded some otherwise qualifying sites in five of the six `factor` rows. Relaxing it matched the native read counts on all twelve KLEE discovery inputs, without proving equivalence of the predicates.

## Archive result

**Zero strict and zero relaxed source-syntax proxy positives** in 692 in-scope rows across 11 families. The lexical prefilter excluded 137, leaving 555 parsed with zero parse errors. Among these, 456 had at least one qualifying direct symbolic read on some declared array, but none contained even a qualifying pin run. There are no prospective representatives from this census. This result limits evidence for cross-source transfer; it does not establish that the native pass would find zero opportunities in these formulas.

| Archive family | Archive rows | In scope | Prefilter negatives | Parsed | Parsed rows with direct symbolic reads | Parsed rows with pin runs |
|---|---:|---:|---:|---:|---:|---:|
| 2018-Mann | 5 | 5 | 0 | 5 | 0 | 0 |
| 2019-Mann | 1 | 1 | 0 | 1 | 1 | 0 |
| 2019-Wolf-fmbench | 16 | 15 | 1 | 14 | 0 | 0 |
| 20200415-Yurichev | 1 | 0 | 0 | 0 | 0 | 0 |
| 20230321-UltimateAutomizerSvcomp2023 | 64 | 24 | 0 | 24 | 1 | 0 |
| bench_ab | 119 | 0 | 0 | 0 | 0 | 0 |
| bmc-arrays | 39 | 19 | 0 | 19 | 0 | 0 |
| brummayerbiere | 293 | 293 | 115 | 178 | 162 | 0 |
| brummayerbiere2 | 22 | 22 | 12 | 10 | 0 | 0 |
| brummayerbiere3 | 10 | 0 | 0 | 0 | 0 | 0 |
| btfnt | 1 | 1 | 0 | 1 | 1 | 0 |
| calc2 | 36 | 36 | 0 | 36 | 24 | 0 |
| dwp_formulas | 5,765 | 0 | 0 | 0 | 0 | 0 |
| ecc | 52 | 0 | 0 | 0 | 0 | 0 |
| egt | 7,719 | 0 | 0 | 0 | 0 | 0 |
| jager | 2 | 0 | 0 | 0 | 0 | 0 |
| klee-selected-smt2 | 595 | 0 | 0 | 0 | 0 | 0 |
| pipe | 1 | 1 | 1 | 0 | 0 | 0 |
| platania | 275 | 275 | 8 | 267 | 267 | 0 |
| sharing-is-caring | 40 | 0 | 0 | 0 | 0 | 0 |
| stp | 40 | 0 | 0 | 0 | 0 | 0 |
| stp_samples | 52 | 0 | 0 | 0 | 0 | 0 |
| **Total** | **15,148** | **692** | **137** | **555** | **456** | **0** |

Local stream/hash/parse pass: 235.79 s total wall, peak RSS 3,484,220 KiB. [Compact per-family counts](typed-program-exposure.tsv) are preserved; full JSON is `/dev/shm/typed-study/program/exposure.json`. No solver calls and no frozen transfer formulas were read in this scan.

## Native follow-up

The [frozen native preprocessing-only scan](2026-11-24-typed-decision.md) completed with zero detections on 691 rows at 5 s; the 1.169 GB RIDECORE row (`2019-Mann/ridecore-qf_abv-bug.smt2`) timed out. A separate 45 s follow-up completed in 12.39 s with two eligible reads and two emitted implications. This is a confirmed miss by the source-syntax proxy and demonstrates applicability to an independent generator, not a solve-time benefit. The original 5 s screen remains censored on that row.
