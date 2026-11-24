# Typed-program panel: provenance and preregistration

Frozen before any local solver runs on the panel. Hypothesis: real symbolic program queries have typed operations large enough to expose a meaningful cost in frontend, bit-blast or array handling, not just a SAT-engine effect. First measure the existing native implementation with its defaults; do not select inputs by archived solver results, source `:status`, or local performance. A discovery item is expensive at ≥0.1 s external wall. Use 5 s native wall budget with 10 s independent process safety cap, one process at a time. This census is descriptive, not a SAT/UNSAT correctness test or a solver comparison. Do not run the transfer rows until the director releases them.

## Sources and licensing

Both objects come from the versioned [SMT-LIB 2025 non-incremental release](https://doi.org/10.5281/zenodo.16740866) ([file hashes from the record API](https://zenodo.org/api/records/16740866)). The archive labels are QF_ABV and QF_BV; selected files are byte-identical to their members. No translation, path reconstruction, CNF lifting, artificial incrementality, or instruction-semantics generator was applied. These benchmark artifacts are CC BY 4.0 unless the file states otherwise; original program source is a separate work. No source or benchmarks are vendored here.

| Archive | Bytes | Zenodo MD5 | Local SHA-256 |
|---|---:|---|---|
| `QF_ABV.tar.zst` | 138845256 | `ea239b30bbcc7a7f1042b2a98e38351a` | `e709bac5b6ec9d484f858134f927d0d025514b1b2dcbb8eca9c5dbc16eae0b17` |
| `QF_BV.tar.zst` | 1732883333 | `9bb268ced812a004edfd9876aea025bb` | `c6b7010feac048f5ef6c455f7454de519cd07d7c4642da6a41465f92e3a8b560` |

Release MD5s and the path selection rule were frozen before the first KLEE run. Local SHA-256 values were computed from the completed downloads, before opening that archive's solver results.

- [KLEE selected SMT-LIB queries](https://explore.smt-lib.org/family/86.html), Hristina Palikareva and Cristian Cadar, KLEE 2014 experiments. Real GNU Coreutils applications; `factor` factors integers, `csplit` splits text at argument-specified boundaries, `expr` evaluates an expression, and `[`/`test` evaluates a shell predicate. [The associated methodology](https://srg.doc.ic.ac.uk/projects/klee-multisolver/) explains how path constraints, branch queries and counterexample queries arise from KLEE's LLVM execution on Coreutils; the paper's suite uses Coreutils 6.10. The SMT archive does not establish the exact source revision, query-trigger classification, or live solver context per file. This is not an ISA/lifter trace. The selected archive contains prefiltered query populations, not random Coreutils traffic. The two `cu-*` strata for `[`/`test` are siblings of one program, not independent evidence. The two `pr` queries from the additional contributor are omitted because their execution setting is not established here.
- [CBMC bmc-bv-svcomp14](https://explore.smt-lib.org/family/231.html), native CBMC 4.7 encodings of 32-bit SV-COMP C verification tasks, not raw traces or assembly. Only arithmetic/correctness tasks are allowed; no SSL protocol cases or bug-finding targets. See the [2014 competition description](https://sv-comp.sosy-lab.org/2014/benchmarks.php), [corresponding source directory](https://github.com/sosy-lab/sv-benchmarks/tree/2a7ed1d2bd437b862dff1f4ca21bee1d516fc88a/c/bitvector), and its [attribution to Alberto Griggio's Kratos evaluation package](https://raw.githubusercontent.com/sosy-lab/sv-benchmarks/2a7ed1d2bd437b862dff1f4ca21bee1d516fc88a/c/bitvector/README.txt). These are real verification conditions emitted from C programs, but curated verification kernels, not production-application traffic or independent path queries. The `byte_add` tests share multi-precision addition code; `gcd` tests share a GCD procedure; `sum02` checks the closed-form sum; `num_conversion_2` reconstructs a byte; `soft_float` tests share software floating-point code; interleave/modulus/parity share [Stanford Bit Twiddling Hacks](https://graphics.stanford.edu/~seander/bithacks.html) lineage. Files with different unwind bounds are siblings; only bound 17 is in the sampling frame. Do not count variants or possible repeated SSA fragments as independent.

## Size-only sample, grouped split

In each block, select candidates using the literal relative-path glob(s) below. Rank by uncompressed byte size, ascending, with full relative path ascending as a deterministic tie-break. For block size `n` and fixed row budget `k`, choose zero-based positions `floor((2i+1)n/(2k))`, for `i=0..k-1`, one midpoint per rank stratum. Each selected file must contain exactly one ordinary `check-sat` and no scope/assumption/reset commands; no replacements. If candidate count or structural checks fail, stop rather than silently modify the rule. No byte-identical input may repeat. The frozen manifest rows are `split<TAB>source<TAB>path<TAB>sha256`, sorted as tuples, and paths are relative to `/dev/shm/typed-study/program`.

| Split | Provenance block (manifest `source`) | Family-local filter | Rows |
|---|---|---|---:|
| discovery | `klee-coreutils-csplit` | `cu-no-caches/_csplit-query-*.smt2` | 6 |
| discovery | `klee-coreutils-factor` | `cu-no-caches/_factor-query-*.smt2` | 6 |
| transfer | `klee-coreutils-expr` | `cu-large-qids/_expr-query-*.smt2` | 1 |
| transfer | `klee-coreutils-test` | `cu-*/_lbracket-query-*.smt2` | 6 |
| discovery | `cbmc-svcomp14-byte-add` | `byte_add_[12]_true.c.17.smt2` | 2 |
| discovery | `cbmc-svcomp14-gcd` | `gcd_[123]_true.c.17.smt2` | 3 |
| discovery | `cbmc-svcomp14-sum02` | `sum02_true.c.17.smt2` | 1 |
| transfer | `cbmc-svcomp14-bit-hacks` | `interleave_bits_true`, `modulus_true`, `parity_true` + `.c.17.smt2` | 3 |
| transfer | `cbmc-svcomp14-num-conversion` | `num_conversion_2_true.c.17.smt2` | 1 |
| transfer | `cbmc-svcomp14-soft-float` | `soft_float_[12345]_true.c.cil.c.17.smt2` | 3 |

The frozen `soft_float` rows are 2, 3 and 1 in rank order, from the Explorer sizes `13,997,826` (2 and 5, filename tie-break), `14,002,102` (3), `25,922,477` (4), `26,316,143` (1). The other CBMC globs select all matches. The KLEE byte-hash rows were produced locally from the pinned archive before any solver work. If either archive contains a different path slate, stop rather than resample after timing.

Total: 32 rows, 18 discovery in five blocks; 14 untouched transfer in five other blocks. Distinct program blocks may still share compiler, tool, Coreutils/CBMC support code or source contributors; the split rules out known program siblings, not shared generator lineage. Report block-level conclusions and per-formula measurements separately. In particular, do not generalize a result from one factor query to applications, from these C/LLVM-derived benchmarks to instruction-set symbolic execution, or from this sample to general KLEE traffic.

## Reproduction and decision

```sh
set -e
uv run --no-project scripts/typed-program-fetch.py
uv run --no-project scripts/typed-program-census.py \
  /tmp/ConcolicTrace/research/bitwuzla-381547632149ad52998f8ef202823d67fa694895/build/src/main/bitwuzla \
  /dev/shm/typed-study/program/baseline
```

The pinned binary's SHA-256 is `e9eff4f5a1d31d68100688ef235b65046b514f0ebd5dc14c359e633e59ac1dde`; run it with `--stats --print-model -t 5000`. The native process timer starts before parsing; the external timer additionally includes process launch and shutdown. Preserve raw logs and classify interrupted status/counters separately. Profile with built-in phase counters on this same run rather than rerunning the baseline. Use the original operator-occurrence counts to distinguish typed work from native preprocessing, bit-blast, CNF encoding, array checks and SAT time. Timers are nested and may be incomplete on interrupted rows; do not treat their sums as a wall-clock partition. Models/UNSAT statuses are not verified evidence in the baseline ledger. A separate independently evaluated witness is required before using any SAT result as correctness evidence; solver agreement is not an UNSAT proof. If expensive work has no common typed mechanism across discovery blocks, report that limitation rather than inventing a broad algorithm case.
