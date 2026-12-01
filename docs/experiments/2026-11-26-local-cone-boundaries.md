# Can short clauses from local circuit cones remove global SAT search?

**Decision: no general prepass.** Zero of the five non-control parents met the repeatability threshold even with discovery free. One *previously known* crafted-CEC parent did benefit on three fresh orders in all three solvers, including Rust with production cuts enabled. Keep that as evidence of a narrow mechanism, not as evidence that cone splitting helped at large. No solver code or defaults changed.

## What was tested

Hypothesis: two overlapping circuit cones with a shared frontier can yield a few short boundary clauses that remove large amounts of global search. Unlike the [balanced graph-cut experiment](2026-11-25-separator-pilot.md), regions can be small, overlap, and need not disconnect the formula. The experiment tested **signed signal equivalences (pairs of binary clauses)** from recovered AND2 cones; it did not supply source module contracts or look for conditional/ternary relations. This is a variation on [simulation-guided equivalence sweeping](../../papers/notes/2025-liu-simulation-sweeping.md), not a new proof rule.

The frozen protocol, manifest, source and logs are in the [receipt archive](2026-11-26-local-cone-boundaries-data.tar.xz), SHA-256 `7304225797eba70e64fa1ac97cbfbc07d436fc4a23c6d14b187c2c2d59843dd1`. Checkout `205400c`; solver/checker binaries pinned by full hashes in `study.py` and `diagnose.py`. Development files only, selected by source/family and historical difficulty, not a random sample. Seven competition CNFs, three polarity-preserving variable and clause shuffles (`41451`, `41627`, `42071`, one independent draw of order per seed), and no held-out cases. `6s105` and `6s186` are distinct benchmark files, not counted as independent families. Both crafted CEC cases are from the Klieber lineage.

Nominate matches with 512 sampled bits per signal. Prove both mismatch directions using at most 192 joint cone expansions and a 48-conflict/100 ms per trial plain Kissat on a strict subset of the original clauses plus previously proved equalities. Cap mining at 4,096 nominations or 8 s. Guard regional proof lines by the negation of the mismatch assumptions. Delete newly added intermediates, leaving only the proved boundary clauses. Verify all of those against a canonicalized original-CNF-plus-selectors challenge with independent forward RUP-only `drat-trim -U`. The selectors encode that at least one proposed clause is false. Hints were mined once and carried to the other orders by a common bijection; independently checked again on each. Neither an unproved fit to a simulation signature nor a regional timeout authorizes a clause.

Kissat 4.0.4 and CaDiCaL 3.1.0 ran unmodified, with text proofs and CaDiCaL full models, at 12 s per host/arm on a Ryzen 9 9950X, up to 13 locked workers, `glibc.malloc.hugetlb=2` on both arms. Baseline and amended inputs per reference/order were run consecutively, alternating starts, then checked. All original SAT models checked. All 30 actual reference UNSAT answers independently checked against the exact original, including composed DRAT for amended runs. No wrong answers or inconclusive checks. Checker separate at 45 s; 256 MiB producer proof cap. The stage-1 score deliberately gives amendment extraction and proof checking for free, and asks if there is anything worth making cheap. A qualifying non-control parent needs two of three orders with a new checked answer over **both** unmodified references or at least 5× producer-wall gain over the faster reference (baseline ≥0.5 s). Two qualifying GBD families required to charge the pipeline on fresh cases. No change to that rule after viewing outcomes.

## Exposure and effect are different

Best reference at each order. `Checked` counts decisions before the 12 s producer limit with the corresponding model or proof accepted; bounds from a 12 s timeout are not exact timings.

| Parent / source | Acyclic AND2 gates | Nominated pairs (tried if capped) | Published binaries | Checked, base → preload | Main observation |
|---|---:|---:|---:|---:|---|
| `567964f0` / `ablmulub16x4o` | 2,867 | 50 | 5 | 0/3 → 0/3 | High gate coverage, few paired consequences |
| `6a3e3d3a` / `6s105_Iter35` | 15,838 | 16 | 0 | 0/3 → 0/3 | No consequence; unchanged arms reused |
| `07b78590` / `6s186_Iter20` | 1,847 | 7 | 8 | 0/3 → 0/3 | Region can prove something, not enough to decide |
| `8fa68e4a` / HWMCC'10 timeframe expansion | 110,282 | 16,847 (4,096) | 1,008 | 3/3 → 3/3 | Best, CaDiCaL: 2.09–2.35 s base vs 2.06–2.56 s preload |
| `46241e4c` / Klieber equivalence, known control | 10,170 | 1,320 | 2,158 | 0/3 → 3/3 | Both references gain on every order; best producer per order 6.67–7.22 s |
| `ddc0720f` / `6s167-opt`, known control | 4,507 | 1,035 | 1,190 | 3/3 → 3/3 | CaDiCaL 0.45 s baseline to 0.20–0.23 s with hints, before mining |
| `54b342b7` / Klieber SAT CEC | 30,871 | 4,120 (4,096) | 6,358 | 1/3 → 2/3 | One new checked order at 11.30 s; on the common order 6.18 → 9.02 s |

