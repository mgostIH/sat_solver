# 2026-11-22: why we are 13–49× slower than kissat on some dev instances

## Question

On the 8 dev instances with the worst time ratio to kissat ([baseline](2026-11-22-gbd-dev-baseline.md)), is the gap caused by:

- more search (conflicts),
- more cost per conflict,
- reasoning kissat has and we lack,
- or a weaker core CDCL engine?

## Method

- `ours` is main at `1a767ae` (C1). It ran with stats, a 150 s limit, and 4 jobs concurrently.
- Kissat 4.0.4 ran with `-s` (all statistics) under 15 feature ablations, 16 jobs concurrently, 60 s limit. `plain` turns off all of the following at once: simplify, vivify, shrink, congruence, sweep, factor, backbone, substitute, probe, eliminate, preprocess, lucky and warmup.
- Raw data:
  - [`2026-11-22-gap-diagnosis-ours.tsv`](2026-11-22-gap-diagnosis-ours.tsv): conflicts, seconds, propagations, learnt literals;
  - [`2026-11-22-gap-diagnosis-kissat-ablation.tsv`](2026-11-22-gap-diagnosis-kissat-ablation.tsv).
- Every number is a single run under concurrent load. Single runs on SAT instances are chaotic: one kissat toggle took ce4345 from 36k to 5.6k conflicts. Only the UNSAT rows and large effects are evidence.

## Results

In the ablation column, each factor is how many more conflicts kissat needs with that one feature switched off.

Correction (same day): kissat 4.0.4 has no failed-literal probing. Its `--probe` switch gates a probing phase (`src/probe.c`) that runs congruence closure, equivalent-literal substitution, the binary-clause backbone, vivification and SAT sweeping. "probe ×N" therefore measures that bundle. Our failed-literal probing and binary-graph substitution did not reduce conflicts on ad9eb9 or 65138a ([probe/ELS note](2026-11-22-probe-els.md)), so the ad9eb9 gap points to sweeping and congruence closure (sweep alone ×12).

| Instance (family, result) | Time ÷ kissat | Conflicts ÷ kissat | Time per conflict ÷ kissat | Ours ÷ plain kissat (conflicts / time) | Largest kissat ablation effects |
|---|---:|---:|---:|---|---|
| ad9eb9 (termination analysis, UNSAT) | 49× | 21.8× | 2.3× | 1.2× / 1.4× | probe ×15, sweep ×12, simplify ×14 |
| 65138a (test configuration, UNSAT) | 34× | 7.1× | 4.7× | 2.7× / 3.1× | minimize ≥7× (timeout), probe ×4.9, shrink ×3.9, factor ×3.0 |
| 02066c (planning, UNSAT) | 30× | 10.8× | 2.8× | 8.0× / 15× | simplify ×2.6, probe ×1.8, minimize ×1.7 |
| ce4345 (multiplier, SAT) | 25× | 4.2× | 5.9× | 0.5× / 1.3× | simplify ×3.7; plain ×8.4 |
| 2d0c04 (hgen, SAT) | 24× | 10.9× | 2.2× | 3.2× / 5.0× | noisy |
| cb2e8b (clique, UNSAT, 180 vars) | 20× | 2.4× | 8.2× | 3.3× / 8.0× | minimize, probe, factor: each ≥5× (timeouts) |
| eddd68 (Hamiltonian, SAT) | 17× | 6.1× | 2.8× | 4.5× / 9.8× | noisy |
| a38aff (random CSP, SAT) | 13× | 4.0× | 3.2× | 5.9× / 10.7× | noisy |

- **Not propagation speed.** We propagate 3.5–19M literals/s; kissat 3.4–29M/s.
- **Learnt clauses are long.** Ours average 26–70 literals; on the 180-variable clique instance, 58. Perf puts 92% of our time on that instance in `propagate`, with only 19 propagations per conflict: the learnt-clause database is long-clause heavy.
- **Target phases are expensive on one instance.** On ce4345, the first 60k conflicts took 13.5 s with the default configuration and 6.5 s with `--target-phases off`. The default does 2.5× more propagations (255M vs 108M).
  - **Correction, 2026-11-22:** This is a single-trajectory effect, not a general stable-mode penalty. The propagation comparison reverses in stable-only mode and with rephasing disabled; other seeds also change the stable-only outcomes. See [target-phase cost follow-up](2026-11-22-target-phase-cost.md).

## Interpretation

1. **Missing simplification explains the biggest ratios.** On ad9eb9, kissat's advantage nearly vanishes without simplification: plain kissat is only 1.4× faster than us. Kissat eliminates 42% of the variables, substitutes 25% as equivalent literals, fixes 16% as units, and finds 17% more equivalences by sweeping. On ce4345 we need fewer conflicts than plain kissat; kissat wins there by elimination and gate (XOR) extraction.
2. **The core engine is weaker too.** Even plain kissat needs 2.7–8× fewer conflicts on 5 of 8 instances, at 1.2–2.4× lower cost per conflict. Kissat's ablations point to learnt-clause quality first: minimization and shrinking. Candidates still to measure: tier-based clause retention, the decision heuristic (VMTF in focused mode), reason-side bumping, and chronological backtracking (kissat without `chrono` needs 1.8× more conflicts on ce4345).
3. **C1's stable mode has a cost problem.** Target phases inflate propagations per conflict on circuit-like instances. Likely causes are long backjumps followed by re-making the same target decisions; this needs measurement.

## Decision

Reprioritised CPU work:

1. learnt-clause shrinking (Fleury & Biere 2020) and tiered retention;
2. the target-phase propagation cost (measure backjump distances; consider chronological backtracking or trail reuse);
3. probing with failed literals, equivalent-literal substitution and backbones;
4. BVE on the subsumption infrastructure;
5. sweeping.

Plain kissat is the yardstick for the core engine, full kissat for inprocessing.
