# Family conflict-gap mechanisms — 2026-11-24

## Plan

Hypothesis: one or more reference techniques explain the conflict gaps reported on renamed copy 1 of three selected development instances. Baseline: pinned `8c7d812` solver binaries and kissat 4.0.4. Measure five variable-renamed copies (seeds 1–5), two million conflicts per run. A gap is robust only when ours requires at least twice the reference's conflicts on four of five copies. On robust instances, ablate one reference feature at a time on copies 1–3, then, absent a decisive single feature, pairs among the five most impactful switches. A feature is decisive only if every ablated run requires at least as many conflicts as ours on that copy. Compare any decisive feature's counters and implementation against ours, including an intervention proposal. Record negative results and unresolved cases. SAT models must be checked; UNSAT without checked proof is labeled `unsat_unchecked`. One solver process at a time, no shared machine lock; conflicts rather than timing are the metric. Total budget: 2.5 hours.

## Setup

Worktree `FamilyGap` is based on `3f07b0bf1293c96c318ae1a6cbff58b41995e169`; the measured Rust binaries are the pinned `8c7d812` build. Hardware: Ryzen 9 9950X, Linux 7.3.4-300.fc45.x86_64. Runs were sequential, unlocked, one solver process at a time; other workers could be active. No wall-time comparison is claimed. Premise runs started at 11:21 and reference model checking finished at 11:23.

| Binary | SHA-256 |
|---|---|
| `/tmp/review-bins/sat-solver-8c7d812` | `fef59ed5ef82526feadd9b80af33dc040d3fa7b56eebb016a0109ae4d9a15272` |
| `/tmp/review-bins/sat-scramble-8c7d812` | `1d99c9a30385e326af2dd15660b7eb6dbe6ecca3b0b29c2732267e364075452c` |
| `/tmp/review-bins/sat-bench-8c7d812` | `6b2f0c3579d766c2add4d37c4533dd3fd8283ee890dadefdceb77846bd2d3e67` |
| `/home/dennis/Desktop/Coding/sat_solver/tools/bin/kissat` 4.0.4 | `53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c` |

The IDs and compressed-file SHA-256 cache keys are from `benchmarks/sets/dev-race.tsv`; the `.cache/sat-bench/<key>.cnf` files are decompressed inputs, not files whose contents necessarily hash to the key.

| ID | Family | Cache key |
|---|---|---|
| `4c89e8704c4970eaa101e160cc0710dc` | fpga-routing | `5f3e976e475d2f6a1c6ba88323ea043988077c43e1b68f36709261a2eae2ee68` |
| `f4215829cd6dd9c735cf07f2c6355b04` | random-graph-xorsat | `157436708809defb3d8cb2e2c777371ddc94ec2086acb5bdecd5dc4daba951d5` |
| `9962b2bcc448d1dd5be737b32620a2b8` | parity-games | `2404e069a2c84903438f617a157b6d20ddb9ae167fb828993c590d4ad209a7e0` |

From the worktree, each copy was generated and our solver run as follows (`ID` is the first eight characters, `SHA` the table's cache key, and `N=1..5`):

```sh
/tmp/review-bins/sat-scramble-8c7d812 ".cache/sat-bench/$SHA.cnf" seed=$N > "/tmp/FamilyGap/$ID-$N.cnf"
/tmp/review-bins/sat-solver-8c7d812 -n --conflicts 2000000 "/tmp/FamilyGap/$ID-$N.cnf" \
  > "/tmp/FamilyGap/$ID-$N.ours.out" 2> "/tmp/FamilyGap/$ID-$N.ours.err"
```

For reference runs, `sat-bench` invokes the following capture wrapper, which tees the actual solver output and preserves kissat's exit code:

```sh
#!/usr/bin/env bash
out=$1
shift
/home/dennis/Desktop/Coding/sat_solver/tools/bin/kissat -s --conflicts=2000000 "$@" | tee "$out"
exit "${PIPESTATUS[0]}"
```

The wrapper was `/tmp/FamilyGap/kissat-capture.sh`, SHA-256 `86ddeed550ff8bfe4b97d9e5e06dbac4689dbbf1629a0c78af4f7762cc4ae2d2`. For each copy:

```sh
F="/tmp/FamilyGap/$ID-$N.cnf"
O="/tmp/FamilyGap/$ID-$N.kissat.out"
/tmp/review-bins/sat-bench-8c7d812 run \
  --solver "kissat=/tmp/FamilyGap/kissat-capture.sh $O {input}" \
  --instances "$F" --timeout 3600 --out /tmp/FamilyGap/checked.jsonl --tag baseline
```

The reference command actually executed is `kissat -s --conflicts=2000000 FILE`; the harness independently checks its SAT model against that copy. [Checked JSONL](2026-11-24-FamilyGap-checked.jsonl) contains the per-copy SHA-256 and all 15 `sat_verified` verdicts. Our CLI checks its own SAT model, even with `-n`; all 15 runs exited 10 and reported SAT. There were no UNSAT claims, conflict-limit hits, or harness timeouts. Counts below are from `c conflicts` in our stdout and `c conflicts:` in kissat's stdout. Full outputs and generated copies are under `/tmp/FamilyGap/`.

An initial attempt to invoke `tools/bin/kissat` relative to this worktree failed because that path is not populated there; those failed invocations are not data. The model-checked runs above use the absolute main-checkout binary.

## Five-copy premise

Each cell is `ours / kissat` conflicts; bold means ours is at least twice kissat, the prespecified criterion.

| Instance | Seed 1 | Seed 2 | Seed 3 | Seed 4 | Seed 5 | ≥2× copies |
|---|---:|---:|---:|---:|---:|---:|
| fpga-routing `4c89e870` | **184,137 / 28,434** | 25,107 / 61,010 | 58,695 / 122,090 | 57,198 / 42,968 | 64,862 / 62,530 | 1/5 |
| random-graph-xorsat `f4215829` | **252,889 / 101,996** | 124,303 / 535,450 | 169,732 / 299,849 | 408,699 / 266,299 | 353,908 / 262,133 | 1/5 |
| parity-games `9962b2bc` | **33,060 / 15,655** | 82,923 / 187,119 | **89,995 / 18,289** | 33,084 / 19,508 | 185,731 / 411,733 | 2/5 |

## Decision and limits

Drop all three under the fixed four-of-five rule. The original copy-1 observations reproduce, but neither the fpga-routing nor the xorsat gap reaches 2× on any other copy; parity-games does so on only one other copy. These are instance-and-seed results, not a claim about every instance of these families, equal runtime, or a measure of average family performance.

No instance qualifies for the conditional ablation stage. Accordingly there is no switch or switch-pair table, no identified mechanism, no counter/code comparison, and no justified confirming intervention in ours. This is a negative premise result, not evidence that the solvers have no important implementation differences. The 2.5-hour budget was an upper bound; continuing reference ablations on these dropped instances would violate the specified selection rule. No solver code was changed.
