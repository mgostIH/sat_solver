# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Account for time already spent in disjoint sat-bench run JSONL files (no solver runs)."""

import argparse
from collections import defaultdict
from dataclasses import dataclass, field
import json
import math
from pathlib import Path


@dataclass
class Cost:
    runs: int = 0
    wall: dict = field(default_factory=lambda: defaultdict(float))
    cpu: float = 0.0
    checker: float = 0.0
    untimed_checks: int = 0
    untimed_runs: int = 0

    def add(self, r):
        verdict = r["verdict"]
        if verdict == "sat_verified":
            bucket = "SAT"
        elif verdict in ("unsat_unchecked", "unsat_proof_verified", "unsat_proof_inconclusive"):
            bucket = "UNSAT"
        elif verdict == "timeout":
            bucket = "timeout"
        else:
            bucket = "other"  # includes cooperative UNKNOWNs and wrong answers
        self.runs += 1
        # process() errors carry Process::default(), not three measured zeroes.
        if verdict == "crash" and r["exit_code"] is None and r["signal"] is None:
            self.untimed_runs += 1
        else:
            self.wall[bucket] += seconds(r["wall_seconds"])
            self.cpu += seconds(r["user_seconds"]) + seconds(r["sys_seconds"])
        check = r["proof_check"]
        # Older logs used unsat_proof_failed for a missing file; neither form ran a checker.
        if check is not None and "trivial" not in check and check.get("error") != "proof file missing" and verdict != "unsat_proof_missing":
            if "wall_seconds" in check:
                self.checker += seconds(check["wall_seconds"])
            else:
                self.untimed_checks += 1


def seconds(value):
    if type(value) not in (int, float) or not math.isfinite(value) or value < 0:
        raise ValueError(f"invalid duration or timestamp: {value!r}")
    return value


def report(paths):
    costs = defaultdict(Cost)
    spans = []
    for path in paths:
        first, last, count = math.inf, -math.inf, 0
        with path.open() as rows:
            for count, line in enumerate(rows, 1):
                try:
                    r = json.loads(line)
                    if "race" in r:
                        raise ValueError("expected observed sat-bench run data, not a capped/cached race or replay")
                    solver = r["solver"]
                    costs[solver["name"], solver["sha256"], solver["command"]].add(r)
                    end = seconds(r["timestamp"])
                    first, last = min(first, end), max(last, end)
                except (KeyError, ValueError, TypeError) as exc:
                    raise ValueError(f"{path}:{count}: {exc}") from exc
        if not count:
            raise ValueError(f"{path}: empty input")
        spans.append((path, count, last - first))

    print("| Arm | Runs | SAT s | UNSAT s | Timeout s | Other s | Solver wall s | Solver CPU s | Checker wall s | Untimed runs / checks |")
    print("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
    for i, ((arm, _, _), c) in enumerate(sorted(costs.items()), 1):
        arm = arm.replace("|", "\\|")
        durations = [c.wall[k] for k in ("SAT", "UNSAT", "timeout", "other")]
        values = " | ".join(f"{v:.2f}" for v in [*durations, sum(durations), c.cpu, c.checker])
        print(f"| {i}. {arm} | {c.runs} | {values} | {c.untimed_runs} / {c.untimed_checks} |")
    print("\nArm identities (name / executable SHA-256 / command):")
    for i, (arm, sha, cmd) in enumerate(sorted(costs), 1):
        print(f"  {i}. {arm} / {sha} / {cmd}")
    print("\nFirst-to-last record completion spans (exclude startup and the first completion):")
    for path, count, span in spans:
        print(f"  {path}: {count} records, {span:.2f} s")
    print("\nSolver/checker wall seconds are measured subtotals of worker occupancy, not elapsed experiment time "
          "or PAR-2. Solver CPU excludes proof checking. Missing proofs never started a checker. Setup, "
          "canonicalization and harness-side model validation are not timed here.")


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("files", type=Path, nargs="+")
    args = ap.parse_args()
    # Reject aliases of the same file, including hard links. Separate files must be disjoint.
    try:
        ids = [(s.st_dev, s.st_ino) for path in args.files for s in [path.stat()]]
        if len(set(ids)) != len(ids):
            ap.error("the same input file was supplied more than once")
        report(args.files)
    except (OSError, ValueError) as exc:
        ap.exit(1, f"{exc}\n")


if __name__ == "__main__":
    main()
