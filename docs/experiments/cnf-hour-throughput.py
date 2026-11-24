"""One-worker trajectory check. Run CPU-pinned under the machine queue."""

import argparse
import csv
import hashlib
from itertools import product
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time


MANIFEST = Path(__file__).with_name("cnf-hour-throughput-inputs.tsv")
SEEDS = (11, 12, 13, 14, 1000)
FAMILIES = ("4c89e870", "829d75d6", "8d6d41e7", "246afd75")
ROLES = ("base", "new", "twin")
REPEATS = range(3)
HORIZON = 5000
EXIT_STATUS = {0: b"UNKNOWN", 10: b"SATISFIABLE", 20: b"UNSATISFIABLE"}
ENV = os.environ | {"LC_ALL": "C"}


def sha256(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def inputs(orders):
    with MANIFEST.open(newline="") as manifest:
        pins = list(csv.DictReader(manifest, delimiter="\t"))
    expected = set(product(SEEDS, FAMILIES))
    files = {}
    for pin in pins:
        seed, family = int(pin["seed"]), pin["family"]
        key = seed, family
        rel = pin["path"]
        digest = pin["sha256"]
        if key not in expected or key in files or not re.fullmatch(rf"s{seed}/{family}[0-9a-f]{{24}}\.cnf", rel):
            raise ValueError(f"unexpected throughput input pin {key}: {rel}")
        path = orders / rel
        if sha256(path) != digest:
            raise ValueError(f"{path}: does not match expected SHA-256 {digest}")
        files[key] = path, digest
    if set(files) != expected:
        raise ValueError(f"missing throughput input pins: {sorted(expected - files.keys())}")
    return files


def solver_command(binary, path):
    return [str(binary), "--conflicts", str(HORIZON), str(path)]


def trajectory(proc):
    lines = proc.stdout.splitlines()
    statuses = [line.split()[1:] for line in lines if line.startswith(b"s ")]
    counts = [line.split()[2:] for line in lines if line.split()[:2] == [b"c", b"conflicts"]]
    if proc.returncode not in EXIT_STATUS or statuses != [[EXIT_STATUS[proc.returncode]]]:
        raise ValueError(f"unrecognized solver outcome: exit {proc.returncode}, status {statuses}, stderr {proc.stderr!r}")
    if len(counts) != 1 or len(counts[0]) != 1 or not counts[0][0].isdigit():
        raise ValueError(f"missing, malformed or duplicate conflict count: {counts}")
    conflicts = int(counts[0][0])
    if proc.returncode == 0 and conflicts < HORIZON:
        raise ValueError(f"UNKNOWN after {conflicts} conflicts, short of registered {HORIZON}")
    deterministic = [line for line in lines if b"_seconds" not in line and b"queries_per_second" not in line]
    return dict(conflicts=conflicts, trace=hashlib.sha256(b"\n".join(deterministic)).hexdigest(),
                rc=proc.returncode)


def replay(history, files, arms, hashes, out):
    """One untimed launch per binary/input, matching every historical repeat and twin."""
    expected = set(product(SEEDS, FAMILIES, REPEATS, ROLES))
    seen = set()
    traces = {}
    with history.open() as file:
        for line in file:
            row = json.loads(line)
            key = row["seed"], row["family"]
            cell = *key, row["rep"], row["arm"]
            if cell not in expected or cell in seen:
                raise ValueError(f"{history}: unexpected or duplicate cell {cell}")
            seen.add(cell)
            path, digest = files[key]
            binary = arms[row["arm"]]
            if row["input_sha256"] != digest or row["binary_sha256"] != hashes[binary]:
                raise ValueError(f"{history}: wrong binary or input digest for {cell}")
            trace = row["trace"], row["rc"]
            if traces.setdefault((*key, binary), trace) != trace:
                raise ValueError(f"{history}: divergent repeats for {path} with {binary}")
    if seen != expected:
        raise ValueError(f"{history}: missing {len(expected - seen)} historical cells")
    with out.open("x") as dest:
        for (seed, family, binary), wanted in traces.items():
            path, digest = files[seed, family]
            proc = subprocess.run(["taskset", "-c", "15", *solver_command(binary, path)],
                                  capture_output=True, env=ENV)
            check = trajectory(proc)
            if (check["trace"], check["rc"]) != wanted:
                raise ValueError(f"{history}: trace mismatch for {path} with {binary}: {check}")
            print(json.dumps(dict(seed=seed, family=family, input_path=path.name,
                                  input_sha256=digest, binary_sha256=hashes[binary], **check)),
                  file=dest, flush=True)


def timed(files, arms, hashes, out):
    with out.open("x") as dest, tempfile.TemporaryDirectory(dir=out.parent) as tmp:
        counts = Path(tmp) / "perf.csv"
        for copy, seed in enumerate(SEEDS):
            for family, stem in enumerate(FAMILIES):
                path, digest = files[seed, stem]
                for rep in REPEATS:
                    for j in range(len(ROLES)):
                        arm = ROLES[(j + rep + copy + family) % len(ROLES)]
                        binary = arms[arm]
                        cmd = ["taskset", "-c", "15", "perf", "stat", "--no-big-num", "-x", ";", "-o", str(counts),
                               "-e", "cycles:u,instructions:u,duration_time", "--", *solver_command(binary, path)]
                        begin = time.monotonic()
                        proc = subprocess.run(cmd, capture_output=True, env=ENV)
                        driver_s = time.monotonic() - begin
                        check = trajectory(proc)
                        metrics = {}
                        for line in counts.read_text().splitlines():
                            fields = line.split(";")
                            if len(fields) >= 3 and fields[2] in {"cycles:u", "instructions:u", "duration_time"}:
                                metrics[fields[2]] = int(fields[0])
                        if len(metrics) != 3:
                            raise ValueError(counts.read_text())
                        print(json.dumps(dict(seed=seed, family=stem, input_path=path.name, input_sha256=digest,
                                              rep=rep, arm=arm, binary_sha256=hashes[binary], driver_s=driver_s,
                                              **metrics, **check)), file=dest, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("base", type=Path)
    parser.add_argument("orders", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--replay", type=Path, metavar="HISTORY",
                        help="verify historical traces and attained conflicts, without collecting perf timings")
    args = parser.parse_args()
    files = inputs(args.orders.resolve(strict=True))
    base, new = args.base.resolve(strict=True), args.candidate.resolve(strict=True)
    arms = {"base": base, "new": new, "twin": base}
    hashes = {path: sha256(path) for path in {base, new}}
    if args.replay:
        replay(args.replay, files, arms, hashes, args.out)
    else:
        timed(files, arms, hashes, args.out)

if __name__ == '__main__':
    main()
