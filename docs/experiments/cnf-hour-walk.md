# Bounded YalSAT before native CDCL

**Decision: keep this as an opt-in research runner, not a default.** The frozen serial primary met the SAT-speed gate for public uniform random `uf250`: 48/48 verified models, 5.21× smaller summed capped SAT time versus the unchanged host, no new or lost models. No non-random cohort met the gate, including homogeneous instances accepted by the router. Faster model finding was a random-SAT specialty in this primary sample, not general CDCL acceleration.

[Preregistration, source pins, and run commands](cnf-hour-walk-plan.md). The four arms were unchanged Rust host, the same host minus lucky and walk, Kissat defaults, and single-thread YalSAT followed on miss by unchanged host. The frozen gate reads the native CNF (no label/filename routing) and accepts only ≤256 KiB regular files with homogeneous clause width 3–6. YalSAT receives explicit seeds 0–2, 250k flips, 5M mems and a 100 ms safety cutoff. Its `CURRENT BEST` output is not a SAT witness. The wrapper accepts only a model checked clause-by-clause on the original CNF and never emits UNSAT itself; each SAT result on every arm then passed `sat-bench`'s independent model check. All timing arms omitted proof I/O: `unsat_unchecked` is not evidence for UNSAT. SATLIB original logical clauses were preserved; SATLIB `%` postambles alone were removed where present and the run had zero relaxed-parse warnings. Source archives are pinned by SHA-256 in the preparer.

## Primary results

76 CNFs × 3 seeds × 4 arms = 912 rows, one worker with rotated arm order, 2 s each. Shared AMD Ryzen 9 9950X machine, no CPU affinity; this measures exact executables under that schedule, not an isolated microbenchmark. The process-level wall timing charges front process startup, shape scan, verification, miss, and host fallback; benchmark-side independent SAT verification belongs to harness elapsed time. “Capped SAT” sums measured seconds on verified SAT and exactly 2 s on all other rows. “Paired median” is the median host/front wall ratio on both-SAT pairs, not the ratio of separate medians.

| Cohort | Matched blocks | Verified SAT H / H− / K / F | F stage hit / work miss / skip | Capped SAT s H → F | H/F capped | H/F paired median |
|---|---:|---:|---:|---:|---:|---:|
| SATLIB `uf250-1065` | 48 | 48 / 48 / 47 / 48 | 44 / 4 / 0 | 7.239 → 1.390 | **5.209×** | **3.380×** |
| SATLIB `uuf250-1065` | 48 | 0 / 0 / 0 / 0 | 0 / 48 / 0 | 96.000 → 96.000 | 1.000× | — |
| SATLIB `flat200-479` | 36 | 36 / 36 / 36 / 36 | 0 / 0 / 36 | 0.391 → 0.910 | 0.430× | 0.423× |
| SATLIB quasigroups | 66 | 30 / 30 / 30 / 30 | 0 / 0 / 66 | 73.919 → 74.329 | 0.994× | 0.572× |
| Ramsey 4-clique edge coloring | 15 | 12 / 12 / 12 / 12 | 11 / 4 / 0 | 6.065 → 6.289 | 0.964× | 0.226× |
| Van der Waerden 5-term AP coloring | 15 | 12 / 12 / 11 / 12 | 2 / 13 / 0 | 9.630 → 9.875 | 0.975× | 0.451× |
| **Total** | **228** | **138 / 138 / 136 / 138** | **57 / 69 / 102** | **193.244 → 188.793** | **1.024×** | **0.552×** |

- **Random SAT gain survives the built-ins control.** UF250 capped totals: host 7.239 s, no-lucky/no-walk 17.566 s, Kissat 11.055 s, front 1.390 s. Verified-SAT medians were 68.72 ms, 105.32 ms, 33.21 ms, and 20.93 ms respectively. Summed host/front times were 2.605/0.584, 2.446/0.409, and 2.188/0.396 s for seeds 0, 1, and 2. Of 44 stage hits, 36 beat the paired host; 0/4 stage misses did. The ablation isolates the built-ins jointly, not lucky from walk.
- **A stage hit is not an end-to-end win.** On the 11 Ramsey hits, summed host/front wall was 0.058/0.259 s; front was slower on all 11. On two van der Waerden hits it was 0.029/0.052 s, also slower on both. On all 102 shape skips, no stage was run; the wrapper still charges interpreter startup and the shape check. Flat-coloring medians were 10.71/25.32 ms and QG 18.05/31.49 ms. The two homogeneous demonstration families are small mathematical cases, not representative industrial samples.
- **Failures charged, not silently dropped.** All 69 attempted stage misses hit the deterministic mem cap (minor overshoot at a flip boundary), not the 100 ms ceiling. Work-miss median 11.72 ms / 125,093 flips / 5,000,027 mems; hit median 1.86 ms / 6,664 flips. UUF250 had 48/48 attempts and no stage model; front added 1.172 s observed wall to the same unchecked/time-out outcome counts. There were no invalid models, stage errors, stage rejections, or solver crashes. Front and host each returned 77 `unsat_unchecked` and 13 timeouts; H− had 72 and 18; K had 68 and 24. No UNSAT cell is credited as solved.

