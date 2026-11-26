# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""Compares arms of an order or phase experiment at one deterministic work budget.

    uv run scripts/spectral/compare.py --budget 2650000000 --base scr2611 \
        --arm orig=runs/a.jsonl --arm scr2611=runs/b.jsonl ... [--manifest SET.tsv ...]
        [--solver ARM=NAME ...] [--only FILE] [--cost work_ticks|wall_seconds]

Each arm is one `sat-bench run` JSONL, or several joined by commas where a later file
replaces the records of an earlier one (reruns of wall timeouts with a longer limit).
Renamed copies of the set are joined by semicolons, the same copies in the same order in
every arm (`--arm none=a1.jsonl;a2.jsonl --arm hint=b1.jsonl;b2.jsonl`): an instance is then
compared copy by copy, gains and losses are counted over instance-copies, and the cost ratio
is averaged per instance over its copies before the interval is taken over instances.
`--solver ARM=NAME` keeps only the records of solver NAME in that arm, for a file that holds
several solvers.
Instances are matched by file name (the GBD hash), since the arms run different renamings
of the same formula. An instance counts as solved in an arm if the verdict is `sat_verified`
or `unsat_unchecked` and its cost is within the budget, so a run made with a larger limit
can be read at a smaller one (the solver is deterministic in work ticks). Wall timeouts are
listed: their outcome at the budget is unknown and they count as unsolved.

Against the base arm: solved, gained and lost, a two-sided exact sign test, and the geometric
mean of the cost ratio on instances both solve, with a 95% interval from the log ratios. The
sign test flips the sign of each instance's net gain over its copies, so with one copy it is
the binomial test on discordant instances and with several it does not treat the copies of
one formula as independent. A SAT answer in one arm or copy and UNSAT in another is an error.
"""

import argparse
import json
import math
import sys
from collections import Counter, defaultdict
from pathlib import Path


def sign_flip_test(nets):
    """Two-sided exact p-value for the sum of `nets` if each one's sign were a fair coin."""
    sizes = [abs(net) for net in nets if net]
    if not sizes:
        return 1.0
    ways = {0: 1}
    for size in sizes:
        following = defaultdict(int)
        for total, count in ways.items():
            following[total + size] += count
            following[total - size] += count
        ways = following
    observed = abs(sum(nets))
    return sum(count for total, count in ways.items() if abs(total) >= observed) / 2 ** len(sizes)


