# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""Runs the traced solver and `signals.py` over a list of instances (note S1 to S3).

    uv run scripts/spectral/census.py --list FILE.tsv --cnf-dir DIR --solver BIN --out FILE.jsonl

FILE.tsv has the columns family, hash, result, ... (one instance per line). Two traced runs
per instance, both with `--no-factor` (factoring's extension variables are in most learnt
clauses of some families and have no place in an embedding of the input): the default
otherwise, and one with learnt-clause reduction off for the usage test. Traces are deleted
after analysis; instances with fewer than `--min-conflicts` conflicts are recorded as skipped.
"""

import argparse
import json
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).parent


def solve(solver, cnf, trace, conflicts, seconds, extra):
    command = [solver, "-n", "--no-factor", "--conflicts", str(conflicts), "--time-limit", str(seconds)]
    command += extra + ["--conflict-trace", str(trace), str(cnf)]
    output = subprocess.run(command, capture_output=True, text=True).stdout
    status = next((line[2:] for line in output.splitlines() if line.startswith("s ")), "?")
    found = next((int(line.split()[2]) for line in output.splitlines() if line.startswith("c conflicts ")), 0)
    return status, found


def one(args, family, name):
    cnf = Path(args.cnf_dir) / f"{name}.cnf"
    scratch = Path(args.scratch)
    trace = scratch / f"{name}.trace"
    usage = scratch / f"{name}.usage.trace"
    try:
        status, conflicts = solve(args.solver, cnf, trace, args.conflicts, args.seconds, [])
        if conflicts < args.min_conflicts:
            return {"name": name, "family": family, "skipped": "few conflicts", "conflicts": conflicts, "status": status}
        no_reduction = ["--no-reduce-kissat", "--reduce-first", "4000000000"]
        solve(args.solver, cnf, usage, args.conflicts, args.seconds, no_reduction)
        part = scratch / f"{name}.jsonl"
        part.unlink(missing_ok=True)
        command = ["uv", "run", "-q", str(HERE / "signals.py"), str(cnf), "--trace", str(trace)]
        command += ["--usage-trace", str(usage), "--out", str(part), "--name", name]
        environment = os.environ | {"OPENBLAS_NUM_THREADS": "1", "OMP_NUM_THREADS": "1"}
        done = subprocess.run(command, capture_output=True, text=True, env=environment)
        if done.returncode != 0:
            return {"name": name, "family": family, "skipped": "analysis failed", "error": done.stderr[-2000:]}
        record = json.loads(part.read_text())
        part.unlink()
        return record | {"family": family, "status": status}
    finally:
        trace.unlink(missing_ok=True)
        usage.unlink(missing_ok=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--list", required=True)
    parser.add_argument("--cnf-dir", required=True)
    parser.add_argument("--solver", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--scratch", default="/tmp/spectral/traces")
    parser.add_argument("--conflicts", type=int, default=100000)
    parser.add_argument("--min-conflicts", type=int, default=20000)
    parser.add_argument("--seconds", type=int, default=60)
    parser.add_argument("--jobs", type=int, default=3)
    args = parser.parse_args()

    Path(args.scratch).mkdir(parents=True, exist_ok=True)
    rows = [line.rstrip("\n").split("\t") for line in open(args.list) if line.strip()]
    with ThreadPoolExecutor(args.jobs) as pool, open(args.out, "a") as log:
        for record in pool.map(lambda row: one(args, row[0], row[1]), rows):
            log.write(json.dumps(record) + "\n")
            log.flush()
            print(record["name"], record.get("skipped", "ok"), file=sys.stderr)


if __name__ == "__main__":
    main()
