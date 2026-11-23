# /// script
# requires-python = ">=3.11"
# ///
"""Select SAT Competition benchmark sets from the Global Benchmark Database (GBD).

Two steps; see benchmarks/README.md for the full workflow.

  uv run scripts/select-gbd.py candidates --out benchmarks/sets/candidates.tsv
      Family-stratified candidate pool from GBD metadata. Every family goes wholly
      to `dev` or `heldout` (decided by a hash of its name), so tuning on dev cannot
      leak family-specific structure into held-out results.

  uv run scripts/select-gbd.py finalize --candidates benchmarks/sets/candidates.tsv \
      --calibration runs/gbd-calibration.jsonl --instances benchmarks/gbd/pool
      Writes benchmarks/sets/{dev,heldout}.tsv (candidates the reference solver decided
      within the time window, up to 3 per family) and {dev,heldout}-wide.tsv (one
      candidate per family, no timing filter), with the sha256 of each pool file.

Only the standard library is used; Python is here solely because the GBD
metadata ships as SQLite.
"""

import argparse
import hashlib
import json
import sqlite3
import sys
import urllib.request
from collections import defaultdict
from pathlib import Path

GBD = "https://benchmark-database.de"
ROOT = Path(__file__).resolve().parent.parent
CACHE = ROOT / ".cache" / "gbd"
COLUMNS = ["split", "hash", "family", "result", "track", "variables", "clauses", "filename"]


def fetch_db(name: str) -> Path:
    path = CACHE / f"{name}.db"
    if not path.exists():
        CACHE.mkdir(parents=True, exist_ok=True)
        tmp = path.with_suffix(".part")
        print(f"downloading GBD database '{name}'", file=sys.stderr)
        urllib.request.urlretrieve(f"{GBD}/getdatabase/{name}", tmp)
        tmp.rename(path)
    return path


def digest(*parts: str) -> str:
    return hashlib.sha256(":".join(parts).encode()).hexdigest()


def split_of(family: str, dev_percent: int) -> str:
    return "dev" if int(digest("split", family)[:8], 16) % 100 < dev_percent else "heldout"


def candidates(args: argparse.Namespace) -> None:
    db = sqlite3.connect(fetch_db("meta"))
    db.execute("ATTACH ? AS base", (str(fetch_db("base")),))
    tracks = args.tracks.split(",")
    rows = db.execute(
        f"""SELECT t.hash, f.family, f.result, t.value, f.isohash, b.variables, b.clauses, n.value
            FROM track t
            JOIN features f ON f.hash = t.hash
            JOIN base.features b ON b.hash = t.hash
            LEFT JOIN filename n ON n.hash = t.hash
            WHERE t.value IN ({",".join("?" * len(tracks))})
              AND f.result IN ('sat', 'unsat')""",
        tracks,
    ).fetchall()

    by_family = defaultdict(list)
    seen_iso = set()
    # Sort first so that isohash deduplication keeps a deterministic representative.
    for h, family, result, track, iso, nvars, ncls, filename in sorted(rows):
        if iso in seen_iso or not str(ncls).isdigit() or int(ncls) > args.max_clauses:
            continue
        seen_iso.add(iso)
        family = (family or "unknown").strip().lower() or "unknown"
        by_family[family].append((h, family, result, track, nvars, ncls, filename or ""))

    out = [COLUMNS]
    for family in sorted(by_family):
        members = sorted(by_family[family], key=lambda r: digest(args.seed, r[0]))
        for h, family, result, track, nvars, ncls, filename in members[: args.per_family]:
            out.append([split_of(family, args.dev_percent), h, family, result, track, nvars, ncls, filename])
    write_tsv(Path(args.out), out)
    splits = defaultdict(int)
    for row in out[1:]:
        splits[row[0]] += 1
    print(f"{len(out) - 1} candidates from {len(by_family)} families: {dict(splits)}", file=sys.stderr)


def finalize(args: argparse.Namespace) -> None:
    rows = read_tsv(Path(args.candidates))
    timings = {}
    for line in Path(args.calibration).read_text().splitlines():
        rec = json.loads(line)
        if rec["solver"]["name"] != args.reference:
            continue
        verdict = rec["verdict"]
        if verdict in ("timeout", "unknown"):
            continue
        # Allowlist: a printed status only counts if the harness accepted it (sat-bench verdicts).
        if verdict not in ("sat_verified", "unsat_unchecked", "unsat_proof_verified", "unsat_proof_inconclusive"):
            sys.exit(f"reference solver run has verdict {verdict} on {rec['instance']['path']}")
        timings[Path(rec["instance"]["path"]).name.split(".")[0]] = (rec["claimed_status"], rec["wall_seconds"])

    timed = defaultdict(list)
    everything = defaultdict(list)
    for row in rows:
        status, seconds = timings.get(row["hash"], (None, None))
        if status is not None and status.lower() != row["result"]:
            sys.exit(f"reference answered {status} but GBD says {row['result']} for {row['hash']}")
        everything[(row["split"], row["family"])].append((seconds, row))
        if seconds is not None and args.min_seconds <= seconds <= args.max_seconds:
            timed[(row["split"], row["family"])].append((seconds, row))

    for split in args.splits.split(","):
        # The calibrated set: medium difficulty for the reference solver.
        write_set(args, f"{split}.tsv", split, timed, args.per_family)
        # One instance per family with no timing filter, so very easy instances (startup
        # costs) and reference timeouts (possible wins) are not systematically excluded.
        write_set(args, f"{split}-wide.tsv", split, everything, 1)


