# Symmetry and SBVA transfer on kissat's hard frontier

## Hypothesis and protocol

Symmetry breaking can expose structure that a CDCL solver does not otherwise
exploit, and SBVA can compress repeated clause patterns. At least three paired
gains in a family against kissat at the same budget are the prespecified
screening finding; absent such a family, do not port the technique on this
screening evidence. Baselines are kissat 4.0.4 and CaDiCaL 3.1.0 on the
original CNFs. No Rust solver changes and no held-out data were used. Machine:
Ryzen 9 9950X, 16 physical cores. The starting commit was `1d3c050`.

`dev-hard` comprises the 294 dev pool-v2 entries whose 60 s calibration
verdict was exactly `timeout`. Selection and symlink commands are in
`benchmarks/README.md`. The screen takes the first five hashes in sorted order
in each named family (four for tree-decomposition): 79 total. This is not a
random sample. The exact hashes follow; all are GBD hashes.

```text
cardinality-constraints: 02223564bd2f5c20768e63cf28c785e3 1bda6f076bbed75ed4250946919446a6 22fdbcb094a1c1b513b8fd90e9b50f65 37fde221cfa265eb7ec2c221e5272686 44f9463b7fb3a23027aa4520f3bafe61
cellular-automata: 4da0a6b2df4e019692573208b3ddceed 6296e098cc09de8bb7ce12138c2a77c8 83c4a55772eb377fd79b42d8510db31f a8b6af92314b321b3614ded2da24b2dd cd361d33986dccd7f2d86016d6c35241
circuit-multiplier: 22505280326ec66ba807b8b4edc48e1a 30c44e6084a893593d64d500551872cb 36503f7af8c8352b64ec2104cd2499c5 9862d27fe2528635f363e0f7645b2c53 a45aefde8bb26edb9634004146d0de89
coloring-clique: 0a4ed112f2cdc0a524976a15d1821097 292bedf65cee7cc38fe8b2725eb50868 4408f30395fb799e01b34b0dc7ee1d62 f4064d73fd6e69caf154046e61fea7b8 f88afbcd8b4c29a8c1b3518caa4e949c
cryptography-ascon: 075ca0a158690a55b7254d9aaee2e103 8fcc57f6c75cb2ac48d19e3038ad3c6c 96ae6bde39369f75aa975b0f5b74c325 9f3ef12b5b68f92eb9265721ea73bb03 a5419a63d913bde0ba5bcd8a8571342f
independent-set: 2b032f8a8976a302ad125eb50a3e8445 2bdfcf23ac1829912a408402a540972a 46d75199933980fdb856f13e5b1817dd 4a8285a53f30b35016b0c85ea17ba155 a6ed647f85f20be4aedd1e9ce31cbdcd
interval-matching: 262009b8df6350761c7dfc8761f0af79 4f38f4b005cc54122135c8c21aec4b85 52be8740aab896317320cd44a5d2af2f 67904554c73addf89fe675bd8e494641 8c7477dc33a412514998a2fd6b32dbf5
multiplier-equivalence-checking: 321732c1a401ff109b2f2b447e3dbe5e 418b8aa42088cb0b1d85014dfa285b25 60e39615d3af069932865a28b1bf6330 91c429adc2dc8430461b6d87a9aef335 98a991c902324b02349e766ad357cdc6
perfect-matching: 116bae11adddfa555f2e21f8ee678de5 1527378fc216e0506bf8b63d0fad56be 50d081a4b18eecdd0bc120f634d57a26 9a296539e33398c9ae36663371a63b39 b5c3e33e90f4c95502754c7e2e92a6d2
rooks: 03c8a9ffce923a8cb3452f18d371eacf 1b3c7ac17705be94daaddb5f5ae4816b 229108125d69a62534637e0241cb8f43 88e8e528598da1f8795239396e427dc7 9ebe01fac83633665d51bcf623a9f1eb
rubikcube: 047c92e7c0a36a23d8107f4313517719 1ad0c3475bd75896993d45245e3a81eb 8ac6fa76df5e0af8cf30e5c3f3a809f8 9f103bae33a5e3d957fccbb41e208d16 a48bfbd6ad8a8c4b9475291fdc540f1b
scheduling: 7ff8c9781b3ada449ce489cdf444a760 849b95fcc6b5ad7e11b65227b7aa5c5b 8e883992b13498772ed8af6df10e557c bc5a06872fa6dfc9acbc7f782f0a4439 cc30e4eedbcf9c3bc110894d08781246
sgen: 107e43f3e7616bc80201d3694a7fba14 245e9b5cdf197b523d57f35ac2fcb303 3bacf8f8a189a4874abcd160a6cb9517 40937c05ccf277ed8d2f6dd09ba28878 4801c06fbc3a4d6fbaf347b80b3b961a
station-repacking: 0d7f17f04ed073a8ea39e72783186cdb 34323d942ba720695022bb1251190a01 a2ca167a8fdbf165f40b5d6dee94b040 b0384906155607b261b2fb070399ee2e b71310d81f17312ecd887797456b0fb7
tournament: 1f1ab0fd7da480fb9736da2b3e985fb8 60e9b195b9e92db3cfe16916d53757c0 d1a2352797c89d56f217e8f8ddc64c82 d3a1b763497b09902fd0a3c6afadae63 f4ca5fca83e870d2ed56f2b00b074ed4
tree-decomposition: 1f49f37f051af218337c654f120cf4d0 431aa052e2101d8018df4a2abe0ce0d4 9421f6e82c45ee7b58d5bcbe860ca3cc f746dae2050dd4aa48bcd53e8bd897b4
```

