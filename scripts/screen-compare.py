# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Compare arms against an incumbent in tick-budgeted `sat-bench run` screens.

Usage:
  uv run scripts/screen-compare.py --set benchmarks/sets/dev-race.tsv --base base \
      [--arm NAME ...] RUNS.jsonl [RUNS.jsonl ...]

Pairs records by instance sha256 (a renamed copy is its own instance) and groups them by
copy, the name of the directory holding the CNF (copies live in .../s<seed>/<gbd-hash>.cnf).
Incumbent cells may come from an earlier screen: the script refuses to run unless every
record of an arm shares one solver sha256 and one command, and every arm uses the same
`--tick-limit` as the incumbent. Reports per copy and pooled solved counts, a two-sided
sign test on discordant pairs, the geometric-mean tick ratio on commonly solved instances
for SAT and UNSAT, pooled tick PAR-2 per status (unsolved count as twice the limit;
instances neither arm solves are left out), families whose pooled count moves by three
or more, and every wrong or crashed answer.
"""

import argparse
import collections
import json
import math
import os
import sys

SOLVED = {"sat_verified", "unsat_unchecked", "unsat_verified"}
BENIGN = SOLVED | {"unknown", "timeout"}


def tick_limit(command):
    words = command.split()
    for i, word in enumerate(words):
        if word == "--tick-limit" and i + 1 < len(words):
            return int(words[i + 1])
        if word.startswith("--tick-limit="):
            return int(word.split("=", 1)[1])
    return None


def sign_test(wins, losses):
    n = wins + losses
    if n == 0:
        return 1.0
    k = max(wins, losses)
    tail = sum(math.comb(n, i) for i in range(k, n + 1)) / 2**n
    return min(1.0, 2 * tail)


def load(paths):
    """Returns {arm: {sha256: record}} and {arm: (solver sha256, command)}."""
    cells = collections.defaultdict(dict)
    identity = {}
    for path in paths:
        with open(path) as f:
            for line in f:
                r = json.loads(line)
                arm = r["solver"]["name"]
                ident = (r["solver"]["sha256"], r["solver"]["command"])
                if identity.setdefault(arm, ident) != ident:
                    sys.exit(f"arm {arm}: records from different binaries or commands: {identity[arm]} vs {ident}")
                sha = r["instance"]["sha256"]
                if sha in cells[arm]:
                    sys.exit(f"arm {arm}: instance {sha} recorded twice")
                cells[arm][sha] = r
    return cells, identity


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--set", required=True, help="TSV with gbd hash, sha256, family, result columns")
    ap.add_argument("--base", required=True)
    ap.add_argument("--arm", action="append", help="arms to compare (default: all but the base)")
    ap.add_argument("--wall", action="store_true", help="compare wall seconds under a wall timeout instead of ticks")
    ap.add_argument("runs", nargs="+")
    args = ap.parse_args()

    family = {}
    with open(args.set) as f:
        next(f)
        for line in f:
            cols = line.rstrip("\n").split("\t")
            family[cols[0]] = cols[2]

    cells, identity = load(args.runs)
    if args.base not in cells:
        sys.exit(f"no records for incumbent {args.base}")
    if args.wall:
        cost, limit_of = "wall_seconds", lambda arm: {r["timeout_seconds"] for r in cells[arm].values()}
    else:
        cost, limit_of = "work_ticks", lambda arm: {tick_limit(identity[arm][1])}
    limits = limit_of(args.base)
    if len(limits) != 1 or None in limits:
        sys.exit(f"incumbent needs exactly one {'timeout' if args.wall else '--tick-limit'}, found {limits}")
    limit = limits.pop()
    arms = args.arm or sorted(a for a in cells if a != args.base)
    base = cells[args.base]
    print(f"incumbent {args.base}: {identity[args.base][1]} (sha256 {identity[args.base][0][:12]})")

    for arm in arms:
        if limit_of(arm) != {limit}:
            sys.exit(f"arm {arm}: limit differs from the incumbent's")
        rows = collections.defaultdict(lambda: [0, 0, 0, 0])  # base solved, arm solved, wins, losses
        logs = {"sat": [], "unsat": []}
        par2 = {"sat": [0.0, 0.0], "unsat": [0.0, 0.0]}
        moved = collections.Counter()
        problems = []
        unpaired = 0
        for sha, a in cells[arm].items():
            b = base.get(sha)
            if b is None:
                unpaired += 1
                continue
            for name, r in ((arm, a), (args.base, b)):
                if r["verdict"] not in BENIGN:
                    problems.append(f"{name} {r['verdict']} on {r['instance']['path']}")
            path = a["instance"]["path"]
            copy = os.path.basename(os.path.dirname(path))
            gbd = os.path.basename(path).split(".")[0]
            sa, sb = a["verdict"] in SOLVED, b["verdict"] in SOLVED
            row = rows[copy]
            row[0] += sb
            row[1] += sa
            row[2] += sa and not sb
            row[3] += sb and not sa
            if sa != sb:
                moved[family.get(gbd, "?")] += 1 if sa else -1
            status = next((r["verdict"].split("_")[0] for r in (b, a) if r["verdict"] in SOLVED), None)
            if status:
                par2[status][0] += b[cost] if sb else 2 * limit
                par2[status][1] += a[cost] if sa else 2 * limit
            if sa and sb:
                logs[status].append(math.log(max(a[cost], 1e-3) / max(b[cost], 1e-3)))

        print(f"\n== {arm}: {identity[arm][1]} (sha256 {identity[arm][0][:12]})")
        if unpaired:
            print(f"  WARNING: {unpaired} cells without an incumbent cell")
        wins = losses = 0
        for copy in sorted(rows):
            nb, na, w, l = rows[copy]
            wins += w
            losses += l
            print(f"  {copy}: {args.base} {nb}, {arm} {na}, +{w} -{l}, net {w - l:+d}")
        print(f"  pooled: net {wins - losses:+d} (+{wins} -{losses}), sign test p = {sign_test(wins, losses):.3f}")
        for status in ("sat", "unsat"):
            v = logs[status]
            geo = f"{math.exp(sum(v) / len(v)):.3f}" if v else "n/a"
            b2, a2 = par2[status]
            ratio = f"{a2 / b2:.3f}" if b2 else "n/a"
            print(f"  {status.upper()}: {cost} geo ratio on {len(v)} commonly solved {geo}; PAR-2 ratio {ratio}")
        flips = {f: d for f, d in sorted(moved.items()) if abs(d) >= 3}
        print(f"  families moving by 3 or more: {flips or 'none'}")
        for p in problems:
            print(f"  WRONG OR FAILED: {p}")


if __name__ == "__main__":
    main()
