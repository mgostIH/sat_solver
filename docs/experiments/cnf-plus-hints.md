# Native dense count/Hall hints for original DIMACS

## Freeze and protocol (before new detection timings)

**Question.** How often does bounded native Count/Hall recover original-clause structure that the existing Python explicit-clause stage misses? Export the library's existing certificate text as **untrusted hints only**. No CDCL, solver UNSAT verdict, DRAT, or timing against host search in this acquisition lane. A separate proof-producing consumer must re-establish signed original-clause facts and verify a resulting proof independently.

**Native pin.** Use the checked dense-solver 0.0.4 release and archive provenance in [the dense reference study](cnf-hour-dense.md). Configure `scripts/cnf-hour-dense-route.c` with the unchanged existing one-line header, regular input/8 MiB, 100,000 declared variables, 250,000 clauses and 50,000 Hall UP clause-visit cut. `--hint INPUT` asks `ds_reason_count_certified` first, then `ds_reason_hall` at the same bound as the route; `--scan` and exec retain their prior detector-only counting call and existing semantics. Use one unlocked process serially; if multiple workers are needed, queue under the global machine lock with at most 13. `--hint` emits only official `c certificate clause ONE_BASED_ID`, `c certificate group SIGNED_LITERALS 0`, optional `c certificate refuted SIGNED_LITERALS 0`; on miss only `s UNKNOWN`. Both are exit zero on successful output; not SAT competition status codes for hits. Preserve raw DIMACS sign and source clause order.

