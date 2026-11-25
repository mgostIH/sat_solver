# CNF transfer: small-gate hashing versus cut sweeping

**Decision from the strong-host screen:** cut sweeping transfers on one hard crafted-CEC parent, not on the panel generally. Keep the next implementation bounded and circuit-specific. Small-gate hashing still explains the known four-input XOR-chain win, but failed the new-coverage criterion. Neither result changes solver defaults.

## Registered comparison

Freeze the [census prototype](2026-11-25-cut-sweep-census.md) (`census.py` SHA-256 `71c05845d1d72a31f3ce23b43f6313f0e97b50bd00197d604a5cf9e11898b233`). Hypothesis: depth-one semantic hashing or bounded truth-table cuts expose equivalences ordinary CDCL inprocessing misses. Start on strong hosts before paying for a Rust pass. Benchmark inputs: every `dev-hard` row from crafted-CEC, miter, hardware-model-checking, software-verification, termination-analysis, bounded-model-checking, or XOR-chain (13 parents; no bounded-model-checking rows). Freeze before timing: 5 polarities-kept renamings, seeds 6731–6735, and three separate `dev-race` controls (`37382b66`, `ddc0720f`, `5ba5f821`). Validate compressed input SHA-256; extract afresh on every renamed copy. No held-out data.

Arms: original CNF prefix unchanged; depth-one semantic hashing (`k=12,N=0`); cuts (`k=6,N=8`, no single-fanout exclusion). Append only units and equivalent-literal binaries, without handing a modified formula to the status/model checker. Reference hosts: Kissat 4.0.4 (`53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c`) and CaDiCaL 3.1.0 (`702e0a9bc33d5cb40df8b4c1c6979b729c33fcd3fdcc67c36258a0921f9fad04`, `--modelalllits=true`). Common 60 s deadline: add measured extraction, relevant pass and CNF rewrite to measured host time before scoring. Solvers were stopped at 60 s, so this scoring did not save the leftover worker time. Preparation had a 45 s combined bound and fell back to unchanged input on failure, charging the work done. 13 workers under the machine queue on Ryzen 9 9950X/Fedora; exploratory timings, not headline single-worker timings. Proof runs separate, one at a time and capped by monitoring rather than `RLIMIT_FSIZE`.

Advance an arm only if a hard parent gains at least 3/5 independently verified answers over **both unchanged reference hosts on the same orders**. For cuts also require that gain over both hashing arms. Read the first two copies only to allocate proof work; finish all five and do not tune the cohort or cuts from those results. No default promotion gate.

## Outcomes

End-to-end cutoff, 65 hard order-cells per host/arm. The **raw UNSAT** columns and PAR-2 are exploratory status bookkeeping, not independently proof-checked totals. All SAT models were verified against the original ordered CNF. Separately checked UNSAT gains are below. PAR-2 charges 120 s for timeouts/late answers; columns split by manifest status.

| Host/arm | SAT checked | UNSAT raw | SAT PAR-2 (s) | UNSAT PAR-2 raw (s) | Combined PAR-2 raw (s) |
|---|---:|---:|---:|---:|---:|
| Kissat unchanged | 7 | 4 | 79.76 | 113.76 | 105.92 |
| Kissat + hash | 6 | 4 | 82.42 | 113.78 | 106.54 |
| Kissat + cuts | 10 | 10 | 60.68 | 100.16 | 91.05 |
| CaDiCaL unchanged | 7 | 4 | 81.62 | 114.41 | 106.84 |
| CaDiCaL + hash | 3 | 4 | 104.65 | 114.64 | 112.34 |
| CaDiCaL + cuts | 7 | 10 | 78.40 | 100.24 | 95.20 |

- **`46241e4c` (crafted-CEC):** 0/5 on all four unchanged/hash host-arms versus 5/5 with cuts on each reference host. CaDiCaL cuts took 22.04, 25.21, 26.12, 27.71 and 31.46 s including the prepass (sorted). All ten reference-host UNSAT answers were independently checked: two separate implication/answer proofs on the first two CaDiCaL orders and composed DRAT checked against the original on the other eight cells. Proof generation/checking had its own budget, not the 60 s ordinary solve cutoff. The one depth-one merge never bought coverage. There were 956–1,020 cut merges, including roughly 600 shown >3 gates deep in their retained cut witnesses. This is gate depth, not the clause-neighborhood BFS depth of SAT sweeping.
- **Other crafted-CEC:** `23286d57` gained per host but never gained over the union of the two unchanged hosts; its aggregate UNSAT outputs in this comparison are `unsat_unchecked`. `dd7ee2bf` went from 3/5 to 5/5 per host (checked SAT) but only gained one order over their unchanged union. These are not independent instances of the registered coverage criterion.
- **No stable transfer elsewhere.** `1b14628a` gave one verified SAT order from the same hash and cut CNF; `5ff92b9f` lost an order across both cut hosts. The three hard XOR-chain parents each yielded about one merge, unlike the known control. `6a3e3d3a` yielded >7,600 hash merges without a 60 s answer. Counting merges alone is not a useful routing criterion. All remaining raw UNSAT statuses outside separately listed proof checks are `unsat_unchecked`.