## Tool and execution details

Satsuma `bdfd13d1c82ddcbeb56ed47c48b74b6cef4f510b`, dejavu
`f9844859d9f3be5558a8f3957029236a7d26ff65`; SBVA
`35e74d02aa1b0970d53fef1c86171e596d0da453`, Eigen 3.4.0. The symmetry
installer build commands and SBVA build were run independently; the full
`scripts/fetch-tools.sh` was **not** rerun end to end. Satsuma's upstream
CMake follows dejavu's main branch by default; our installer pins it and
overrides FetchContent. The separately built installer-path Satsuma binary was
byte-identical to the experiment binary.

Each wrapper executes Satsuma `fix --add-reduced-as-unit`, or SBVA `-t 10`,
then kissat; both preprocessor and solver consume the same 120-second outer
wall limit. SBVA may overshoot its internal cap between iterations. Satsuma's
units preserve assignments for variables it reduces; wrapper output projects
auxiliary variables away. `sat-bench` checks every SAT witness against the
**original** formula. No proofs were requested; all UNSAT answers are
`unsat_unchecked`, in particular symmetry-breaking clauses are not necessarily
DRAT-derivable. Unchecked UNSAT is not proof-verified evidence. An invalid SAT
model is a wrong answer and is never counted as solved. One default seed, no
PB arm, and parallel wall timings are exploratory only. Preprocessing records
are in `/tmp/hard-transfer/*.json`; formulas and scratch are in `/tmp`.
The original SBVA wrapper passed the input through without canonicalizing
line breaks; SBVA ignores tokens following the first terminating zero on a
physical line. Review found this could produce false UNSAT on other DIMACS
inputs. A subsequent explicit scan of all six SBVA `unsat_unchecked` inputs
found every clause terminated once per physical line, so this framing bug did
not affect those six claims. The wrapper now canonicalizes CNF before either
preprocessor, and timeout-safe scratch cleanup was added. Reproducing with the
fixed wrapper includes that canonicalization overhead, unlike the measured run.


Commands, from the worktree root:

