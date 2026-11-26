# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""Markdown summaries of the signal census (`census.py`) and the phase census (`phases.py`).

    uv run scripts/spectral/summarize.py census FILE.jsonl
    uv run scripts/spectral/summarize.py phases FILE.jsonl...
"""

import json
import statistics
import sys


def median(values):
    values = [v for v in values if v is not None]
    return statistics.median(values) if values else float("nan")


def quartiles(values):
    values = sorted(v for v in values if v is not None)
    if len(values) < 4:
        return "n/a"
    q = statistics.quantiles(values, n=4)
    return f"{q[1]:.3f} ({q[0]:.3f} to {q[2]:.3f})"


def census(path):
    records = [json.loads(line) for line in open(path)]
    done = [r for r in records if "skipped" not in r]
    skipped = [r for r in records if "skipped" in r]
    print(f"{len(done)} instances analysed, {len(skipped)} skipped ", end="")
    print({reason: sum(1 for r in skipped if r["skipped"] == reason) for reason in {r["skipped"] for r in skipped}})
    loose = [r["name"][:8] for r in done if r["max_residual"] > 1e-3]
    print(f"eigen-solves with a residual above 1e-3: {len(loose)} {loose}")
    print(f"eigen seconds for 65 vectors: median {median([r['eigen_seconds'] for r in done]):.1f}, ", end="")
    print(f"max {max(r['eigen_seconds'] for r in done):.0f}")

    print("\nS1: share of variance of log(1 + bumps) explained, median (quartiles) over instances\n")
    print("| Dimension | Eigenvectors | Degree buckets | RCM blocks | Index blocks | Random subspace |")
    print("|---|---|---|---|---|---|")
    for key, side in (("compress", ""), ("compress_analysis_side", ", without reason-side bumps")):
        for rank in ("16", "64"):
            rows = [r[key][rank] for r in done if rank in r.get(key, {})]
            for scope, suffix in (("whole run", "_log"), ("per window", "_log_window_median")):
                names = ("spectral", "degree", "rcm", "index")
                cells = [quartiles([row.get(name + suffix) for row in rows]) for name in names]
                random = median([row["random"] for row in rows])
                print(f"| {rank}, {scope}{side} ({len(rows)}) | " + " | ".join(cells) + f" | {random:.4f} |")
    wins = {"16": 0, "64": 0}
    for rank in wins:
        rows = [r["compress"][rank] for r in done if rank in r["compress"]]
        wins[rank] = sum(1 for row in rows if row["spectral_log"] > max(row["degree_log"], row["rcm_log"]))
        print(f"rank {rank}: eigenvectors beat both degree buckets and RCM blocks on {wins[rank]} of {len(rows)}")

    print("\nS2: share of the next window's bumps on the top variables by score, median over instances\n")
    print("| Top | Recency alone | + one-hop average | + 16 eigenvectors | + 64 eigenvectors | + RCM blocks | Oracle |")
    print("|---|---:|---:|---:|---:|---:|---:|")
    for key, label in (("top1pct", "1%, at least 32"), ("top10pct", "10%")):
        rows = [r["predict"][key] for r in done if "predict" in r and r["predict"][key].get("plain") is not None]
        cells = [median([row["plain"] for row in rows])]
        for name in ("hop", "spectral16", "spectral64", "rcm64"):
            cells.append(median([row["best"].get(name, {}).get("share") for row in rows]))
        cells.append(median([row["oracle"] for row in rows]))
        print(f"| {label} ({len(rows)}) | " + " | ".join(f"{c:.3f}" for c in cells) + " |")
        for name in ("hop", "spectral16", "spectral64", "rcm64"):
            gains = [row["best"][name]["share"] - row["plain"] for row in rows if name in row["best"]]
            print(
                f"  {label} {name}: gain over recency alone, median {median(gains):+.4f}, "
                f"max {max(gains):+.4f}, above +0.01 on {sum(g > 0.01 for g in gains)} of {len(gains)}"
            )

    rows = [r["foresight"] for r in done if r.get("foresight")]
    if rows:
        print("\nS2, why: correlation with the next window's log bump counts, median (quartiles)\n")
        print("| Score | Correlation with next window | Correlation with own score | Partial, given own score |")
        print("|---|---|---|---|")
        print(f"| own recency score ({len(rows)}) | {quartiles([row.get('own') for row in rows])} | 1 | |")
        for name, label in (
            ("hop", "one-hop average"),
            ("spectral16", "16 eigenvectors"),
            ("spectral64", "64 eigenvectors"),
            ("rcm64", "RCM blocks"),
        ):
            cells = [quartiles([row.get(name + suffix) for row in rows]) for suffix in ("", "_with_own", "_given_own")]
            print(f"| {label} | " + " | ".join(cells) + " |")

    print("\nS3: AUC for \"used again as an antecedent\" within classes of equal glue, size and recent use\n")
    print("| Feature (low value scored as useful) | Median (quartiles) | Instances above 0.55 | below 0.45 |")
    print("|---|---|---:|---:|")
    usage = [r["usage"] for r in done if "usage" in r and r["usage"]["resistance16"].get("auc_within")]
    rows = [
        ("spectral dispersion, 1/λ weights", "resistance16", "dispersion"),
        ("spectral dispersion, unweighted", "plain16", "dispersion"),
        ("same norms, random directions", "norms16", "dispersion"),
        ("dispersion beyond blocks, size, glue, degree", "resistance16", "dispersion_residual"),
        ("RCM blocks touched", "resistance16", "blocks"),
        ("mean log degree", "resistance16", "degree"),
        ("size", "resistance16", "size"),
        ("all clauses, deleted counted as unused: spectral dispersion, 1/λ weights", "resistance16_all", "dispersion"),
        ("all clauses: RCM blocks touched", "resistance16_all", "blocks"),
        ("all clauses: size", "resistance16_all", "size"),
    ]
    for label, embedding, feature in rows:
        tests = [u[embedding] for u in usage if u.get(embedding, {}).get("auc_within")]
        values = [t["auc_within"].get(feature) for t in tests]
        values = [v for v in values if v is not None]
        high = sum(v > 0.55 for v in values)
        low = sum(v < 0.45 for v in values)
        print(f"| {label} | {quartiles(values)} | {high} of {len(values)} | {low} |")
    few = [r["name"][:8] for r in done if r.get("usage_modes", 16) < 16]
    print(f"\ninstances without 16 positive modes among the 65 computed (no dispersion test): {len(few)} {few}")
    if not usage:
        return
    matched = median([u["resistance16"]["matched_antecedents"] for u in usage])
    used = median([u["resistance16"]["used_later"] for u in usage])
    lost = [u["resistance16"]["deleted_in_window"] for u in usage]
    repeated = [u["resistance16"]["repeated_hash"] for u in usage]
    print(f"{len(usage)} instances; antecedents matched to their learning record: median {matched:.3f}; ", end="")
    print(f"surviving clauses used again: median {used:.3f}")
    print(f"clauses left out because their hash was learnt more than once: {quartiles(repeated)}, max {max(repeated):.3f}")
    print(f"clauses deleted or rewritten inside the window: {quartiles(lost)}, max {max(lost):.3f}")
    for cohort, key in (("survivors", "resistance16"), ("all clauses", "resistance16_all")):
        overall = [u[key]["auc_overall"] for u in usage if u.get(key, {}).get("auc_overall")]
        for feature in ("glue", "size", "used_recently", "dispersion", "blocks"):
            print(f"  unconditional AUC, {cohort}, {feature}: {quartiles([o.get(feature) for o in overall])}")


def phases(paths):
    records = []
    for path in paths:
        records += [json.loads(line) for line in open(path)]
    print(f"{len(records)} satisfiable instances\n")
    names = ["false", "true", "jw", "top", "lowpass16", "propagate", "family256"]
    print("| Phases | Clauses falsified, median (quartiles) | Agreement with the model | Fewer falsified than `jw` | Closer to the model than `jw` |")
    print("|---|---|---|---:|---:|")
    for name in names:
        rows = [r for r in records if name in r["falsified"]]
        falsified = quartiles([r["falsified"][name] for r in rows])
        agreement = quartiles([r["agreement"][name] for r in rows if r["agreement"]])
        fewer = sum(r["falsified"][name] < r["falsified"]["jw"] for r in rows)
        closer = sum(r["agreement"][name] > r["agreement"]["jw"] for r in rows if r["agreement"])
        print(f"| {name} | {falsified} | {agreement} | {fewer} of {len(rows)} | {closer} |")


if __name__ == "__main__":
    if len(sys.argv) < 3 or sys.argv[1] not in ("census", "phases"):
        sys.exit(__doc__)
    if sys.argv[1] == "census":
        census(sys.argv[2])
    else:
        phases(sys.argv[2:])