## Mechanism and proof cost

At a one-conflict horizon on the first renamed copy, Kissat with `--sweepcomplete=true` found 4/10/56 equivalences on `23286d57`/`46241e4c`/`dd7ee2bf`; Rust `--sweep --conflicts 1` found 0/0/0 despite extracting 6,887/10,167/30,874 AND gates. The frozen cuts found 938/992/3,243 merges. On `46241e4c` the witnesses reached 9–10 gates deep and ≤6 distinct leaves. Applying all cut equivalences after root propagation leaves ≈97% as many distinct clauses; this is not just large syntactic compression. It is also not proof that every merge matters.

**Use local witnesses for verification.** For each used cut, retain its selected child cuts and the raw leaves dropped when reducing support. Under an assignment to its cut leaves, child definitions force the immediate gate values; case-split the dropped leaves where needed. Emit the derived cut definition and then the equality by RUP cubes and resolution. On `46241e4c` order 6731 this reproduced the exact 992 merges; the independently checked disjunction-of-violations proof took 1.91 CPU s total and 8.42 MB, versus 4.21 CPU s and 15.78 MB for re-solving that challenge with Kissat. Composition on order 6734 produced an independently checked 72,589,309-byte DRAT file from the **original** formula (`/tmp/sat-cut-transfer.k323E5/cut-composed/6734/46241e4c98a8e31c6ee35d5223edc576/cadical/combined.drat`, sha256 `f3ba6804c1117ef98d5dd909aa55f94d45cd3346210a6cbef8f0a27e7da1ee8c`). Associativity, output complement, aliasing and constant degenerate examples also checked; exact enumerated models confirmed the expected relations.

On hashing control `37382b66` order 6731, all 6,410 hash merges were implication-checked and the answer checked. The global challenge alone used 68.94 CPU s and 91.71 MB. Composing local four-input truth-table case splits with the amended solver proof checked against the original in ≤1.84 CPU s including preparation, production and checking (24.46 MB). The unchanged host's proof cost 18.07 CPU s alone. This is a proof-path improvement on the named control, not hard-panel transfer for hashing. The cut control `ddc0720f` also had both baseline and cut proof-checked on order 6731.

## Follow-ups: narrowed implementation target

| Rust host on the same 5 renamings | Unchanged | + hash | + cuts | Cut time incl. prep (s) |
|---|---:|---:|---:|---:|
| `46241e4c`, UNSAT | 0 | 0 | 3 independently checked | 38.13–42.73 |
| `23286d57`, UNSAT | 0 | 0 | 5 independently checked | 17.13–28.30 |
| `dd7ee2bf`, SAT | 2 | 2 | 5 independently checked | 23.55–58.06 |

All eight won UNSAT cells have a composed DRAT proof independently checked against the original CNF, not merely the augmented input. `dd7ee2bf` is 5/5 across all three cut hosts but not a repeating coverage gain over the best of the unchanged reference hosts. In the Rust control `37382b66`, hashing brought 814k–1.02M conflicts to zero on all orders (0.58–0.62 s with prep versus 26.5–31.5 s); these are Rust `unsat_unchecked` work readings, with separate checked end-to-end evidence on the unchanged/amended Kissat order above. The termination-analysis control stayed flat and the cut miter control gained, as hypothesized.

**Narrow width is enough to begin.** Reuse the same DAG and vary only cut width. At widths 3, 4 and 5 both reference hosts returned an UNSAT result within budget on every order of `46241e4c`. Width 3 produces 736–739 merges; the first three CaDiCaL answers were independently DRAT-checked against the original, accepting the preregistered narrow target. The other width-ablation UNSAT cells remain `unsat_unchecked`. CaDiCaL median end-to-end wall time for `k=3/4/5/6`: 35.57/32.76/21.93/26.12 s. Width 5 may save search here, but that is a one-parent exploratory result, not a global setting. Width 3 made the binary proof prefix ~0.8 MB rather than ~4.9 MB on the first three orders.

**Equal merge count is not equal search.** A three-gate-depth cap and a seeded subset of unrestricted cuts each added exactly 447 binary equivalences and no units per order of `46241e4c`. Shallow gave 0/5 in Kissat and 3/5 in CaDiCaL (all three checked). The spread-out subset gave 5/5 in each solver, at 35–51 s including preparation; one answer and implication certificate per order were independently checked, the remaining duplicate host verdicts are `unsat_unchecked`. The selected sets overlapped by 167–185 pairs. This controls output volume and supports retaining some deep witnesses; it does not identify which individual cuts matter. Keep the implementation target **narrow support, not shallow cones**. The screen took 108 s wall / 1,038 worker CPU s, followed by 600 s elapsed independently checking eight answers; this late lane's receipts are in `late-cut/` of the [additional archive](2026-11-25-unorthodox-cnf-data.tar.xz).

