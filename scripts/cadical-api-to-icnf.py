#!/usr/bin/env -S uv run python
"""Project a single CaDiCaL API stream with solve results onto IPASIR v1."""

import argparse
import csv
import tempfile
from pathlib import Path


def convert(source, icnf, stats):
    stats.writerow(("query", "status", "variables", "max_var", "clauses", "assumptions"))
    icnf.write("p inccnf\n")
    variables = set()
    max_var = clauses = query = 0
    clause, assumptions = [], []
    solving = released = False
    for number, line in enumerate(source, 1):
        fields = line.split()
        if number == 1 and fields == ["init"]:
            continue
        match fields:
            case ["add" | "assume" as operation, token] if not (solving or released):
                lit = int(token)
                if not -(2**31) < lit < 2**31:
                    raise ValueError(f"line {number}: invalid IPASIR literal {lit}")
                if operation == "add" and not assumptions:
                    if lit:
                        clause.append(lit)
                    else:
                        icnf.write(" ".join(map(str, (*clause, 0))) + "\n")
                        clause.clear()
                        clauses += 1
                elif operation == "assume" and lit and not clause:
                    assumptions.append(lit)
                else:
                    raise ValueError(f"line {number}: add/assume out of sequence")
                if lit:
                    variables.add(abs(lit))
                    max_var = max(max_var, abs(lit))
            case ["solve"] if not (clause or solving or released):
                solving = True
            case ["result", "10" | "20" as status] if solving:
                query += 1
                icnf.write(" ".join(map(str, ("a", *assumptions, 0))) + "\n")
                stats.writerow((query, status, len(variables), max_var, clauses, len(assumptions)))
                assumptions.clear()
                solving = False
            case ["reset"] if not (clause or assumptions or solving or released):
                released = True
            case (
                ["set", "quiet", "1"]
                | ["set", "shrink", "0"]
                | ["set", "ilb", "2"]
                | ["declare_var"]
                | ["disconnect_terminator"]
                | ["fixed" | "failed", _]
                | ["val", _, "0" | "1"]
            ) if not (clause or assumptions or solving or released):
                # Search options, declaration of unused variables, an inactive
                # callback and read-only model/core queries are not ICNF events.
                pass
            case _:
                raise ValueError(f"line {number}: unsupported or misplaced operation: {line.strip()}")
        if number == 1:
            raise ValueError("missing initial solver creation")
    if clause or assumptions or solving or not query:
        raise ValueError("no completed query or truncated SAT API stream")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("api_log", type=Path)
    parser.add_argument("output_prefix", type=Path)
    args = parser.parse_args()
    args.output_prefix.parent.mkdir(parents=True, exist_ok=True)
    try:
        with tempfile.TemporaryDirectory(dir=args.output_prefix.parent) as tmp:
            icnf, csv_path = Path(tmp) / "trace.icnf", Path(tmp) / "trace.csv"
            with args.api_log.open() as source, icnf.open("w") as out, csv_path.open("w", newline="") as table:
                convert(source, out, csv.writer(table, lineterminator="\n"))
            icnf.replace(f"{args.output_prefix}.icnf")
            csv_path.replace(f"{args.output_prefix}.csv")
    except (OSError, ValueError) as exc:
        parser.exit(1, f"{args.api_log}: {exc}\n")


if __name__ == "__main__":
    main()