Over all 21 order-cells, Kissat goes from 1 checked SAT + 6 checked UNSAT to 2 + 9; CaDiCaL from 0 + 6 to 1 + 9. Producer PAR-2 (SAT / UNSAT / combined, seconds; timeout penalty 24 s) runs `18.060 / 16.737 / 16.926` → `14.772 / 14.140 / 14.230` in Kissat, and `24.000 / 16.450 / 17.529` → `19.951 / 13.811 / 14.689` in CaDiCaL. Those pooled reductions are descriptive on this selected set with free hints; the known positive accounts for most of the UNSAT benefit. There is no new repeatable strong-host win at the registered threshold. The large miter remains a negative for this *particular bounded nomination*, not every possible equivalence; only 4,096 of its 16,847 candidate pairs were tried. A local satisfying assignment can also be an artifact of the cone frontier, not a global counterexample.

## One-parent Rust diagnosis

After the stop decision, tested the already certified `46241e4c` clauses against the current pinned Rust build with default `auto` cuts on the exact same orders. Two 12 s proof-producing arms, one process at a time. The default timed out 3/3; the amended default proved 3/3 in **7.27–7.46 s producer + 0.99–1.09 s independent DRAT**, checked against the original. At a separate one-conflict horizon, both arms ran one root cut pass with 10,167 detected AND gates. Merge attempts dropped from 733–737 to 92–94 with the preload. The result is consistent with overlap and additional useful information beyond today's narrow cuts; it does not identify which equality caused the gain.

For the first order, actual hint extraction, mining, collective validation and input staging cost 2.48 s, including 2.14 s mining and 0.19 s checking. Adding those independently measured phases to the verified run yields about **10.93 s** for Rust and **13.12 s** for CaDiCaL, including final checking. These are sums of separately measured phases, **not measured integrated runs**. Kissat's candidate production on that order was quicker than CaDiCaL's (7.22 vs 9.52 s), but checking took 6.52 vs 1.11 s: producer speed alone is the wrong metric when a certificate must be delivered. No mining replay on fresh orders, no in-engine implementation, and no charged speedup claim. A baseline timeout at 12 s also does not establish a 5× speedup.

## Work and next decision

| Step | Elapsed | Accounted CPU |
|---|---:|---:|
| Pinning and input preparation | 3.78 s | 3.73 s |
| Three registered queue jobs | 88.36 s incl. submission | 656.24 s reference producers; 42.68 s final proof-check processes; 22.19 s regional solvers, miner Python and collective checks |
| One-parent Rust diagnosis, including one-conflict counters | 61.93 s | 61.73 s total process tree |

There were 78 actual reference producer runs rather than 84; the six no-output amendments reused their byte-identical per-reference baseline. The matched base runs for those six cost 71.71 CPU s. The 44 timeout runs still dominated reference CPU (526.11 of 656.24 s, 80%), but this was about **0.15 core-hours of timeouts** and resolved the declared investment decision. No threshold fishing, repeat extraction per order, large pool or engine port. Verification smoke exercised a regional refutation needing an intermediate, rejection of an invalid prefix on a weakened premise, signed test-cone equivalences, original-model validation and composed DRAT for both references.

**Next high-upside test:** supply an actual carry/column or module contract from an original multiplier/verification design, rather than refine a binary-equivalence count. The multiplier here has 2,867 recognized gates but only five published clauses; the large timeframe miter has 1,008 certified binaries without removing substantial search. Start by proving the contract against the original design/encoding and giving it to a strong host at zero discovery cost. Compare against an existing specialized checker, e.g. [AMulet's polynomial multiplier verification](https://pmc.ncbi.nlm.nih.gov/articles/PMC7984577/) where the original AIG and specification are available. Stop if it does not remove substantial checked work, or if the specialized checker already wins without our contribution. If it earns implementation, charge extraction, solving and certificate verification on independent designs. For routine solver speed, keep same-search optimization as a separate track; neither evidence nor success criteria should be borrowed from this circuit screen.

## Reproduce or rescore

From checkout root, unpack the receipt archive into a private tmpfs directory `d`. Raw records: `mine-*.jsonl`, `judge-*.jsonl`, `diagnose-*.jsonl`; original input/proof digests: `manifest.json`, per-order `hints.json` and `*check.txt` receipts. Bulk DIMACS and final proof streams omitted. `score.py` only reads records. `study.py prepare` revalidates the pinned executable and source digests and materializes the data. Use Python 3.15.2 via `uv`, as measured here:

```sh
uv run --no-project python "$d/score.py" 41451 41627 42071
uv run --no-project python "$d/study.py" prepare
uv run --no-project python "$d/study.py" smoke
for seed in 41451 41627 42071; do
  scripts/queue.sh add 2 "boundary-cones-$seed" bash -ec '
    ulimit -c 0
    export GLIBC_TUNABLES=glibc.malloc.hugetlb=2
    uv run --no-project python "$1/study.py" mine "$2" --jobs 13
    uv run --no-project python "$1/study.py" judge "$2" --jobs 13
  ' boundary-cones "$d" "$seed"
done
scripts/queue.sh run
(ulimit -c 0; GLIBC_TUNABLES=glibc.malloc.hugetlb=2 \
  uv run --no-project python "$d/diagnose.py" 41451 41627 42071)
```