**Frozen selection.** Include every row of the registered wide `matched-{1008,1009}.jsonl` with route dispatch 1 or 2 and no published Python structural proof (`hall-mode=0` or missing). The seven rows are order 1008 `246afd75cb97a21144f368c00252a656`, `988603bd72158a0c8491d29b7c62c04e`, `af1e84bc2ab44d87d1c4c0cbf9e601c5`, `b09585f2346c207e9e14a3daf0de46cf`; order 1009 `246afd75cb97a21144f368c00252a656`, `988603bd72158a0c8491d29b7c62c04e`, `b09585f2346c207e9e14a3daf0de46cf`. Verify exact bytes against the paired timings. This is selection on detector/backend status, not an independent coverage estimate. Also include all 17 native `.cnf.xz` files listed by the pinned linked [`dense-solver-synthetic-php/cnf-orig`](https://github.com/lukehutch/SAT-benchmarks/tree/b295c5ebddbc691788fdc356c44f7175599c6e0a/dense-solver-synthetic-php/cnf-orig) tree, with archive size and Git blob checks before unpacking. Use `sat-scramble flip=1` on original `php31x30-sequential` at seeds 4531–4535 and `php9x8-bitwise` at seeds 4541–4545, irrespective of whether either parent fires. Separate the copies from the original sizes/encodings, and never collapse all encodings into independent problem families.

**Verification and stop.** Upstream's separately implemented checker must accept a returned hint against that exact original/copy before saying its mathematical hint is checked; this still does not produce DRAT. Compare the frozen wide Python `--modular --scan` on the target panel only (diagnostic, not a prove pass). Record both scan and hint time, hints/groups/refuted counts and signed populations. Include tiny SAT/malformed/extent misses and deliberately invalid hint clause-index/group fixtures. If cheap, collect a detector-only `--hint` census on the exact 275 eligible wide parents at order 1008, no CDCL; check every returned hint. Per-process guards: 2 s native hint/diagnostic scan, 10 s custom checker. No additional proof inference or solver race in this lane. Stop on the fixed panel/census or the deadline; missing/bad/timed-out outputs stay explicit.

## Results: native structure missed by explicit-clause recovery

| Frozen group | Inputs | Native hints checked against original CNF | Explicit scan missed among checked hints |
|---|---:|---:|---:|
| Selected wide referrals (four parent IDs) | 7 | 7 | 7 |
| Linked PHP originals (all published native encodings) | 17 | 15 | 11 |
| Signed 9×8 bitwise, 4541–4545 | 5 | 5 | 5 |
| Signed 31×30 sequential, 4531–4535 | 5 | 0 | — |
| Synthetic safety inputs | 4 | 1 | 1 |
| One-order wide census, 1008 | 275 | 7 | 4 |

Every emitted hint was accepted by the independent official custom
checker on that exact CNF. There were no native hint or check
timeouts/errors. A checked custom hint is neither a DRAT result nor a
newly solved benchmark. The selected wide rows intentionally overlap
the census, and orders/encodings must not be counted as new lineages.

The selected wide cases comprise three register-allocation parents
(`246afd75`, `af1e84bc`, `b09585f2`) and one parity-games parent
(`988603bd`). The former had 14–17 original demand clauses and 11–14
groups, with no explicitly refuted literals. The latter had one
original demand, no groups, and three individually refuted literals
in both orders. These four parents are the native-only census hits
(4/275, 1.45%); three more parents had native hints and already
produced explicit witnesses (two mutilated chessboards and one
FPGA-routing case). The other 268 rows abstained. The pinned Python
scan only ran on native hits in the census, so this does not measure
the false-negative rate of the native detector.

The linked originals missed by the explicit scan were the
31×30 and 65×64 sequential encodings, and 9×8 bitwise, cardinality
network, `kmtotalizer`, ladder, `mtotalizer`, sequential-renamed,
sequential, sorting network and totalizer. The four explicit
witnesses were the three pairwise sizes plus the 9×8 functional
pairwise form. Both balanced 8×8 linked forms returned `UNKNOWN`
in the native hint lane. All five new signed bitwise copies had
30–39 positive and 33–42 negative **actual grouped choices** and
checked successfully. Conversely, the five large sequential sign
copies produced no rows under the original bound although the
unflipped parent checked. No probe-budget or recognizer changes
were made to replace those misses.

| Group | Native hint wall (min–max ms) | Custom checker wall (min–max ms on hits) | Frozen Python scan wall (min–max ms on sampled cells) |
|---|---:|---:|---:|
| Selected wide rows | 0.736–2.076 | 12.143–27.670 | 18.631–45.615 |
| Linked originals | 0.372–4.720 | 12.217–760.379 | 19.426–345.542 |
| Signed copies | 0.388–3.276 | 12.733–13.699 | 19.841–33.337 |
| Census | 0.266–59.382 | 12.283–22.346 | 19.282–43.280 |

These are exploratory process wall times under the 13-worker queue,
not solver or end-to-end certificate-comparison timings. Builds
took 0.11 s for the first hint-only pin and 0.05 s for the bridge.
Panel elapsed was 1.10 s, fixture-only elapsed 0.08 s. Census elapsed
was 0.25 s (2.01 s user + 0.40 s system); summed native hint worker
wall was 1.698 s, independent custom-checker wall 0.116 s, and
explicit scans on the seven hit cases 0.201 s. None ran CDCL.

The first panel execution retained all 34 real/signed rows, then
stopped on a **test comparator** mismatch, not a bad hint: an older
historical wide binary gave dispatch 0 rather than 7 on the
100,001-variable fixture, because it predates the current header
preflight. All 34 real/signed dispatch outputs matched that old
binary. The four fixtures were completed serially using the
hint-only pin with the same reviewed header preflight as comparator;
all four dispatch outputs matched. No real/signed timing row was
rerun. Header overflow (7), malformed input (5), and the tiny SAT
case (0) each produced exactly `s UNKNOWN`.

## Optional native-to-converter transport

`--bridge ABS_UV ABS_CONVERTER ABS_HOST ABS_INPUT ABS_PROOF` is
separate from the old exec form. It reserves the same path hygiene
and budgets, then exports a genuine bounded library hint into an
anonymous stream (Linux `memfd_create`, elsewhere POSIX `tmpfile`),
flushes/rewinds it, duplicates it to stdin and replaces the router
with `uv run --no-project CONVERTER --hint - --host HOST INPUT PROOF`.
The hint must fit a conservative 8 MiB serialization bound before
writing. No named Linux staging file, child process, or pipe carries
the data. If there is no usable hint or staging fails, exec the
unchanged host on the original input and fresh proof destination.
The existing `--scan` and old `--modular` exec form still use the
same non-certifying detector dispatch. The bridge never turns a
dense result into a trusted UNSAT; the separate converter must
validate the original facts and supply its proof.

Transport safety checks used the actual converter against fixed
fixtures, not timed deployment cases. On the tiny `refuted` fixture
the native output is `c certificate clause 1` and
`c certificate refuted 1 2 0`. The bridge got `hint-hit=1` and
produced original-CNF DRAT independently verified by `sat-bench`;
the same check passed with inherited stdin closed. The tiny SAT
case bypassed the converter (dispatch 0) and `sat-bench` verified
the unchanged host's model. The legacy exec form also verified an
ordinary 9×8 pairwise proof and the SAT fallback. Stale regular,
dangling, input-alias and exact input-path proof destinations exited
2 without changing their source/old files.

Invalid group, missing terminator, zero clause ID and cross-input
refuted-literal hints all forced independently verified SAT
fallback on `sat-fallback.cnf` (`hint-hit=0`). In isolation, changing
only the true demand index of the `refuted` hint to 0 or 6 (five
original clauses) made the official checker reject that index and
the actual converter return `UNKNOWN` without publishing proof.
These guards test that a syntactically plausible native hint cannot
assert original support from the wrong input or signed clauses.

## Input and binary custody

The [exact source and hint manifest](cnf-plus-hints-sources.tsv)
contains all 38 CNF/hint SHA-256 pairs, archive sizes and hashes,
and per-file dispositions. It is identical to
`/dev/shm/cnf-hour/hints/manifest.tsv` (SHA-256
`c5d69e1b4461e4afaf6afcd589042b61cf00a4d6061f5770faa8b520ca44bfe8`).
[Compact receipts](cnf-plus-hints-receipts.tsv) preserve all 313
panel/census rows. Scratch `panel.jsonl`, `fixtures.jsonl`,
`census.jsonl`, and `transport*.jsonl` retain full downstream checks;
`transport-converter.sha256` pins the actual consumer files.
Successful pairs have adjacent `.cnf` and `.hint` files under
`/dev/shm/cnf-hour/hints/{wide,linked,signed,fixtures}`. Census hit
sidecars are in `census-positive`, with exact renamed input path and
digest in the raw census record. Miss sidecars contain only UNKNOWN.

| Frozen artifact | SHA-256 |
|---|---|
| `hints/bin/route-bridge` | `c2d87ac8477a74fc5daf7ee26914e8a85996528f153d2671113d4143a9ee7547` |
| `hints/bin/cnf-hour-dense-route-bridge.c` | `c91be35a7247fbb23917e0651cff2d801436a1e0863cbe106c144ef6ab8ced50` |
| Earlier `hints/bin/route-hint` | `4396c9f0044c1287395d9f3094a9fd141ea4bc8ce97714fdffb367d6aadf6be4` |
| Earlier `hints/bin/cnf-hour-dense-route.c` | `dde88d0206a27b1262e00f32e51d03cf73dbc93e0fab93f09da158a07a1ea6e5` |
| Official `build/libdense-solver.a` | `a4207504d95b7e095cb137ddfb7c9bb788fa6c6bd318c506a2c21fd1d7bd9ffc` |
| Official `tests/check_certificate.py` | `d6bcb3afc8553dd7391b0a27b5a19d0475452a344095df92589cc9c58c1322de` |
| `sat-scramble` | `1d99c9a30385e326af2dd15660b7eb6dbe6ecca3b0b29c2732267e364075452c` |

Representative reproduction from the study checkout, using GCC 16.2.1
and the native 0.0.4 release already built as in the dense study:

```bash
H=/dev/shm/cnf-hour/hints
D=/dev/shm/cnf-hour/dense/dense-solver-v0.0.4
B=/dev/shm/cnf-hour/bin
export TMPDIR="$H/tmp"
# Use the archived/scratch source hash from the table, not a moving source.
gcc -O3 -std=c11 -Wall -Wextra -Werror -I"$D/include" \
    "$H/bin/cnf-hour-dense-route-bridge.c" "$D/build/libdense-solver.a" \
    -o "$H/bin/route-bridge-rebuilt"
cnf="$H/linked/php9x8-bitwise.cnf"
timeout 2 "$H/bin/route-bridge" --hint "$cnf" > "$H/reproduced.hint"
cmp "$H/reproduced.hint" "${cnf%.cnf}.hint"
timeout 10 uv run python -I "$D/tests/check_certificate.py" "$cnf" < "$H/reproduced.hint"
```

For the full input set download the linked URLs in the manifest and
check compressed size, `git hash-object`, compressed SHA-256 and
decoded SHA-256. Copy wide bytes only from matching case/order/hash
rows of [the matched wide experiment](cnf-hour-wide.md). Reproduce
the signed rows from `$H` using pinned `sat-scramble linked/NAME.cnf
seed=N flip=1`; the relative source path is included in its
comment. The no-CDCL census/replay driver is `$H/acquire.py`, and
the published receipt is sufficient to audit each recorded
disposition without rerunning.

**Decision:** the checked native hint recovers information absent from
explicit pairwise clause recognition on the named encodings and four
development parents. Keep native hints and any transport opt-in.
This lane establishes extraction and validation, not that a clausal
proof is affordable on every extracted case or a general deployment
improvement.