**Cheap extraction does not rescue the largest input.** On `354c2088` the old complete-clause rescan had not finished root propagation at a separate 22 s diagnostic cap. An occurrence-indexed unit queue finished the step in 2.23 s, yielding 82,525 units; 5,000 seeded tiny formulas agreed with the old residual or hit a root conflict in both. The registered five-copy retry then extracted 62,267–62,518 hash merges per order and still had 30/30 timeouts across both hosts and all arms. Save the indexing approach for subsequent standalone prepasses, not as a reason to port large generalized cuts.

On the first large order, accounting for exact substitution leaves 553,800 of 693,261 distinct residual clauses (79.9%) and gains no root units. Even size reduction, not just the merge count, is insufficient evidence for predicted search coverage.

Next: prototype proof-carrying, opt-in AIG cuts before the first variable elimination, initially with at most three leaves and a fixed effort budget; gate on recognized structure and charge no-hit cost. A later engine change needs differential tests, original-CNF DRAT, and a wider untouched development cohort. No native port or default change from this evidence alone.

Follow-up timings: Rust screen 5.0 min elapsed / 2,634 worker CPU s; width screen and prep 95.1 s / 987 worker CPU s; indexed rescue and prep 192 s / 1,850 worker CPU s. Separate top-level proof CPU totals, excluding toy probes: the five composed Kissat checks used 8.5 s prefix + 152.8 s producer + 147.2 s checker; the eight Rust checks 11.3 + 224.0 + 78.1 s; the three `k=3` checks 1.6 + 121.4 + 25.6 s. Parse, proof generation and verification have different cost profiles and should not be charged twice. Do not rerun a whole-formula implication SAT solve when a local certificate suffices.

## Cost and reproducibility

Primary: 80 preparations (about 472 worker CPU s plus 3 s renaming), 480 solver runs (21,824 worker CPU s), about 34 min queued execution on this machine. RAM: primary preprocessing peak worker RSS 979,460 KiB; 1.5 GiB address-space ceiling per prep worker, 2 GiB per search worker; one active proof at a time. All 480 raw outcomes were timeout, verified SAT, or `unsat_unchecked`, not solver crashes or rejected models. Five prep cap hits, all the largest input `354c2088`. 96 solver runs had byte-identical inputs to another arm of the same host/order and used 5,693 CPU s (26.1%); **zero raw status flips** among those pairs. Next screen should run once per `(input bytes, host executable, command)` and score preprocessing charges separately, reserving genuine timing twins for wall gates.

Scratch: `/tmp/sat-cut-transfer.k323E5`, `protocol.md` frozen before input extraction, `manifest.tsv` sha256 `33e944f4740048f8bc914ba72b7d765ef943b7ea94f314ca55fa8a6ea89a8116`. Repository checkout `f39614f507cc81a9ede5836e84442e17018816ce`; Rust reference binaries reused from census commit `390a459`. Exact command sequence from the repository root:

```sh
d=/tmp/sat-cut-transfer.k323E5
for s in 6731 6732 6733 6734 6735; do
  scripts/queue.sh add 2 cut-transfer-$s bash "$d/source/copy.sh" "$d" "$s"
done
scripts/queue.sh run
uv run --no-project python "$d/source/summarize.py"
uv run --no-project python "$d/source/dedup_cost.py"
uv run --no-project python "$d/source/compose_cut.py" 6734 46241e4c98a8e31c6ee35d5223edc576 cadical
```

Raw primary runs: `cases/673[1-5]/screen.jsonl`; prepass receipts: `cases/673[1-5]/prep/{*.json,*.info}`. `primary-summary.tsv`, `primary-obligations.tsv`, `primary-dedup.txt`, `control-proofs.jsonl`, `interim-proofs.jsonl`, `third-composed.jsonl`, `fourth-composed.jsonl`, `fifth-composed.jsonl`, `depth.jsonl`, and `root-counters/` record the claims above.

Follow-up commands use `source/ours.sh` (one queue job per seed), `source/run-widths.sh`, and `indexed/source/run.sh`; `source/followups.py` scores retained logs. Registered details in `ours-protocol.md`, `width-protocol.md`, `indexed-protocol.md`, `local-proof-protocol.md`, and `cut-proof-protocol.md`. Further raw paths: `followup-summary.tsv`, `cases/673[1-5]/ours.jsonl`, `width-screen.jsonl`, `indexed/screen.jsonl`, `kissat-composed.jsonl`, `rust-composed.jsonl`, `width-k3-composed.jsonl`.

[Compact source and receipts](2026-11-25-cut-transfer-data.tar.xz), SHA-256 `f1cca518931e61b838beaedd13925a8244361eb106e60b996a5ae6088dd8d53f`. The archive omits solver binaries, CNFs, proof streams and the prior census source; restore the latter from the pinned source above as `source/census.py` and `indexed/source/census.py` and apply `source/local-census.patch` to a separate copy for the hash-proof tracer. `source/summarize.py` and `source/followups.py` can score the archived receipts without regenerating CNFs or rerunning solvers.