```sh
cargo build --release -p sat-bench
mkdir -p /tmp/hard-screen/chunk{0,1,2,3}
awk -F'\t' 'BEGIN{split("rooks sgen interval-matching perfect-matching independent-set tournament coloring-clique tree-decomposition scheduling station-repacking cellular-automata rubikcube circuit-multiplier multiplier-equivalence-checking cryptography-ascon cardinality-constraints",a," "); for(i in a) wanted[a[i]]=1} NR>1 && wanted[$3] && n[$3]++<5 {print $3 " " $1}' benchmarks/sets/dev-hard.tsv > /tmp/hard-screen/cohort.txt
n=0; while read -r family hash; do chunk=$((n/25)); ln -s "$PWD/benchmarks/gbd/dev-hard/$hash.cnf.xz" "/tmp/hard-screen/chunk$chunk/$hash.cnf.xz"; n=$((n+1)); done < /tmp/hard-screen/cohort.txt
for chunk in 0 1 2; do
  /usr/bin/flock /tmp/sat-machine.lock target/release/sat-bench run \
    --solver 'kissat=tools/bin/kissat -q {input}' \
    --solver 'cadical=tools/bin/cadical -q --modelalllits=true {input}' \
    --solver 'satsuma=uv run scripts/hard-transfer.py satsuma {input}' \
    --solver 'sbva=uv run scripts/hard-transfer.py sbva {input}' \
    --instances "/tmp/hard-screen/chunk$chunk" --timeout 120 --jobs 16 \
    --cache-dir /tmp/sat-bench-cache --out "runs/hard-transfer-stage1-$chunk.jsonl" \
    --tag hard-transfer-stage1 || exit $?
done
```

For machine sharing, the final four instances were run separately, at four
jobs, without a lock as permitted for up to four processes. The original
loop attempted chunk 3 after its directory was renamed and exited without
running it; the reproduction above omits that unsuccessful invocation.

```sh
mv /tmp/hard-screen/chunk3 /tmp/hard-screen/chunk3-held
target/release/sat-bench run \
  --solver 'kissat=tools/bin/kissat -q {input}' \
  --solver 'cadical=tools/bin/cadical -q --modelalllits=true {input}' \
  --solver 'satsuma=uv run scripts/hard-transfer.py satsuma {input}' \
  --solver 'sbva=uv run scripts/hard-transfer.py sbva {input}' \
  --instances /tmp/hard-screen/chunk3-held --timeout 120 --jobs 4 \
  --cache-dir /tmp/sat-bench-cache --out runs/hard-transfer-stage1-final.jsonl \
  --tag hard-transfer-stage1-final
```

The four-job run overlapped chunk 2 and, potentially, the director's paired
run; results from different job counts are not headline wall-time comparisons.
The harness's in-process `flock` retained descriptors across iterations and
starved a waiting external process. This tool defect was reported; future
multi-job invocations should use `/usr/bin/flock` explicitly.

## Mechanism: coloring-clique

Satsuma reported two row structures, one row-column structure, and no
generic dejavu generators in each case. Its orbitopal units and propagation
reduced each CNF to one variable and the empty clause. Plain kissat did not
finish any of these at 120 s; this compares the mechanism against the strong
host before attributing the resulting family flip to symmetry. All five UNSAT
results are **unchecked**, not DRAT-verified.

| Hash | Kissat | Variables / clauses before → after | Orbitopal units | Preprocess s | Pipeline s |
|---|---|---|---:|---:|---:|
| `0a4ed112` | timeout | 270 / 6,663 → 1 / 1 | 93 | 0.006 | 0.041 |
| `292bedf6` | timeout | 784 / 14,933 → 1 / 1 | 153 | 0.027 | 0.078 |
| `4408f303` | timeout | 329 / 9,018 → 1 / 1 | 111 | 0.013 | 0.060 |
| `f4064d73` | timeout | 387 / 9,088 → 1 / 1 | 115 | 0.010 | 0.057 |
| `f88afbcd` | timeout | 328 / 7,199 → 1 / 1 | 101 | 0.012 | 0.069 |

