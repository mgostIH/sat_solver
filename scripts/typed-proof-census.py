#!/usr/bin/env python3
"""Record a one-process-at-a-time native discovery census; never open transfer rows."""

import argparse
from collections import Counter
import csv
import hashlib
import json
from pathlib import Path
import re
import subprocess
import time


BITWUZLA_SHA = "e9eff4f5a1d31d68100688ef235b65046b514f0ebd5dc14c359e633e59ac1dde"
LEX = re.compile(rb';[^\r\n]*|"(?:""|[^"])*"|\|[^|]*\||[()]|[^\s();"|]+')
BV_OPS = set(b"""bvnot bvand bvor bvxor bvnand bvnor bvxnor bvcomp
    bvadd bvsub bvmul bvneg bvudiv bvsdiv bvurem bvsrem bvsmod
    bvshl bvlshr bvashr bvult bvule bvugt bvuge bvslt bvsle bvsgt bvsge
    concat extract repeat zero_extend sign_extend rotate_left rotate_right
    bvredor bvredand bvuaddo bvsaddo bvusubo bvssubo bvumulo bvsmulo bvsdivo bvnego""".split())
BOOL_OPS = set(b"and or xor not => ite = distinct".split())
STATUS = re.compile(rb"^(sat|unsat|unknown)\r?$", re.MULTILINE)
STAT = re.compile(rb"^([A-Za-z0-9_.:/-]+): ([^\r\n]*)", re.MULTILINE)


def syntax(data):
    commands, bv_ops, bool_ops, bv_sort_widths = Counter(), Counter(), Counter(), Counter()
    logic = []
    depth = 0
    ante, previous = b"", b""
    for match in LEX.finditer(data):
        token = match.group()
        if token.startswith(b";"):
            continue
        if token == b"(":
            depth += 1
        elif token == b")":
            depth -= 1
        else:
            if previous == b"(":
                if depth == 1:
                    commands[token.decode()] += 1
                elif token in BV_OPS:
                    bv_ops[token.decode()] += 1
                elif token in BOOL_OPS:
                    bool_ops[token.decode()] += 1
            elif (ante, previous) == (b"(", b"_") and token in BV_OPS:
                bv_ops[token.decode()] += 1
            elif (ante, previous) == (b"(", b"set-logic") and depth == 1:
                logic.append(token.decode())
            elif (ante, previous) == (b"_", b"BitVec") and token.isdigit():
                bv_sort_widths[token.decode()] += 1
        ante, previous = previous, token
    return dict(logic=logic, commands=commands, bv_ops=bv_ops, bool_ops=bool_ops,
                bv_sort_widths=bv_sort_widths)


def run(binary, path, raw):
    command = [str(binary), "--stats", "--print-model", "-t", "5000", str(path)]
    start = time.perf_counter_ns()
    proc = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    external_timeout = False
    try:
        stdout, stderr = proc.communicate(timeout=10)
    except subprocess.TimeoutExpired:
        external_timeout = True
        proc.kill()
        stdout, stderr = proc.communicate()
    wall_ms = (time.perf_counter_ns() - start) / 1e6

    raw.parent.mkdir(parents=True, exist_ok=True)
    for stream, data in (("stdout", stdout), ("stderr", stderr)):
        raw.with_suffix(f".smt2.{stream}").write_bytes(data)
    statuses = [item.decode() for item in STATUS.findall(stdout)]
    stats = {k.decode(): v.decode(errors="replace") for k, v in STAT.findall(stdout + b"\n" + stderr)}
    if external_timeout:
        status = "timeout_external"
    elif proc.returncode != 0:
        status = "solver_error"
    elif "unknown" in statuses and wall_ms >= 4950:
        status = "timeout_native"
    elif len(statuses) != 1:
        status = "invalid_status_stream"
    else:
        status = {"sat": "sat_unchecked", "unsat": "unsat_unchecked", "unknown": "unknown"}[statuses[0]]
    return dict(status=status, solver_statuses=statuses, returncode=proc.returncode,
                wall_ms=round(wall_ms, 3), beyond_5s=wall_ms > 5000, statistics=stats,
                stdout_sha256=hashlib.sha256(stdout).hexdigest(),
                stderr_sha256=hashlib.sha256(stderr).hexdigest())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("root", type=Path)
    parser.add_argument("raw", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve()
    if hashlib.file_digest(binary.open("rb"), "sha256").hexdigest() != BITWUZLA_SHA:
        parser.error("wrong native Bitwuzla SHA-256")
    with args.manifest.open(newline="") as stream:
        for row in csv.DictReader(stream, delimiter="\t"):
            if row["split"] != "discovery":
                continue
            path = args.root / row["path"]
            data = path.read_bytes()
            if hashlib.sha256(data).hexdigest() != row["sha256"]:
                parser.error(f"input SHA-256 mismatch: {path}")
            row.update(input_bytes=len(data), **syntax(data))
            if (row["logic"] == ["QF_BV"] and row["commands"]["check-sat"] == 1
                    and not row["commands"].keys() & {"push", "pop", "reset", "reset-assertions", "check-sat-assuming"}):
                row.update(run(binary, path, args.raw / row["path"]))
            else:
                row.update(status="not_single_check_qf_bv", wall_ms=None)
            print(json.dumps(row, sort_keys=True), flush=True)


if __name__ == "__main__":
    main()
