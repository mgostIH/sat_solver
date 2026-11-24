# Bounded Algorithm X for SAT model finding

## Frozen protocol

Test exact-cover search as an optional SAT front end, not an UNSAT rule. Census: all 31 pre-existing external IDs in [the source manifest](cnf-hour-linear-sources.tsv), all 42 linked discovery/transfer originals already frozen for this campaign, the two planted X3C n=81/162 originals, and all 22 public SATLIB QG originals acquired in the walk study as a separately labeled reused public check. No source is chosen on timing or prior mechanism success, no additional held-out data, and no input identity or family is visible to the algorithm. Any UNSAT printed in timed runs is unchecked unchanged-host fallback, not inference by the front end.

Recover full signed ALO rows of width 2–16 only if every pair's explicit original binary AMO clause is present, distinct variables per row; deduplicate equal rows. A choice is a signed literal covering all accepted rows containing it. For every variable appearing in both signs in those rows, add a primary assignment column with the two complementary choices, so both cannot be chosen or omitted. For unate variables, omission means the opposite assignment; variables not represented default false. Initially do not recover secondary AMOs: non-row CNF restrictions are checked explicitly at a candidate leaf, not assumed away. Reject any invalid leaf and keep searching under budget. Independently verify every returned SAT model against the complete original input with `sat-bench`; both parse and leaf check use the same original bytes. An exhausted search, cap or malformed/unsupported input just falls through to the unchanged host. No UNSAT from exact-cover failure. Input cap: regular native DIMACS up to 8 MiB, 250k clauses/200k variables; use fixed 2M deterministic front-end work units and a 100 ms end-to-end stage emergency cutoff, plus a 25k search-node cap. Every inspected pair, scanned incidence/choice, graph mutation and exact-original literal check is charged. All front setup, attempts, candidate verification and cold fallback start consume the same 2 s outer `sat-bench` process cap as direct host. No parallel solver per cell.

Compare unchanged host, front with Knuth minimum live choices and front with first live primary column in input order. Both order arms use the same deterministic exact-cover primitive, same row/choice order, limits and fallback. Report row + pair-AMO original clause coverage, other uncovered clauses, leaf checks/rejects, search nodes/work and front outcomes, paired verified SAT counts/wins and CPU/elapsed. Setup/census time is separate. Use no proof I/O for any arm; fallback UNSAT labels are `unsat_unchecked` (not credited as success). Stop or reject without post-hoc gate tuning if the real-source screen does not show a verified, material benefit. Threshold for continued transfer: at least two distinct real-native parents newly verified at cap or each saving at least 0.10 s end-to-end vs unchanged host (with no real-source SAT loss); min-live must use at least 20% fewer nodes than first-live on at least two successful real-native parents. If both hold, reproduce on those parents and both X3C plants under five fixed signed orders (seeds 8611–8615, `flip=500`), requiring the improvements to recur on a majority of their signed copies. Plant-only wins are positive controls, not transfer. Any invalid returned model stops the lane. No shipping without independent review. Stop by 00:00 CET.

Before execution: signed scrambling uses `flip=1`; the pinned binary accepts only `0` and `1`, and `1` independently randomizes variable polarity. The five seeds are unchanged.
Independent review boundary: the 100 ms stage emergency cutoff is **cooperative**, not a hard I/O timeout. Regular-file reads can block, `EINTR` retries do not poll the clock, and census/exhausted terminal paths do not recheck after the last budget tick. The continuously shared 2 s outer limit is imposed by `sat-bench` on the same process group (with its normal termination grace); there is no claim that the host always receives ≥1.9 s.

## Census and reproduction

Frozen pins: host `b0ddf49250e990e00882bd1b1cf1e08924a92e9e4b3cf01b4c568f8c35d459fa`, `sat-bench` `04c42e3fe7cf237b56d342881a03abe69f0a65b01421776418255ae73a46fefc`, C++ source `c06f8864d7e3e290ac12900c56f7958a9587bd8f9f1cbc79a4cea7b41049231c`, binary `6f1d9d426c34daf736c3b0b7f2a67e0810cf307255a9495e156b2127b6f2ffd2`. GCC 16.2.1 20261029 compile used `g++ -std=c++20 -O3 -DNDEBUG -Wall -Wextra -Wpedantic cover.cpp -o cover` (0.86 s elapsed, 0.80 s user + 0.05 s sys).

