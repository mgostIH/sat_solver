# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""Work per second by order variant, from one `sat-bench run` over several variant directories.

    uv run scripts/spectral/speed.py runs/spectral-speed-big.jsonl --base scr2611 [--solver NAME]
        [--against SOLVER]

The run holds every instance once per variant directory, `<variant>/<hash>.cnf` or
`<panel>-<variant>/<hash>.cnf` (the harness records the resolved path, so a panel directory
of symbolic links shows up as the variant directory itself), all with the same limit.
Different orders search differently, so this is not the cost of identical work: it is how
fast the solver gets through its work in each order. Per instance and variant: work ticks,
propagations and conflicts per wall second, whichever the records hold; against the base
variant the geometric mean of the per-instance ratios with a 95% interval and the number of
pairs that have the count, and how many instances are faster than in the base variant by
the first rate available.

A run enters if it lasts `--min-seconds` or more and ends with an answer or at a limit of
the solver's own (a conflict, tick or time limit: verdict `unknown`, or exit code 0 without
a status line, which is how CaDiCaL stops). Harness timeouts are left out; any other
verdict is an error.

`--solver NAME` selects one solver of a run that holds several. `--against SOLVER` compares
two solvers on the same files instead of two variants: per variant, the rate ratio of
`--solver` to SOLVER, on files with the same sha256 in both.
"""

import argparse
import json
import math
import sys
from collections import defaultdict
from pathlib import Path

RATES = ("work ticks", "propagations", "conflicts")
ANSWERS = {"sat_verified", "unsat_unchecked", "unsat_proof_verified", "unknown"}


def mean_ratio(values):
    if len(values) < 2:
        return "n/a"
    logs = [math.log(v) for v in values]
    mean = sum(logs) / len(logs)
    deviation = math.sqrt(sum((x - mean) ** 2 for x in logs) / (len(logs) - 1))
    half = 1.96 * deviation / math.sqrt(len(logs))
    return f"{math.exp(mean):.3f} ({math.exp(mean - half):.3f} to {math.exp(mean + half):.3f})"


def load(path, solver, min_seconds):
    """instance -> variant -> (rates per second, None where the record lacks the count; file sha256)."""
    rates = defaultdict(dict)
    solvers = set()
    for line in open(path):
        record = json.loads(line)
        solvers.add(record["solver"]["name"])
        if solver and record["solver"]["name"] != solver:
            continue
        seconds = record["wall_seconds"]
        if seconds < min_seconds or record["verdict"] == "timeout":
            continue
        own_limit = record["verdict"] == "inconsistent" and record["exit_code"] == 0 and record["claimed_status"] is None
        if record["verdict"] not in ANSWERS and not own_limit:
            sys.exit(f"{path}: {record['solver']['name']} ended {record['verdict']} on {record['instance']['path']}")
        stats = record.get("solver_stats") or {}
        counts = (record.get("work_ticks"), stats.get("propagations"), stats.get("conflicts"))
        file = Path(record["instance"]["path"])
        variant, name = file.parent.name.split("-")[-1], file.name.split(".")[0]
        if variant in rates[name]:
            sys.exit(f"{path}: several records for {name} in {variant}; select one solver with --solver {sorted(solvers)}")
        per_second = tuple(count / seconds if count else None for count in counts)
        rates[name][variant] = per_second, record["instance"]["sha256"]
    return rates


def table(title, rows):
    """`rows`: label -> list of (rates, base rates) pairs."""
    print(f"\n| {title} | " + " | ".join(f"{name} per second, ratio (95%), pairs" for name in RATES) + " | Faster |")
    print("|---|" + "---|" * len(RATES) + "---|")
    for label, pairs in rows.items():
        cells, first = [], None
        for index in range(len(RATES)):
            ratios = [a[index] / b[index] for a, b in pairs if a[index] and b[index]]
            cells.append(f"{mean_ratio(ratios)}, {len(ratios)}")
            if first is None and ratios:
                first = ratios
        faster = f"{sum(1 for value in first if value > 1)} of {len(first)}" if first else "n/a"
        print(f"| {label} | " + " | ".join(cells) + f" | {faster} |")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("run")
    parser.add_argument("--base", help="variant the others are compared with")
    parser.add_argument("--solver")
    parser.add_argument("--against", help="second solver: compare the two per variant")
    parser.add_argument("--min-seconds", type=float, default=1.0, help="ignore runs shorter than this")
    args = parser.parse_args()

    rates = load(args.run, args.solver, args.min_seconds)
    variants = sorted({variant for row in rates.values() for variant in row})
    print(f"{len(rates)} instances; variants {variants}; solver {args.solver or 'the only one'}")
    if args.against:
        other = load(args.run, args.against, args.min_seconds)
        rows = {}
        for variant in variants:
            names = [name for name in rates if variant in rates[name] and variant in other.get(name, {})]
            for name in names:
                if rates[name][variant][1] != other[name][variant][1]:
                    sys.exit(f"{name} in {variant}: the two solvers ran different files")
            rows[variant] = [(rates[name][variant][0], other[name][variant][0]) for name in names]
        table(f"{args.solver} against {args.against}, variant", rows)
        return
    if not args.base:
        sys.exit("--base or --against is required")
    rows = {}
    for variant in variants:
        if variant != args.base:
            pairs = [row for row in rates.values() if variant in row and args.base in row]
            rows[variant] = [(row[variant][0], row[args.base][0]) for row in pairs]
    table(f"Variant, against {args.base}", rows)


if __name__ == "__main__":
    main()
