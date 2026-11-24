# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Compare arms against an incumbent in `sat-bench run` screens and gates.

Usage:
  uv run scripts/screen-compare.py --set benchmarks/sets/dev-race.tsv --base base \
      [--arm NAME ...] RUNS.jsonl [RUNS.jsonl ...]                      # tick screen
  uv run scripts/screen-compare.py --set benchmarks/sets/dev-race.tsv \
      --set benchmarks/sets/dev-confirm.tsv --base base --twin base-twin --wall --gate RUNS...

Pairs records by instance sha256 (a renamed copy is its own instance) and groups them by
set (from the `--set` TSVs) and copy, the name of the directory holding the CNF (copies
live in .../s<seed>/<gbd-hash>.cnf). Incumbent cells may come from an earlier screen: the
script refuses to run unless every record of an arm shares one solver sha256 and one
command, and paired cells share their limit (`--tick-limit`, or the wall timeout with
`--wall`). Reports per set and copy the solved counts, a two-sided sign test and the
one-sided test that the arm is worse, the geometric-mean cost ratio on commonly solved
instances for SAT and UNSAT, pooled PAR-2 per status (unsolved count as twice the limit;
instances neither arm solves are left out), families whose count moves by three or
more, and every wrong or crashed answer.

`--gate` applies the AGENTS.md non-inferiority gate line by line and prints PASS/FAIL:
the twin arms must differ in at most two statuses per copy, each within 2 s of the
limit; per set, the arm must not be significantly worse (one-sided sign test p >= 0.10),
and its time line must hold (geometric mean <= 1.10 on >= 50 commonly solved per
status, else PAR-2 <= 1.05; the twins' value is printed next to it); the net over all
sets must not be negative; no wrong or failed answers.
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


def tail(k, n):
    """P(X >= k) for X ~ Binomial(n, 1/2)."""
    return sum(math.comb(n, i) for i in range(k, n + 1)) / 2**n


def sign_test(wins, losses):
    n = wins + losses
    if n == 0:
        return 1.0
    return min(1.0, 2 * tail(max(wins, losses), n))


def worse_p(wins, losses):
    """One-sided sign test that the arm is worse (the AGENTS.md gate fails a set below 0.10)."""
    return tail(losses, wins + losses) if wins + losses else 1.0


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


def limit_of(record, wall):
    return record["timeout_seconds"] if wall else tick_limit(record["solver"]["command"])


def compare(cells, arm, base, set_of, family, wall):
    """Per-set comparison of `arm` against `base` over paired cells."""
    cost = "wall_seconds" if wall else "work_ticks"
    sets = collections.defaultdict(
        lambda: {
            "rows": collections.defaultdict(lambda: [0, 0, 0, 0, 0]),  # base, arm solved; wins, losses, late
            "logs": {"sat": [], "unsat": []},
            "par2": {"sat": [0.0, 0.0], "unsat": [0.0, 0.0]},
            "moved": collections.Counter(),
        }
    )
    problems, unpaired = [], 0
    for sha, a in cells[arm].items():
        b = cells[base].get(sha)
        if b is None:
            unpaired += 1
            continue
        limit = limit_of(b, wall)
        if limit is None or limit_of(a, wall) != limit:
            sys.exit(f"{arm} and {base} differ in their limit on {a['instance']['path']}")
        for name, r in ((arm, a), (base, b)):
            if r["verdict"] not in BENIGN:
                problems.append(f"{name} {r['verdict']} on {r['instance']['path']}")
        path = a["instance"]["path"]
        copy = os.path.basename(os.path.dirname(path))
        gbd = os.path.basename(path).split(".")[0]
        s = sets[set_of.get(gbd, "?")]
        sa, sb = a["verdict"] in SOLVED, b["verdict"] in SOLVED
        row = s["rows"][copy]
        row[0] += sb
        row[1] += sa
        row[2] += sa and not sb
        row[3] += sb and not sa
        if sa != sb:
            s["moved"][family.get(gbd, "?")] += 1 if sa else -1
            # A flip is "late" if the solved run ended within 2 s of the wall limit.
            solved = a if sa else b
            row[4] += wall and solved["wall_seconds"] >= limit - 2
        status = next((r["verdict"].split("_")[0] for r in (b, a) if r["verdict"] in SOLVED), None)
        if status:
            s["par2"][status][0] += b[cost] if sb else 2 * limit
            s["par2"][status][1] += a[cost] if sa else 2 * limit
        if sa and sb:
            s["logs"][status].append(math.log(max(a[cost], 1e-3) / max(b[cost], 1e-3)))
    return sets, problems, unpaired


def time_line(s, status):
    """(statistic name, value, n): geometric mean on >= 50 commonly solved, else PAR-2 ratio."""
    v = s["logs"][status]
    b2, a2 = s["par2"][status]
    if len(v) >= 50:
        return "geo", math.exp(sum(v) / len(v)), len(v)
    return "PAR-2", (a2 / b2 if b2 else 1.0), len(v)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--set", action="append", required=True, help="TSV with gbd hash, sha256, family, result")
    ap.add_argument("--base", required=True)
    ap.add_argument("--arm", action="append", help="arms to compare (default: all but the base and twin)")
    ap.add_argument("--wall", action="store_true", help="compare wall seconds under a wall timeout instead of ticks")
    ap.add_argument("--gate", action="store_true", help="apply the AGENTS.md non-inferiority gate (needs --wall)")
    ap.add_argument("--twin", help="second incumbent arm (required with --gate)")
    ap.add_argument("runs", nargs="+")
    args = ap.parse_args()
    if args.gate and not (args.wall and args.twin):
        sys.exit("--gate needs --wall and --twin")

    family, set_of = {}, {}
    for path in args.set:
        name = os.path.basename(path).removesuffix(".tsv")
        with open(path) as f:
            next(f)
            for line in f:
                cols = line.rstrip("\n").split("\t")
                family[cols[0]] = cols[2]
                set_of[cols[0]] = name

    cells, identity = load(args.runs)
    if args.base not in cells:
        sys.exit(f"no records for incumbent {args.base}")
    arms = args.arm or sorted(a for a in cells if a not in (args.base, args.twin))
    if args.twin:
        arms = [args.twin] + [a for a in arms if a != args.twin]
    print(f"incumbent {args.base}: {identity[args.base][1]} (sha256 {identity[args.base][0][:12]})")
    cost = "wall_seconds" if args.wall else "work_ticks"
    twin_sets = None
    verdicts = {}
    for arm in arms:
        sets, problems, unpaired = compare(cells, arm, args.base, set_of, family, args.wall)
        print(f"\n== {arm}: {identity[arm][1]} (sha256 {identity[arm][0][:12]})")
        if unpaired:
            print(f"  WARNING: {unpaired} cells without an incumbent cell")
        lines = []
        total = 0
        for set_name in sorted(sets):
            s = sets[set_name]
            wins = losses = 0
            for copy in sorted(s["rows"]):
                nb, na, w, l, _ = s["rows"][copy]
                wins += w
                losses += l
                print(f"  {set_name} {copy}: {args.base} {nb}, {arm} {na}, +{w} -{l}, net {w - l:+d}")
            total += wins - losses
            p_worse = worse_p(wins, losses)
            print(
                f"  {set_name} pooled: net {wins - losses:+d} (+{wins} -{losses}),"
                f" sign test p = {sign_test(wins, losses):.3f}, worse one-sided p = {p_worse:.3f}"
            )
            lines.append((f"{set_name} solved count (worse p >= 0.10)", p_worse >= 0.10))
            for status in ("sat", "unsat"):
                stat, value, n = time_line(s, status)
                b2, a2 = s["par2"][status]
                v = s["logs"][status]
                geo = f"{math.exp(sum(v) / len(v)):.3f}" if v else "n/a"
                twin = ""
                if twin_sets is not None and set_name in twin_sets:
                    twin = f"; twin {time_line(twin_sets[set_name], status)[1]:.3f}"
                print(
                    f"  {set_name} {status.upper()}: {cost} geo ratio on {n} commonly solved {geo};"
                    f" PAR-2 ratio {a2 / b2 if b2 else float('nan'):.3f}{twin}"
                )
                limit = 1.10 if stat == "geo" else 1.05
                lines.append((f"{set_name} {status.upper()} {stat} {value:.3f} <= {limit}", value <= limit))
            flips = {f: d for f, d in sorted(s["moved"].items()) if abs(d) >= 3}
            print(f"  {set_name} families moving by 3 or more: {flips or 'none'}")
        lines.append((f"net over all sets {total:+d} >= 0", total >= 0))
        lines.append(("no wrong or failed answers", not problems))
        for p in problems:
            print(f"  WRONG OR FAILED: {p}")
        if arm == args.twin:
            twin_sets = sets
            if args.gate:
                valid = all(
                    w + l <= 2 and late == w + l for s in sets.values() for (_, _, w, l, late) in s["rows"].values()
                )
                print(f"  TWINS {'VALID' if valid else 'INVALID'}: at most two status differences per copy, each within 2 s of the limit")
                verdicts[arm] = valid
            continue
        if args.gate:
            for text, ok in lines:
                print(f"  {'PASS' if ok else 'FAIL'}  {text}")
            verdicts[arm] = all(ok for _, ok in lines)
            print(f"  GATE {'PASS' if verdicts[arm] else 'FAIL'}")
    if args.gate and not verdicts.get(args.twin, False):
        print("\nRUN INVALID: the twin arms disagree beyond the tolerance; no gate verdict stands")


if __name__ == "__main__":
    main()