Acquire the external files from the [31-row manifest](cnf-hour-linear-sources.md), linked originals from [panel provenance](cnf-hour-panel.md), QG from the [walk study input preparer](cnf-hour-walk-plan.md), and the two X3C plants from the [exact-cover control generator](cnf-hour-mod3-controls.md). Copy unchanged into `inputs/{external,linked,qg,x3c}` under `/dev/shm/cnf-hour/cover`. The 97-row exact-byte list `inputs.sha256` has SHA-256 `40278ddd8aea2471a6c72b05206413f2f193391564780d1643ca1d5bd6700caa`. Plant input SHA-256s are `99e71514c45ea45f8f13e8c3870a452ade36e1aa3e1c9e2e8cb16edcced1d157` (81/74031) and `01bb63b9685c29d90a3a12bfcb17412fcba87ce8dde9889d2e51446072384d39` (162/74032).

```sh
R=/dev/shm/cnf-hour
D=$R/cover
export TMPDIR=$D SAT_QUEUE=$R/queue
mkdir -p "$D"
tar -xJf docs/experiments/cnf-plus-cover-search-data.tar.xz -C "$D" cover.cpp run.sh report.py inputs.sha256
sha256sum -c "$D/inputs.sha256"
g++ -std=c++20 -O3 -DNDEBUG -Wall -Wextra -Wpedantic "$D/cover.cpp" -o "$D/cover"
for f in "$D"/inputs/*/*.cnf; do
    printf 'c input %s\n' "$f"
    "$D/cover" --census "$f"
done > "$D/census.log"
scripts/queue.sh add 1 cnf-plus-cover-primary "$D/run.sh" "$D/primary.jsonl" "$D/inputs"
scripts/queue.sh run
uv run --no-project python "$D/report.py" --census "$D/census.log" \
    --timings "$D/primary.jsonl" --compact "$D/primary.tsv"
```

| Cohort | Census complete / total | With ≥1 recovered row | Fully covered | Median / maximum clause coverage among row cases |
|---|---:|---:|---:|---:|
| External | 30 / 31 | 16 | 0 | 7.26% / 49.40% |
| Linked | 41 / 42 | 20 | 3 | 24.18% / 100.00% |
| Reused public QG | 22 / 22 | 22 | 0 | 40.97% / 58.17% |
| X3C plants | 2 / 2 | 2 | 2 | 100.00% / 100.00% |

Census cost 0.35 s elapsed, 0.28 s user + 0.07 s sys. The external skip and linked work cap are abstentions, not zero-row determinations. Full coverage means every original clause served as an ALO or pairwise AMO obligation of at least one recovered row, not that a model was found. Only a complete original-model check can authorize a front SAT answer.

## Result: no-go on SAT transfer

**Do not retain this driver.** The 291 frozen timing cells gave 46 independently verified SAT models in each arm, with no new/lost model in either front arm. Both branches found the same 46/97 as the unchanged host only because fallback covered their misses. The minimum-live front produced **one** independently verified model itself, on the smallest Numberlink case; first-live produced none. No real parent benefited by the preregistered 100 ms, and the minimum-live node advantage on one successful front parent is below the required two parents. Both planted fully covered cases hit the 2M work cap in both front arms without ever reaching a candidate leaf. No signed *transfer* expansion, budget tuning, secondary AMOs, or production integration was undertaken.

| Cohort | Verified SAT / timeout / unchecked UNSAT (each arm) | Min / first stage hits | Capped SAT seconds host / min / first | Median paired host/min SAT wall ratio |
|---|---:|---:|---:|---:|
| External | 11 / 13 / 7 | 1 / 0 | 44.423 / 44.438 / 44.426 | 0.943× |
| Linked | 24 / 9 / 9 | 0 / 0 | 39.952 / 40.051 / 40.063 | 0.941× |
| Public QG | 10 / 0 / 12 | 0 / 0 | 24.651 / 24.707 / 24.705 | 0.830× |
| X3C plants | 1 / 1 / 0 | 0 / 0 | 2.086 / 2.090 / 2.087 | 0.955× |
| **Total** | **46 / 23 / 28** | **1 / 0** | **111.111 / 111.286 / 111.281** | **0.933×** |

