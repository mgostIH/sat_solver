# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""How much of the difference between orders is a lottery: stable and unstable instances.

    uv run scripts/spectral/lottery.py --budget 2650000000 --arm orig=runs/a.jsonl[,retry.jsonl] --arm ...

Arms as in `compare.py` (same matching by hash, same rule for "solved at the budget").
Prints how many instances every arm solves, none solves and some solve; for the unstable
ones the share each arm solves; the count a per-instance best pick of the arms would reach;
what k arms at a k-th of the budget each solve together (a sequential portfolio at equal
total work); and, on instances every arm solves, the spread of the work between arms
(standard deviation of the natural log of the ticks per instance, and the same as a factor).
"""

import argparse
import itertools
import math
import statistics

from compare import load


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--arm", action="append", required=True, help="NAME=FILE.jsonl[,FILE...]")
    parser.add_argument("--budget", type=float, required=True)
    args = parser.parse_args()

    arms = {}
    for item in args.arm:
        name, _, path = item.partition("=")
        arms[name] = load(path, "work_ticks", None)
    names = sorted(set.intersection(*(set(records) for records in arms.values())))

    def solved(arm, name, budget=None):
        verdict, cost = arms[arm][name]
        limit = args.budget if budget is None else budget
        return verdict in ("sat_verified", "unsat_unchecked", "unsat_verified") and cost is not None and cost <= limit

    count = {name: sum(solved(arm, name) for arm in arms) for name in names}
    always = [name for name in names if count[name] == len(arms)]
    never = [name for name in names if count[name] == 0]
    unstable = [name for name in names if 0 < count[name] < len(arms)]
    print(f"{len(names)} instances, {len(arms)} arms")
    print(f"solved by every arm {len(always)}, by none {len(never)}, by some {len(unstable)}")
    print(f"best arm per instance would solve {len(always) + len(unstable)}")
    per_arm = [sum(solved(arm, name) for name in names) for arm in arms]
    print(f"single arms solve {min(per_arm)} to {max(per_arm)}, mean {statistics.mean(per_arm):.1f}")
    shares = [count[name] / len(arms) for name in unstable]
    print(f"an unstable instance is solved by a median {statistics.median(shares):.2f} of the arms")

    print("\n| Arm | Solved | Of the unstable instances | Solved by this arm only |")
    print("|---|---:|---:|---:|")
    for arm in arms:
        mine = sum(solved(arm, name) for name in unstable)
        only = sum(1 for name in unstable if count[name] == 1 and solved(arm, name))
        print(f"| {arm} | {len(always) + mine} | {mine} ({mine / len(unstable):.2f}) | {only} |")

    print()
    for parts in (2, 4):
        if parts > len(arms):
            continue
        unions = [
            sum(any(solved(arm, name, args.budget / parts) for arm in combination) for name in names)
            for combination in itertools.combinations(arms, parts)
        ]
        mean = statistics.mean(unions)
        print(f"{parts} arms at 1/{parts} of the budget each solve {mean:.1f} together (range {min(unions)} to {max(unions)})")

    spreads, pairwise = [], []
    for name in always:
        logs = [math.log(arms[arm][name][1]) for arm in arms if arms[arm][name][1] > 0]
        if len(logs) == len(arms):
            spreads.append(statistics.stdev(logs))
            squares = [(a - b) ** 2 for a, b in itertools.combinations(logs, 2)]
            pairwise.append(math.sqrt(statistics.mean(squares)))
    spreads.sort()
    median = statistics.median(spreads)
    upper = spreads[int(0.9 * len(spreads))]
    between = statistics.median(pairwise)
    print(f"\nwork spread between arms on {len(spreads)} always-solved instances with nonzero work:")
    print(f"standard deviation of log ticks across the arms: median {median:.3f} (factor {math.exp(median):.2f}), ")
    print(f"90th percentile {upper:.3f} (factor {math.exp(upper):.2f})")
    print(f"root-mean-square log difference between two arms: median {between:.3f} (factor {math.exp(between):.2f})")
    means = {arm: statistics.mean(math.log(arms[arm][name][1]) for name in always if arms[arm][name][1] > 0) for arm in arms}
    centre = statistics.mean(means.values())
    text = ", ".join(f"{arm} {math.exp(value - centre):.3f}" for arm, value in means.items())
    print(f"geometric-mean work of each arm relative to the mean of the arms: {text}")


if __name__ == "__main__":
    main()