def load(paths, cost, solver):
    """One arm: instance name (`hash`, or `hash@copy` with several copies) to (verdict, cost).

    Within a copy a later file replaces an earlier one's records; two records of one instance
    inside a file (several solvers, no `--solver`) are an error.
    """
    records = {}
    copies = paths.split(";")
    for copy, group in enumerate(copies):
        if not group.strip():
            sys.exit(f"{paths}: empty copy {copy}")
        for path in group.split(","):
            seen = set()
            for line in open(path):
                record = json.loads(line)
                if solver and record["solver"]["name"] != solver:
                    continue
                name = Path(record["instance"]["path"]).name.split(".")[0]
                if name in seen:
                    sys.exit(f"{path}: several records for {name}; select one solver with --solver ARM=NAME")
                seen.add(name)
                key = name if len(copies) == 1 else f"{name}@{copy}"
                records[key] = (record["verdict"], record.get(cost))
    if not records:
        sys.exit(f"{paths}: no records" + (f" for solver {solver}" if solver else ""))
    return records


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--arm", action="append", required=True, help="NAME=FILE.jsonl[,FILE...]")
    parser.add_argument("--solver", action="append", default=[], help="ARM=SOLVER: keep that solver's records")
    parser.add_argument("--base", required=True)
    parser.add_argument("--budget", type=float, required=True)
    parser.add_argument("--cost", default="work_ticks", choices=("work_ticks", "wall_seconds"))
    parser.add_argument("--manifest", action="append", default=[], help="set TSV with hash, family and result")
    parser.add_argument("--only", help="file of hashes: restrict the comparison to them")
    args = parser.parse_args()

    solvers = dict(item.split("=", 1) for item in args.solver)
    arms = {}
    copies = set()
    for item in args.arm:
        name, _, path = item.partition("=")
        arms[name] = load(path, args.cost, solvers.get(name))
        copies.add(len(path.split(";")))
    if len(copies) != 1:
        sys.exit(f"the arms have different numbers of copies: {sorted(copies)}")
    family, expected = {}, {}
    for manifest in args.manifest:
        lines = open(manifest).read().splitlines()
        header = lines[0].split("\t")
        for line in lines[1:]:
            row = dict(zip(header, line.split("\t")))
            family[row["hash"]] = row["family"]
            expected[row["hash"]] = row["result"]
    names = set.intersection(*(set(records) for records in arms.values()))
    if args.only:
        only = {line.strip() for line in open(args.only) if line.strip()}
        names = {name for name in names if name.split("@")[0] in only}
    names = sorted(names)
    if not names:
        sys.exit("no instance is in every arm")
    instances = len({name.split("@")[0] for name in names})
    print(f"{len(names)} instance-copies of {instances} instances in every arm; budget {args.budget:g} {args.cost}")

    def solved(arm, name):
        verdict, cost = arms[arm][name]
        if verdict not in ("sat_verified", "unsat_unchecked", "unsat_verified"):
            return None
        if cost is None or cost > args.budget:
            return None
        return "sat" if verdict == "sat_verified" else "unsat"

    errors = 0
    answers = defaultdict(set)
    for name in names:
        answers[name.split("@")[0]] |= {solved(arm, name) for arm in arms} - {None}
    for instance, found in answers.items():
        label = expected.get(instance)
        if len(found) > 1 or (found and label is not None and label not in found):
            errors += 1
            cells = [(arm, name, solved(arm, name)) for arm in arms for name in names if name.split("@")[0] == instance]
            print(f"DISAGREEMENT {instance}: {[cell for cell in cells if cell[2]]} expected {label}")
    for arm in arms:
        cut = [n for n in names if arms[arm][n][0] == "timeout"]
        ordinary = ("sat_verified", "unsat_unchecked", "unsat_verified", "unknown", "timeout")
        bad = Counter(arms[arm][n][0] for n in names if arms[arm][n][0] not in ordinary)
        if cut or bad:
            print(f"  {arm}: {len(cut)} wall timeouts (unsolved, outcome at the budget unknown) {dict(bad) or ''}")

    print("\n| Arm | Solved | SAT | UNSAT | Gained | Lost | Sign test p | Cost ratio, both solve (95%) | n |")
    print("|---|---:|---:|---:|---:|---:|---:|---|---:|")
    flips = {}
    for arm in arms:
        status = {name: solved(arm, name) for name in names}
        sat = sum(1 for s in status.values() if s == "sat")
        unsat = sum(1 for s in status.values() if s == "unsat")
        if arm == args.base:
            print(f"| {arm} (base) | {sat + unsat} | {sat} | {unsat} | | | | | |")
            continue
        gained = [n for n in names if status[n] and not solved(args.base, n)]
        lost = [n for n in names if not status[n] and solved(args.base, n)]
        per_instance = defaultdict(list)
        for name in names:
            if status[name] and solved(args.base, name):
                ours, base = arms[arm][name][1], arms[args.base][name][1]
                if ours > 0 and base > 0:
                    per_instance[name.split("@")[0]].append(math.log(ours / base))
        logs = [sum(values) / len(values) for values in per_instance.values()]
        if len(logs) >= 2:
            mean = sum(logs) / len(logs)
            deviation = math.sqrt(sum((x - mean) ** 2 for x in logs) / (len(logs) - 1))
            half = 1.96 * deviation / math.sqrt(len(logs))
            ratio = f"{math.exp(mean):.3f} ({math.exp(mean - half):.3f} to {math.exp(mean + half):.3f})"
        else:
            ratio = "n/a"
        nets = defaultdict(int)
        for name in gained:
            nets[name.split("@")[0]] += 1
        for name in lost:
            nets[name.split("@")[0]] -= 1
        p = sign_flip_test(list(nets.values()))
        print(f"| {arm} | {sat + unsat} | {sat} | {unsat} | {len(gained)} | {len(lost)} | {p:.3f} | {ratio} | {len(logs)} |")
        by_family = defaultdict(int)
        for name in gained:
            by_family[family.get(name.split("@")[0], "?")] += 1
        for name in lost:
            by_family[family.get(name.split("@")[0], "?")] -= 1
        flips[arm] = {f: d for f, d in by_family.items() if abs(d) >= 3}
    if family:
        print()
        for arm, changed in flips.items():
            if changed:
                text = ", ".join(f"{f} {d:+d}" for f, d in sorted(changed.items(), key=lambda item: -abs(item[1])))
                print(f"families moving by three or more, {arm} vs {args.base}: {text}")
    sys.exit(2 if errors else 0)


if __name__ == "__main__":
    main()
