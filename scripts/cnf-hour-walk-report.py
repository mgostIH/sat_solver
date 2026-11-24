#!/usr/bin/env python3
"""Summarize complete, paired sat-bench JSONL and optionally write compact per-run TSV."""

import argparse
import csv
import json
from collections import Counter, defaultdict
from pathlib import Path
from statistics import median

ARMS = ("host", "no-builtins", "kissat", "front")
SAT = "sat_verified"
STAGES = ("skip", "work", "wall", "error", "reject", "hit", "ignored-unsat")


def sat_time(row):
    cap = row["timeout_seconds"]
    return min(cap, row["wall_seconds"]) if row["verdict"] == SAT else cap


def ms_median(rows, name, factor=1):
    values = [value * factor for row in rows if (value := row.get(name)) is not None]
    return f"{median(values):.2f}" if values else "-"


def wall(row):
    return row["wall_seconds"]


def cpu(row):
    return row["user_seconds"] + row["sys_seconds"]


def stats(row):
    return row.get("solver_stats", {})


def write_tsv(path, families):
    with path.open("w", newline="") as f:
        w = csv.writer(f, delimiter="\t", lineterminator="\n")
        w.writerow(("family", "input", "sha256", "seed", "arm", "verdict", "wall_s", "user_s", "sys_s",
                    "exit", "signal", "front_stage", "front_ms", "front_flips", "front_mems", "work_ticks",
                    "conflicts", "host_walk_flips", "host_lucky_wins", "error", "warnings"))
        for family, blocks in sorted(families.items()):
            for (_, seed), block in sorted(blocks.items()):
                for arm in ARMS:
                    row = block[arm]
                    s = stats(row)
                    lucky = [v for k, v in s.items() if k.startswith("lucky_") and v is not None]
                    inst = row["instance"]
                    w.writerow((family, Path(inst["path"]).name, inst["sha256"], seed, arm, row["verdict"],
                                f"{wall(row):.9f}", row["user_seconds"], row["sys_seconds"],
                                row["exit_code"], row["signal"], s.get("front_stage"), s.get("front_stage_ms"),
                                s.get("front_flips"), s.get("front_mems"), row.get("work_ticks"),
                                s.get("conflicts"), s.get("walk_flips"), sum(lucky) if lucky else None,
                                row["error"], "; ".join(inst["warnings"])))


def summarize(family, blocks):
    base = [b["host"] for b in blocks.values()]
    base_cap = sum(map(sat_time, base))
    print(f"\n{family}: {len(blocks)} matched input/seed blocks")
    print("arm  verdict(counts)  new/lost vs host  SAT median ms  both-SAT med(base/arm)  capped SAT s  capped speedup  wall s  child CPU s")
    for arm in ARMS:
        rows = [b[arm] for b in blocks.values()]
        v = Counter(r["verdict"] for r in rows)
        new = sum(l["verdict"] != SAT and r["verdict"] == SAT for l, r in zip(base, rows))
        lost = sum(l["verdict"] == SAT and r["verdict"] != SAT for l, r in zip(base, rows))
        both_ratios = [wall(l) / wall(r) for l, r in zip(base, rows) if l["verdict"] == r["verdict"] == SAT and wall(r)]
        both = f"{median(both_ratios):.3f}" if both_ratios else "-"
        sat_ms = ms_median([r for r in rows if r["verdict"] == SAT], "wall_seconds", 1e3)
        capped = sum(map(sat_time, rows))
        verdicts = ",".join(f"{label}={n}" for label, n in sorted(v.items()))
        print(f"{arm}  {verdicts}  {new}/{lost}  {sat_ms}  {both}  {capped:.4f}  {base_cap / capped:.3f}  "
              f"{sum(map(wall, rows)):.4f}  {sum(map(cpu, rows)):.4f}")
    front = [stats(b["front"]) for b in blocks.values()]
    stages = Counter(s.get("front_stage") for s in front)
    print("  stages: " + ", ".join(f"{STAGES[i] if i is not None else 'missing'}={n}"
                                   for i, n in stages.most_common()))
    print(f"  stage elapsed sum: {sum(s.get('front_stage_ms') or 0 for s in front):.2f} ms")
    for i, label in enumerate(STAGES[1:], 1):
        if i in stages:
            rows = [s for s in front if s.get("front_stage") == i]
            print(f"  {label}: p50 {ms_median(rows, 'front_stage_ms')} ms / "
                  f"{ms_median(rows, 'front_flips')} flips / {ms_median(rows, 'front_mems')} mems")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("jsonl", type=Path)
    parser.add_argument("--compact", type=Path)
    parser.add_argument("--family", help="override parent-folder grouping for anonymized panels")
    parser.add_argument("--instances", type=int, required=True)
    parser.add_argument("--repeats", type=int, default=3)
    args = parser.parse_args()
    families = defaultdict(lambda: defaultdict(dict))
    identities = {}
    input_hashes = {}
    with args.jsonl.open() as handle:
        for line in handle:
            row = json.loads(line)
            inst = row["instance"]
            if input_hashes.setdefault(inst["path"], inst["sha256"]) != inst["sha256"]:
                raise ValueError(f"input digest changed within run: {inst['path']}")
            key = inst["path"], row["repeat"]
            family = args.family or Path(inst["path"]).parent.name
            block = families[family][key]
            arm = row["solver"]["name"]
            if row["jobs"] != 1 or row["timeout_seconds"] != 2 or row["tick_limit"] is not None:
                raise ValueError(f"unexpected run budget: {key} {arm}")
            solver = row["solver"]
            identity = solver["command"], solver["executable"], solver["sha256"]
            if identities.setdefault(arm, identity) != identity:
                raise ValueError(f"solver identity changed within run: {key} {arm}")
            if arm in block:
                raise ValueError(f"duplicate row: {key} {arm}")
            block[arm] = row
    all_blocks = {key: block for blocks in families.values() for key, block in blocks.items()}
    seeds = defaultdict(set)
    for (path, seed), block in all_blocks.items():
        seeds[path].add(seed)
        if set(block) != set(ARMS):
            raise ValueError(f"unpaired rows: {path} seed {seed}")
    if len(seeds) != args.instances or any(s != set(range(args.repeats)) for s in seeds.values()):
        raise ValueError("incomplete cohort")
    if args.compact:
        write_tsv(args.compact, families)
    summarize("TOTAL", all_blocks)
    if len(families) > 1:
        for family in sorted(families):
            summarize(family, families[family])


if __name__ == "__main__":
    main()
