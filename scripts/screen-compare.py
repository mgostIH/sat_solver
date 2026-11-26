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
`--wall`). With `--wall` paired cells must also have been started under the same
`GLIBC_TUNABLES` (`launch_glibc_tunables` in the record; records from before 2026-11-26
lack the field): wall times with and without huge pages are not comparable. Tick
comparisons are not affected. Reports per set and copy the solved counts, a two-sided sign test and the
one-sided test that the arm is worse, the geometric-mean cost ratio on commonly solved
instances for SAT and UNSAT, pooled PAR-2 per status (unsolved count as twice the limit;
instances neither arm solves are left out), families whose count moves by three or
more, and every wrong or crashed answer.

`--gate` applies the AGENTS.md non-inferiority gate line by line. Every observed
copy directory must match exactly one supplied manifest, all supplied manifests
must be represented, and each candidate and twin must be paired with the base
on every member of each copy, with uniform jobs, wall timeout and repeat index.
Wall gates reject recorded tick caps and direct --tick-limit, --time-limit and
--conflicts flags. Check the registered copy list separately: a whole copy missing
from every arm cannot be inferred. A single manifest is valid for the race stage.
The two incumbent arms must have the same binary hash and command;
the twins may differ in at most two solved statuses per copy, each within 2 s of the
limit; per set, the arm must not be significantly worse (one-sided sign test p >= 0.10),
and its time line must hold (geometric mean <= 1.10 on >= 50 commonly solved per
status, else PAR-2 <= 1.05; the twins' value is printed next to it); the net over all
sets must not be negative; no wrong or failed answers. The wall gate accepts unchecked
UNSAT and counts real proof-verified UNSAT; run the separate proof lane separately.
Exit status: 0 if all candidates pass, 1 for an evaluated gate failure, and 2 for
invalid input or an invalid run (no candidate verdict stands).

Inputs must be trusted sat-bench records. The comparator checks consistency; it
does not authenticate runs or inspect solver wrappers for hidden caps.
"""

import argparse
import collections
import csv
import json
import math
import os
import shlex
import sys

COMPLETED = {
    "sat_verified": "SAT",
    "unsat_unchecked": "UNSAT",
    "unsat_proof_verified": "UNSAT",
}
BENIGN = COMPLETED.keys() | {"unknown", "timeout"}
PROOF_VERDICTS = {"unsat_proof_verified", "unsat_proof_failed", "unsat_proof_missing", "unsat_proof_inconclusive"}
CLAIMED = COMPLETED | dict.fromkeys(PROOF_VERDICTS, "UNSAT") | {"sat_invalid_model": "SAT", "unknown": "UNKNOWN"}
VERDICTS = CLAIMED.keys() | {"timeout", "crash", "inconsistent"}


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
                    raise ValueError(f"arm {arm}: records from different binaries or commands: {identity[arm]} vs {ident}")
                sha = r["instance"]["sha256"]
                if sha in cells[arm]:
                    raise ValueError(f"arm {arm}: instance {sha} recorded twice")
                cells[arm][sha] = r
    return cells, identity


def load_sets(paths, gate):
    manifests, labels, membership = {}, {}, {}
    for path in paths:
        name = os.path.basename(path).removesuffix(".tsv")
        with open(path, newline="") as f:
            rows = csv.DictReader(f, delimiter="\t")
            members = {}
            for row in rows:
                gbd = row["hash"]
                family = row["family"]
                if not gate:
                    membership[gbd] = name, family
                    continue
                if not gbd or gbd in members:
                    raise ValueError(f"{path}: blank or duplicate manifest hash {gbd!r}")
                members[gbd] = family
                status = (row.get("result") or "").strip().upper()
                if status in ("SAT", "UNSAT") and labels.setdefault(gbd, status) != status:
                    raise ValueError(f"{path}: conflicting manifest labels for {gbd}")
            if not gate:
                continue
            if not members or name in manifests:
                raise ValueError(f"{path}: empty manifest or duplicate set name {name}")
            manifests[name] = members
    return manifests, labels, membership


def instance_key(record):
    directory, filename = os.path.split(os.path.normpath(record["instance"]["path"]))
    return directory or ".", filename.split(".", 1)[0]


def verified_proof(proof, command):
    """Mirror the positive evidence emitted by sat-bench's proof checker."""
    if not isinstance(proof, dict) or proof.get("verified") is not True:
        return False
    uses_proof_file = "{proof}" in command
    if "trivial" in proof:
        return not uses_proof_file and proof == {"verified": True, "trivial": "input contains the empty clause"}
    if (
        not uses_proof_file
        or "error" in proof
        or proof.get("timeout") is not False
        or proof.get("signal", 0) is not None
        or type(proof.get("exit_code")) is not int
        or proof["exit_code"] != 0
        or not isinstance(proof.get("output"), str)
    ):
        return False
    markers = {line.strip() for line in proof["output"].split("\n") if line.lstrip().startswith("s ")}
    return "s VERIFIED" in markers and not ({"s NOT VERIFIED", "s TIMEOUT"} & markers)


def completed_answer(record, where):
    """Check sat-bench's claimed answer and proof verdict agree; ignore timeout claims."""
    verdict = record["verdict"]
    if verdict not in VERDICTS:
        raise ValueError(f"{where}: unrecognized verdict {verdict!r}")
    status = CLAIMED.get(verdict)
    if status is not None:
        exit_code = {"SAT": 10, "UNSAT": 20, "UNKNOWN": 0}[status]
        if record["claimed_status"] != status or record["exit_code"] != exit_code or record["signal"] is not None:
            raise ValueError(f"{where}: verdict {verdict} contradicts the recorded status/exit")
    proof = record.get("proof_check")
    if verdict in PROOF_VERDICTS:
        if not isinstance(proof, dict) or proof.get("verified") is not (verdict == "unsat_proof_verified"):
            raise ValueError(f"{where}: verdict {verdict} contradicts the recorded proof check")
        if verdict == "unsat_proof_verified" and not verified_proof(proof, record["solver"]["command"]):
            raise ValueError(f"{where}: verdict {verdict} lacks successful proof-check evidence")
    elif proof is not None:
        raise ValueError(f"{where}: unexpected proof check for verdict {verdict}")
    return COMPLETED.get(verdict)


def gate_cohorts(cells, identity, manifests, labels, base, twin, candidates):
    """Validate logical cells before scoring; return the manifest for each observed copy."""
    arms = [base, twin, *candidates]
    if not candidates or len(set(arms)) != len(arms):
        raise ValueError("--gate needs distinct base, twin and candidate arm names")
    for arm in arms:
        if arm not in cells:
            raise ValueError(f"no records for arm {arm}")
        if not all(isinstance(value, str) and value.strip() for value in identity[arm]):
            raise ValueError(f"arm {arm}: missing solver binary hash or command")
        for word in shlex.split(identity[arm][1])[1:]:
            flag = word.partition("=")[0]
            if flag in ("--tick-limit", "--time-limit", "--conflicts"):
                raise ValueError(f"arm {arm}: wall gate cannot use {flag} in command")
    if identity[base] != identity[twin]:
        raise ValueError(f"{base} and {twin} differ in solver binary SHA-256 or command")

    copies = collections.defaultdict(dict)
    copy_settings = {}
    answers = {gbd: (status, "manifest") for gbd, status in labels.items()}
    for arm in arms:
        for sha, record in cells[arm].items():
            where = f"{arm} on {record['instance']['path']}"
            copy, gbd = instance_key(record)
            row = copies[copy].setdefault(gbd, {})
            if arm in row:
                raise ValueError(f"{where}: more than one cell for {gbd} in this copy")
            row[arm] = sha
            status = completed_answer(record, where)
            if status:
                prior, source = answers.setdefault(gbd, (status, where))
                if status != prior:
                    raise ValueError(f"{where}: {status} contradicts {prior} from {source}")
            if arm in (base, twin) and record["verdict"] not in BENIGN:
                raise ValueError(f"{where}: invalid incumbent verdict {record['verdict']}")
            if record.get("tick_limit") is not None:
                raise ValueError(f"{where}: wall gate cannot use a recorded tick cap")
            limit, wall = record["timeout_seconds"], record["wall_seconds"]
            if not (
                type(limit) in (int, float) and math.isfinite(limit) and limit > 0
                and type(wall) in (int, float) and math.isfinite(wall) and wall >= 0
            ):
                raise ValueError(f"{where}: invalid wall time or timeout")
            if record["verdict"] == "timeout" and wall < limit:
                raise ValueError(f"{where}: timeout recorded before the wall deadline ({wall} < {limit})")
            jobs, repeat = record["jobs"], record["repeat"]
            if type(jobs) is not int or jobs <= 0 or type(repeat) is not int or repeat < 0:
                raise ValueError(f"{where}: invalid jobs count or repeat index")
            setting = jobs, limit, repeat
            expected = copy_settings.setdefault(copy, setting)
            if setting != expected:
                raise ValueError(
                    f"{where}: mixed jobs/timeout/repeat in {copy}: expected {expected}, got {setting}"
                )

    cohorts, represented = {}, set()
    for copy, rows in copies.items():
        matches = [name for name, members in manifests.items() if members.keys() == rows.keys()]
        if not matches:
            details = ", ".join(
                f"{name}: {len(members.keys() - rows.keys())} missing, {len(rows.keys() - members.keys())} extra"
                for name, members in manifests.items()
            )
            raise ValueError(f"{copy}: no complete manifest match ({details})")
        if len(matches) > 1:
            raise ValueError(f"{copy}: ambiguous manifest match ({', '.join(matches)})")
        name = matches[0]
        cohorts[copy] = name, manifests[name]
        represented.add(name)
        for gbd, row in rows.items():
            missing = [arm for arm in arms if arm not in row]
            if missing:
                raise ValueError(f"{copy}/{gbd}: missing cells for {', '.join(missing)}")
            base_sha = row[base]
            for arm in arms[1:]:
                sha = row[arm]
                if not sha or sha != base_sha:
                    raise ValueError(f"{copy}/{gbd}: {arm} and {base} have different input hashes")
    if missing := manifests.keys() - represented:
        raise ValueError(f"no copies for supplied manifests: {', '.join(sorted(missing))}")
    return cohorts


def limit_of(record, wall):
    return record["timeout_seconds"] if wall else tick_limit(record["solver"]["command"])


def compare(cells, arm, base, membership, wall, cohorts):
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
            raise ValueError(f"{arm} and {base} differ in their limit on {a['instance']['path']}")
        if wall and a.get("launch_glibc_tunables") != b.get("launch_glibc_tunables"):
            raise ValueError(
                f"{arm} and {base} were started under different GLIBC_TUNABLES on {a['instance']['path']}: "
                f"{a.get('launch_glibc_tunables')!r} and {b.get('launch_glibc_tunables')!r}"
            )
        bad_proof = False
        for name, r in ((arm, a), (base, b)):
            if r["verdict"] not in BENIGN:
                problems.append(f"{name} {r['verdict']} on {r['instance']['path']}")
            if cohorts is None and r["verdict"] == "unsat_proof_verified" and not verified_proof(
                r.get("proof_check"), r["solver"]["command"]
            ):
                problems.append(
                    f"{name} unsat_proof_verified lacks successful proof-check evidence on {r['instance']['path']}"
                )
                bad_proof = True
        if bad_proof:
            continue
        if (
            not wall
            and a.get("launch_glibc_tunables") != b.get("launch_glibc_tunables")
            and "timeout" in (a["verdict"], b["verdict"])
        ):
            # A wall limit hit under another launch environment says nothing about the tick budget.
            problems.append(
                f"{arm} or {base} hit the wall limit on {a['instance']['path']} "
                "under different GLIBC_TUNABLES; pair left out"
            )
            continue
        a_status, b_status = COMPLETED.get(a["verdict"]), COMPLETED.get(b["verdict"])
        if a_status and b_status and a_status != b_status:
            problems.append(f"{arm} {a_status} contradicts {base} {b_status} on {a['instance']['path']}")
            continue
        directory, gbd = instance_key(a)
        if cohorts is None:
            copy = os.path.basename(directory)
            set_name, family = membership.get(gbd, ("?", "?"))
        else:
            copy = directory
            set_name, families = cohorts[copy]
            family = families[gbd]
        s = sets[set_name]
        sa, sb = bool(a_status), bool(b_status)
        row = s["rows"][copy]
        row[0] += sb
        row[1] += sa
        row[2] += sa and not sb
        row[3] += sb and not sa
        if sa != sb:
            s["moved"][family] += 1 if sa else -1
            # A flip is "late" if the solved run ended within 2 s of the wall limit.
            solved = a if sa else b
            row[4] += wall and solved["wall_seconds"] >= limit - 2
        if status := (b_status or a_status):
            status = status.lower()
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
    try:
        return run(args)
    except (OSError, ValueError, KeyError, TypeError, OverflowError) as err:
        print(f"{'RUN INVALID' if args.gate else 'ERROR'}: {err}", file=sys.stderr)
        return 2 if args.gate else 1


def run(args):
    if args.gate and not (args.wall and args.twin):
        raise ValueError("--gate needs --wall and --twin")
    manifests, labels, membership = load_sets(args.set, args.gate)

    cells, identity = load(args.runs)
    if args.base not in cells:
        raise ValueError(f"no records for incumbent {args.base}")
    arms = args.arm or sorted(a for a in cells if a not in (args.base, args.twin))
    cohorts = None
    if args.gate:
        cohorts = gate_cohorts(cells, identity, manifests, labels, args.base, args.twin, arms)
    if args.twin:
        arms = [args.twin] + [a for a in arms if a != args.twin]
    print(f"incumbent {args.base}: {identity[args.base][1]} (sha256 {identity[args.base][0][:12]})")
    cost = "wall_seconds" if args.wall else "work_ticks"
    twin_sets = None
    verdicts = {}
    for arm in arms:
        sets, problems, unpaired = compare(cells, arm, args.base, membership, args.wall, cohorts)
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
                invalid = [
                    f"{name} {copy}: {w + l} solved-status differences, {late} within 2 s of the limit"
                    for name, s in sorted(sets.items())
                    for copy, (_, _, w, l, late) in sorted(s["rows"].items())
                    if w + l > 2 or late != w + l
                ]
                if invalid:
                    raise ValueError("twin tolerance exceeded (at most two late differences per copy): " + "; ".join(invalid))
                print("  TWINS VALID: at most two status differences per copy, each within 2 s of the limit")
            continue
        if args.gate:
            verdicts[arm] = lines
    for arm, lines in verdicts.items():
        for text, ok in lines:
            print(f"  {'PASS' if ok else 'FAIL'}  {arm}: {text}")
        print(f"  GATE {'PASS' if all(ok for _, ok in lines) else 'FAIL'}: {arm}")
    return int(any(not ok for lines in verdicts.values() for _, ok in lines))


if __name__ == "__main__":
    sys.exit(main())