| Primary cost, seconds | Host | No lucky/walk | Kissat | Front |
|---|---:|---:|---:|---:|
| Sum child wall | 106.667 | 117.205 | 123.650 | 103.870 |
| Sum child user + sys | 106.112 | 116.606 | 122.987 | 103.305 |

Outer elapsed 451.53 s, harness + descendants 446.11 s user + 4.20 s sys; front stage subprocess through validation totaled 0.904 s before adding wrapper/scan/fallback charges. Worker cost is not elapsed speedup for the whole four-arm experiment.

## Blinded linked panel

The peer-supplied discovery originals were frozen separately from this lane and run with the same arms, cap, seeds and wrapper, without consulting status, timings, or the source map. These are 25 native CNFs from linked repository [`b295c5ebddbc691788fdc356c44f7175599c6e0a`](https://github.com/lukehutch/SAT-benchmarks/tree/b295c5ebddbc691788fdc356c44f7175599c6e0a), not the campaign's separate final transfer split. The raw receipt has exact original decompressed CNF SHAs.

| Arm | SAT verified / timeout / UNSAT unchecked | SAT median | Capped SAT s | Child wall s | Child user+sys s |
|---|---:|---:|---:|---:|---:|
| Host | 48 / 15 / 12 | 35.60 ms | 60.389 | 38.596 | 38.390 |
| No lucky/walk | 48 / 15 / 12 | 35.12 ms | 59.616 | 37.942 | 37.733 |
| Kissat | 48 / 15 / 12 | 29.43 ms | 58.064 | 35.998 | 35.783 |
| Front | 48 / 15 / 12 | 40.05 ms | 60.906 | 39.366 | 39.152 |

There were no new/lost models, no invalid answers, and no parse warnings. Front had 63 skips, six work misses and six verified stage hits. Those six hits were only a small effect: 0.122/0.116 s summed host/front, front faster in three of six. The 42 both-SAT skips took 6.267/6.790 s; across all both-SAT pairs the median host/front ratio was 0.726×. The host recorded nonzero walk flips in 27 blocks and a lucky success in six; both counters were zero in the joint ablation. The front's 85.35 ms measured stage work does not include wrapper startup or the shape check. One-worker elapsed 152.00 s, harness + descendants 149.84 s user + 1.71 s sys.

## Setup, signals, and fallback proof smoke

The combined YalSAT clone, checkout, configure, build and identity/help check took 2.06 s tool elapsed (compile not separately timed). Download/identity steps took 3.69 s for the UF archive plus SATLIB index and 15.56 s for the three remaining archives plus checks. From the initial setup clock to the primary run was about 3m48s, including preregistration and implementation. Primary input prep plus surrounding identity/log operations accounted for about 0.27 s beyond the 451.53 s benchmark. The 1,212 timing rows totaled 603.53 s outer benchmark time and 601.86 s harness-plus-descendant user+sys, excluding acquisition, code setup and the proof smoke.

In the frozen timing code, YalSAT was spawned in the benchmark-owned process group and Python's `subprocess.run` owned the stage timeout and reap. The host `exec` preserves the group. `sat-bench` sends outer SIGTERM to that group at 2 s and SIGKILL after a 200 ms grace if needed. Across the two timing panels, 39 Kissat timeouts exited by SIGTERM; 89 Rust-family timeout rows exited cooperatively with code 0 after the harness marked timeout. No SIGKILL or crash signal was recorded, and no stage reached the 100 ms safety cutoff; this did not exercise the forced-kill branch.

The separate proof smoke used one strict 3-variable/8-clause CNF containing all eight polarity choices of the same three literals (input SHA-256 `a2f85326956ed24023d756dc4b0c205657cec886e8cf405083437b2b820cb719`). Seed 0 direct host and proof-enabled front both exited 20. Front recorded stage code 1 (work miss: 199,999 flips, 5,000,002 mems), so only unchanged host produced its proof. `sat-bench run --proof-check` independently canonicalized that same original CNF and checked each generated binary DRAT stream using pinned drat-trim (SHA-256 `b85e025e00784cce12619c02c003191ec0586c782fca9c302e2fe50fb9cd2ac4`). Both checks found `s VERIFIED`, exit 0, yielding `unsat_proof_verified`. This tests proof forwarding across a stage miss, not equivalence of proof bytes or proof status of any timing row.

Linked receipt SHA-256: `linked.jsonl` `757d59e753612c16cc9d92ab671ffaafe188fcfcfa3a48605a999f9ab64d5113`; `linked.tsv` `cb7093f07c7b16824bf96e8d3bd9eae59bdd3cda5a9e989cb9ab3b3d5ca31804`; compact `proof-smoke-compact.jsonl` `608621b13e73b7ae1c6971ba73888e5d24840a6fcf7e84cf0d02ef52a42d91cf`. All three are in the [tracked walk receipt archive](cnf-hour-walk-data.tar.xz).

## Reviewed runner versus frozen timing code

The timings above remain the original measurements; do not identify them with the hardened wrapper. The exact frozen timing source is retained as `frozen-wrapper.txt` in the [tracked walk receipt archive](cnf-hour-walk-data.tar.xz), SHA-256 `7a550ec0707837895de313f706efd5012bd5839dc34f78acefecc5ad5959fc1b`. It is historical evidence, not the recommended runner. The reviewed wrapper SHA-256 is `50929d0566f4bbf3242042094d8e3d5337022dec92c5685a235163f1d3bcca10`.

The reviewed front sends the exact scanned native CNF bytes to YalSAT on stdin, keeping input paths away from its compressed-input dispatch. It preserves filesystem path traversal for host input and proof output, declines nonregular inputs without opening an existing FIFO, and rejects ambiguous DIMACS spellings and contradictory or malformed witnesses. Direct SIGINT/SIGTERM during spawn is retained until the child handle exists; cancellation and stage timeout kill/reap the child before exiting or falling back respectively, without changing process group. The runner checks the four executable pins; the report rejects budget/command/digest drift and requires one original input hash across all repeats. Both frozen reports regenerate unchanged with those checks enabled.

A separate front-only replay on all 303 original path/hash/seed blocks found **zero drift** in stage selection/result, flips and recorded mems, checked verdict or exit/signal. On completed runs, host decisions/conflicts/work ticks were also identical; search counters from 28 wall timeouts were excluded. The replay took 142.04 s outer elapsed and 141.67 s harness + descendants CPU and is equivalence evidence, not a timing replacement. Archived members `primary-reviewed-replay.jsonl` and `linked-reviewed-replay.jsonl` have SHA-256 `27ab8bb51b8c9e2b1123912a3b750498aef9322c55b6c6235e45d37c91ec0b54` and `296dda9c693b0c80112b65a9f73a1c57b57ec9650a633dc8ed4f9e21be71ce5a`; `reviewed-replay-summary.txt` summarizes the paired check.

Narrow checks on the reviewed source passed: the pin-checked four-arm runner yielded 12/12 verified SAT rows on a public-formula smoke; an altered executable pin, mixed wall cap, mixed arm command and cross-repeat input hash were rejected. A direct relative `link/../case.cnf` path selected the correct formula instead of the lexical decoy, and the host proof was written via the same filesystem traversal; `sat-bench check-proof` verified the exact original, with proof SHA-256 `e53d9cf73b9c647315b714d0c3198d09da7fc503569c111770cccc85a2e92754`. Parser checks rejected conflicting statuses, model records after the terminator, noncanonical CNF integers, and declined an unopened FIFO. No solver was deliberately crashed.

## Reproducibility receipts

- `scripts/cnf-hour-walk.py`: model-checked front and default-host `exec` fallback; optional positional proof is passed untouched to the host.
- `scripts/cnf-hour-walk-{inputs.py,run.sh,report.py}`: deterministic public inputs, four-arm runner on arbitrary native cohorts, paired validation and compact receipts.
- The [tracked walk receipt archive](cnf-hour-walk-data.tar.xz) retains raw primary/linked harness JSONL, compact per-row TSV, `inputs.tsv` source-member and original/normalized digests, the proof smoke receipt, and the complete reviewed replay receipts. The report script above recreates the paired summaries from the archived JSONL.
- SHA-256 `inputs.tsv` `ea731106f530b9e87ef3a0aab34b18a61f153fba2c8d0f27e4f9e6008bd9cd28`; `primary.jsonl` `aa5e3f96438514771ec9dbcbd0e86309691296b5dca234049bb02f11572d396b`; `primary.tsv` `08884da27d9b4aa397cd70dcd2dab8f1b196cee9ab88b7f83f0827039cee69c2`.
- SHA-256 harness `04c42e3fe7cf237b56d342881a03abe69f0a65b01421776418255ae73a46fefc`; front script `7a550ec0707837895de313f706efd5012bd5839dc34f78acefecc5ad5959fc1b`; front interpreter Python 3.15.2 `6f933b660b600b922b7b77ea16a34f1dc336fbd567f728f13a7d7be07c418390`; remaining executable pins in the plan.