def write_set(args: argparse.Namespace, name: str, split: str, members_by_family: dict, per_family: int) -> None:
    out = [["hash", "sha256", "family", "result", "track", "variables", "clauses", f"{args.reference}_seconds"]]
    for (s, family), members in sorted(members_by_family.items()):
        if s != split:
            continue
        for seconds, row in sorted(members, key=lambda m: digest(args.seed, m[1]["hash"]))[:per_family]:
            file = Path(args.instances) / split / f"{row['hash']}.cnf.xz"
            sha = hashlib.sha256(file.read_bytes()).hexdigest()
            shown = "timeout" if seconds is None else f"{seconds:.2f}"
            out.append([row["hash"], sha, family, row["result"], row["track"], row["variables"], row["clauses"], shown])
    write_tsv(Path(args.out_dir) / name, out)
    results = defaultdict(int)
    for row in out[1:]:
        results[row[3]] += 1
    print(f"{name}: {len(out) - 1} instances, {dict(results)}", file=sys.stderr)


def read_tsv(path: Path) -> list[dict]:
    lines = [l.split("\t") for l in path.read_text().splitlines() if l and not l.startswith("#")]
    return [dict(zip(lines[0], l)) for l in lines[1:]]


def write_tsv(path: Path, rows: list[list]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join("\t".join(map(str, r)) + "\n" for r in rows))


def hard(args: argparse.Namespace) -> None:
    """Select exactly the dev candidates whose reference run timed out."""
    timeouts = set()
    for line in Path(args.calibration).read_text().splitlines():
        rec = json.loads(line)
        if rec["solver"]["name"] == "kissat" and rec["verdict"] == "timeout":
            timeouts.add(Path(rec["instance"]["path"]).name.split(".")[0])
    rows = [row for row in read_tsv(Path(args.candidates))
            if row["split"] == "dev" and row["hash"] in timeouts]
    out = [["hash", "sha256", "family", "result", "track", "variables", "clauses", "kissat_seconds"]]
    for row in sorted(rows, key=lambda r: (r["family"], r["hash"])):
        path = Path(args.instances) / f"{row['hash']}.cnf.xz"
        sha = hashlib.sha256(path.read_bytes()).hexdigest()
        out.append([row["hash"], sha, row["family"], row["result"], row["track"],
                    row["variables"], row["clauses"], "timeout"])
    write_tsv(Path(args.out), out)
    print(f"{args.out}: {len(rows)} instances", file=sys.stderr)


def quick(args: argparse.Namespace) -> None:
    """A fast A/B subset of a set: one instance per family, in seeded hash order, among
    those the reference solver decided within `--reference-max` seconds.

    The choice deliberately ignores our own solver. Picking instances by how a given
    build of ours fares (e.g. "solved in 0.5-60 s") biases every later A/B toward
    that build: on SAT instances its lucky fast solves are lost by almost any change."""
    rows = read_tsv(Path(args.set))
    column = f"{args.reference}_seconds"
    by_family = defaultdict(list)
    for row in rows:
        if float(row[column]) <= args.reference_max:
            by_family[row["family"]].append(row)
    chosen = [min(members, key=lambda r: digest(args.seed, r["hash"])) for members in by_family.values()]
    chosen.sort(key=lambda r: (r["family"], r["hash"]))
    header = list(rows[0].keys())
    write_tsv(Path(args.out), [header] + [[r[k] for k in header] for r in chosen])
    results = defaultdict(int)
    for row in chosen:
        results[row["result"]] += 1
    families = len({row["family"] for row in rows})
    print(f"{args.out}: {len(chosen)} instances from {families} families, {dict(results)}", file=sys.stderr)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("candidates")
    c.add_argument("--tracks", default="main_2022,main_2023,main_2024,main_2025")
    c.add_argument("--max-clauses", type=int, default=2_000_000)
    c.add_argument("--per-family", type=int, default=4)
    c.add_argument("--dev-percent", type=int, default=60)
    c.add_argument("--seed", default="2026-11")
    c.add_argument("--out", required=True)
    f = sub.add_parser("finalize")
    f.add_argument("--candidates", required=True)
    f.add_argument("--calibration", required=True)
    f.add_argument("--instances", required=True, help="directory with <split>/<hash>.cnf.xz")
    f.add_argument("--reference", default="kissat")
    f.add_argument("--min-seconds", type=float, default=0.5)
    f.add_argument("--max-seconds", type=float, default=60.0)
    f.add_argument("--per-family", type=int, default=3)
    f.add_argument("--seed", default="2026-11")
    f.add_argument("--splits", default="dev,heldout", help="splits to write; each needs its instances fetched")
    f.add_argument("--out-dir", default=str(ROOT / "benchmarks" / "sets"))
    h = sub.add_parser("hard")
    h.add_argument("--candidates", required=True)
    h.add_argument("--calibration", required=True)
    h.add_argument("--instances", required=True, help="dev pool directory")
    h.add_argument("--out", required=True)
    q = sub.add_parser("quick")
    q.add_argument("--set", required=True, help="set TSV to draw from, e.g. benchmarks/sets/dev.tsv")
    q.add_argument("--reference", default="kissat")
    q.add_argument("--reference-max", type=float, default=20.0)
    q.add_argument("--seed", default="2026-11")
    q.add_argument("--out", required=True)
    args = p.parse_args()
    {"candidates": candidates, "finalize": finalize, "quick": quick, "hard": hard}[args.cmd](args)


if __name__ == "__main__":
    main()