The other two Satsuma paired gains were isolated, not family findings:
`9f3ef12b` (cryptography-ascon, SAT verified) took 1.217 s preprocessing;
Satsuma reported 14 dejavu generators, average support 8.29, no row,
row-column or Johnson structures, and four symmetry units (none orbitopal).
`1f49f37f` (tree-decomposition, SAT verified) took 7.884 s preprocessing;
it reported 882 generators, average support 262.54, one row structure, no
row-column or Johnson structures, 157 symmetry units (none orbitopal), zero
`symmetry_binary` and `amo_binary = 3677` in its log. These are the tool's
counters, not a proof that each counter caused the solve.

## Family screen

Counts below include verified SAT and **unchecked** UNSAT claims. The
parenthesized numbers after CaDiCaL, symmetry and SBVA are paired gains/losses
versus plain kissat, not net differences.

| Family | N | Kissat | CaDiCaL (+/−) | Satsuma (+/−) | SBVA (+/−) |
|---|---:|---:|---:|---:|---:|
| cardinality-constraints | 5 | 3 | 2 (+1/−2) | 3 (+0/−0) | 4 (+1/−0) |
| cellular-automata | 5 | 0 | 0 (+0/−0) | 0 (+0/−0) | 0 (+0/−0) |
| circuit-multiplier | 5 | 0 | 1 (+1/−0) | 0 (+0/−0) | 0 (+0/−0) |
| coloring-clique | 5 | 0 | 0 (+0/−0) | 5 (+5/−0) | 0 (+0/−0) |
| cryptography-ascon | 5 | 2 | 1 (+1/−2) | 3 (+1/−0) | 3 (+1/−0) |
| independent-set | 5 | 2 | 3 (+1/−0) | 2 (+0/−0) | 1 (+0/−1) |
| interval-matching | 5 | 0 | 0 (+0/−0) | 0 (+0/−0) | 0 (+0/−0) |
| multiplier-equivalence-checking | 5 | 0 | 0 (+0/−0) | 0 (+0/−0) | 0 (+0/−0) |
| perfect-matching | 5 | 0 | 0 (+0/−0) | 0 (+0/−0) | 0 (+0/−0) |
| rooks | 5 | 0 | 0 (+0/−0) | 0 (+0/−0) | 0 (+0/−0) |
| rubikcube | 5 | 0 | 0 (+0/−0) | 0 (+0/−0) | 0 (+0/−0) |
| scheduling | 5 | 2 | 1 (+0/−1) | 2 (+0/−0) | 2 (+0/−0) |
| sgen | 5 | 0 | 0 (+0/−0) | 0 (+0/−0) | 1 (+1/−0) |
| station-repacking | 5 | 0 | 1 (+1/−0) | 0 (+0/−0) | 0 (+0/−0) |
| tournament | 5 | 0 | 0 (+0/−0) | 0 (+0/−0) | 0 (+0/−0) |
| tree-decomposition | 4 | 0 | 1 (+1/−0) | 1 (+1/−0) | 0 (+0/−0) |

Preprocessing table: each entry is `completed; median seconds; summed
variables before→after / summed clauses before→after`. Sizes are summed only
over successful preprocessings, not extrapolated to timeouts.