Capped SAT assigns 2 s to each non-verified-SAT row, including unchecked UNSAT; ratios below one mean the front was slower. No timing row had a model check failure, parser warning, crash signal or verdict disagreement. Every arm's only UNSAT timing label is `unsat_unchecked`, never credited as solved.

- **Actual front hit:** `x001.cnf`, `numberlink_5x5_p4`, covered 146/309 original clauses. Minimum-live cut the search to 11,890 nodes vs first-live's capped 25,000; it rejected 8,827 assignments before finding the accepted model. First-live rejected 4,639 and fell back. Host/min/first elapsed was 3.79/4.02/5.05 ms, so even this successful witness search did not beat the native host.
- **Budget disposition:** min hit 1, work-capped 57, exhausted after search 3, no rows 35, unsupported 1; first hit 0, work-capped 55, node-capped 4, exhausted after search 2, no rows 35, unsupported 1. Across all 97 inputs, min/first spent 128.22M/126.86M work units and visited 230,216/494,821 nodes. Fewer nodes did not translate into cheaper end-to-end search: min scans open-column counts, explores a different leaf order, and checked 64,229 candidate leaves against 44,578 for first, rejecting 64,203/44,563. The remaining 25/15 leaf checks were interrupted by budget after counting the attempt. Public QG's lower coverage did not suffice for even one standalone model, and both fully covered plants capped before a leaf; partial-CNF compatibility and branching cost are distinct obstacles.
- **Costs and watchdog limits:** the one-worker benchmark took 182.24 s outer elapsed and 180.05 s user + 1.72 s sys (harness + descendants), excluding the census and build. Sum child wall was 60.522/60.785/60.777 s and sum child CPU was 60.176/60.451/60.444 s for host/min/first. Measured front stages had min/first median 1.94/2.02 ms, maximum 22.70/22.88 ms, zero observed overruns of the cooperative 100 ms cutoff, and spent 331.09/330.76 ms on fallback rows before host launch. These are elapsed observations, not an I/O deadline guarantee. All arms shared the same 2 s outer cap; no stage watchdog was changed after registration.

## Correctness and receipts

Independent review found the signed-variable assignment columns, exact-cover undo, exact-original model gate and host-only UNSAT path sound, subject to the disclosed cooperative cutoff. A separate narrow smoke used a mixed-sign 3-variable exact-one formula and its five signed copies (seeds 8611–8615): both orders returned all 12 SAT witnesses from the front, independently verified. On a weak relaxation with an uncovered unit, both orders rejected the two tentative leaves, exhausted the relaxation, and only the host then returned a verified original model. On the three-variable odd exact-one cycle, both orders exhausted without an UNSAT inference; each forwarded the proof path to the host, and both host proofs were canonically checked. These 16 small cells are correctness checks, not timing or transfer evidence.

Scratch `/dev/shm/cnf-hour/cover`: `cover.cpp`, `run.sh`, `report.py`, `inputs.sha256`, `census.log`, `primary.jsonl`, `primary.tsv`, `primary.summary`, `sanity.sh` and `sanity.jsonl`. SHA-256: census `152e33a12eb0074c02f3e6bf2393ea1e4ad82d09a22862f2554882fe875d1dd2`; raw primary `1224c2ca62b9a9f8ee6c1b325920012ad60da3b23140516a3fea4f85092fb908`; compact primary `b2f6ea3a6368fb8b967e2da2efcf762efc47c5fdf508c1493c7bfaf89d819bad`; narrow smoke `9a7c70f996a578b8405029eabce29bf3a1a85f4f69635acfd7c6f879fd4a6bb0`.

The [tracked cover research archive](cnf-plus-cover-search-data.tar.xz), SHA-256 `a82edef700957d96260a2fdeb13435f434748f8b6b8cf1928a680cdb3982a05d`, retains the exact source, invocation, input hashes, timings and smoke receipts without bulk panel inputs, binaries or proofs.
