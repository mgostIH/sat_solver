# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""How far the search state moves from an initial phase hint (note S4, hints in the solver).

    uv run scripts/spectral/hint_panel.py run --solver BIN --cnf-dir DIR --phase-dir DIR \
        --hashes FILE --out FILE.jsonl [--ticks N] [--jobs 2]
    uv run scripts/spectral/hint_panel.py summary FILE.jsonl

`run` solves `<cnf-dir>/<hash>.cnf` with `--phase-file <phase-dir>/<hash>.<arm>.phase` for
the arms `jw` and `propagate` (files from `phases.py --write-phases`). BIN is the scratch
build with the hint probe (branch `spectral`, `c hint_agreement_N` lines: per mille of the
variables not eliminated whose value, or saved phase if unassigned, equals the hint after N
conflicts; 0 if the run ended before). The record also has the share of the model's variables
that equal the hint.
"""

import argparse
import json
import statistics
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ARMS = ("jw", "propagate")
MILESTONES = (10, 100, 1000, 10000)


def solve(args, name, arm):
    phase = Path(args.phase_dir) / f"{name}.{arm}.phase"
    if not phase.exists():
        return None
    hint = [int(token) > 0 for token in phase.read_text().split()]
    command = [args.solver, "--tick-limit", str(args.ticks), "--phase-file", str(phase)]
    command.append(str(Path(args.cnf_dir) / f"{name}.cnf"))
    output = subprocess.run(command, capture_output=True, text=True).stdout
    record = {"hash": name, "arm": arm}
    model = {}
    for line in output.splitlines():
        if line.startswith("s "):
            record["status"] = line[2:]
        elif line.startswith(("c hint_agreement_", "c conflicts ", "c work-ticks")):
            parts = line.split()
            record[parts[1]] = int(parts[2])
        elif line.startswith("v "):
            for token in line.split()[1:]:
                literal = int(token)
                if literal:
                    model[abs(literal)] = literal > 0
    if model:
        same = sum(1 for variable, value in model.items() if variable <= len(hint) and hint[variable - 1] == value)
        record["model_agreement"] = same / len(model)
        record["model_true"] = sum(model.values()) / len(model)
    return record


def run(args):
    names = [line.strip() for line in open(args.hashes) if line.strip()]
    tasks = [(name, arm) for name in names for arm in ARMS]
    with ThreadPoolExecutor(args.jobs) as pool, open(args.out, "w") as out:
        for record in pool.map(lambda task: solve(args, *task), tasks):
            if record:
                out.write(json.dumps(record) + "\n")
                out.flush()


def summary(path):
    records = [json.loads(line) for line in open(path)]
    print("| Arm | Runs | Value or saved phase equal to the hint after 10 | 100 | 1,000 | 10,000 conflicts | Model equal to the hint |")
    print("|---|---:|---|---|---|---|---|")
    for arm in ARMS:
        rows = [r for r in records if r["arm"] == arm]
        cells = []
        for milestone in MILESTONES:
            values = [r[f"hint_agreement_{milestone}"] / 1000 for r in rows if r.get("conflicts", 0) >= milestone]
            cells.append(f"{statistics.median(values):.3f} ({len(values)})" if values else "n/a")
        models = [r["model_agreement"] for r in rows if "model_agreement" in r]
        cells.append(f"{statistics.median(models):.3f} ({len(models)})" if models else "n/a")
        print(f"| {arm} | {len(rows)} | " + " | ".join(cells) + " |")
    print("\nmedians; in brackets the runs that reached the milestone, or that ended with a model")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    runner = commands.add_parser("run")
    runner.add_argument("--solver", required=True)
    runner.add_argument("--cnf-dir", required=True)
    runner.add_argument("--phase-dir", required=True)
    runner.add_argument("--hashes", required=True)
    runner.add_argument("--out", required=True)
    runner.add_argument("--ticks", type=int, default=2650000000)
    runner.add_argument("--jobs", type=int, default=2)
    summarizer = commands.add_parser("summary")
    summarizer.add_argument("file")
    args = parser.parse_args()
    if args.command == "run":
        run(args)
    else:
        summary(args.file)


if __name__ == "__main__":
    sys.exit(main())