| Family | Satsuma | SBVA |
|---|---|---|
| cardinality-constraints | 5; 0.01; 7072→7072 / 20750→18989 | 5; 0.01; 7072→7072 / 20750→20750 |
| cellular-automata | 5; 0.24; 380951→380951 / 2229251→2191403 | 5; 1.13; 380951→380951 / 2229251→2229251 |
| circuit-multiplier | 5; 0.02; 5589→5589 / 105202→105135 | 5; 0.21; 5589→6090 / 105202→102565 |
| coloring-clique | 5; 0.01; 2098→5 / 46901→5 | 5; 0.03; 2098→2939 / 46901→18941 |
| cryptography-ascon | 5; 1.29; 730180→730180 / 1714115→1703625 | 5; 0.67; 730180→730254 / 1714115→1713884 |
| independent-set | 5; 0.11; 88675→88675 / 2726542→2665676 | 5; 3.19; 88675→128972 / 2726542→761256 |
| interval-matching | 5; 0.43; 12876→12876 / 302926→409518 | 5; 0.32; 12876→19451 / 302926→36320 |
| multiplier-equivalence-checking | 5; 0.01; 14538→14538 / 47457→47457 | 5; 0.01; 14538→14538 / 47457→47457 |
| perfect-matching | 5; 0.00; 1822→1822 / 3382→5990 | 5; 0.00; 1822→2010 / 3382→2309 |
| rooks | 5; 0.50; 830963→830963 / 3222072→3222072 | 5; 4.84; 830963→847339 / 3222072→2519376 |
| rubikcube | 5; 0.07; 15738→15738 / 320068→262952 | 5; 0.99; 15738→18763 / 320068→237866 |
| scheduling | 5; 0.27; 300574→300574 / 1481968→1426444 | 5; 0.58; 300574→323657 / 1481968→1211977 |
| sgen | 5; 0.00; 569→569 / 1188→1188 | 5; 0.00; 569→579 / 1188→1178 |
| station-repacking | 5; 20.55; 157488→157488 / 4051261→4054277 | 5; 8.71; 157488→344119 / 4051261→1180948 |
| tournament | 5; 29.57; 29920→29920 / 2468054→2467663 | 5; 18.22; 29920→29920 / 2468054→2468054 |
| tree-decomposition | 4; 7.42; 293026→293026 / 1942303→992027 | 4; 1.57; 293026→293026 / 1942303→1173008 |

Across 79 instances, the manifest lists 29 SAT and 50 UNSAT. PAR-2 uses 240 s
for timeout, and is exploratory given parallelism and the mixed job counts.

| Arm | SAT solved / 29 | UNSAT unchecked / 50 | Total / 79 | SAT PAR-2 s | UNSAT PAR-2 s | Total PAR-2 s |
|---|---:|---:|---:|---:|---:|---:|
| kissat | 3 | 6 | 9 | 224.91 | 222.30 | 223.26 |
| CaDiCaL | 8 | 2 | 10 | 187.45 | 234.07 | 216.96 |
| Satsuma + kissat | 5 | 11 | 16 | 206.02 | 195.52 | 199.38 |
| SBVA + kissat | 5 | 6 | 11 | 202.36 | 221.92 | 214.74 |

There were 316 records: 21 independently verified SAT answers, 25 unchecked
UNSAT claims, and 270 timeouts. **No invalid SAT models, incorrect verdicts,
or other nonstandard verdicts were observed.** The raw run files are
`runs/hard-transfer-stage1-{0,1,2}.jsonl` and
`runs/hard-transfer-stage1-final.jsonl` (gitignored). Preprocessor telemetry
and logs are in `runs/hard-transfer-preprocessing.jsonl` (gitignored); two
additional records there are the earlier `hard-probe.cnf` interface probes.

## Decision and limits

The sole prespecified ≥3 paired-gain family is **coloring-clique** for
Satsuma + kissat (5 gains, zero losses). No SBVA or CaDiCaL family has three
paired gains. Continue by independently checking Satsuma's SR proofs for
these five examples, then study proof-producing orbitopal fixing and its
incremental restrictions before contemplating a solver implementation.
Neither this exploratory result nor an unchecked UNSAT claim establishes a
sound native inference rule. A second seed, longer-budget confirmation, and
appropriate fresh development instances remain unmeasured. This is a
kissat-60-second-timeout-selected cohort, not an unbiased competition sample.
