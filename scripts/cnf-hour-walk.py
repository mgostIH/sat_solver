#!/usr/bin/python3 -S
"""Bounded single-process YalSAT front end; exec the unchanged host on a miss."""

import argparse
import os
import re
import signal
import stat
import subprocess
import sys
import time

SCAN_BYTES = 256 * 1024
FLIPS = 250_000
MEMS = 5_000_000
STAGE_SECONDS = 0.100
HEADER = re.compile(rb"p[ \t][ \t\r]*cnf[ \t\r]+([1-9][0-9]*)[ \t\r]+([1-9][0-9]*)")
LITERAL = re.compile(rb"0|-?[1-9][0-9]*")
MODEL_INT = re.compile(rb"[+-]?[0-9]+")


def eligible_formula(path):
    # Do not rendezvous with an existing FIFO before the host opens it.
    if not stat.S_ISREG(os.stat(path).st_mode):
        return None
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NONBLOCK), "rb") as source:
        info = os.fstat(source.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_size > SCAN_BYTES:
            return None
        data = source.read(SCAN_BYTES + 1)
    if len(data) > SCAN_BYTES:
        return None
    variables = declared = None
    width = None
    clauses, clause = [], []
    for line in data.split(b"\n"):
        line = line.strip(b" \t\r")
        if not line or line.startswith(b"c"):
            continue
        if b"\v" in line or b"\f" in line:
            return None
        if variables is None:
            header = HEADER.fullmatch(line)
            if not header:
                return None
            variables, declared = map(int, header.groups())
            if not 0 < variables <= 2_147_483_647 or declared < 1:
                return None
            continue
        for word in line.split():
            if not LITERAL.fullmatch(word):
                return None
            lit = int(word)
            if lit:
                clause.append(lit)
                if abs(lit) > variables or len(clause) > (width or 6):
                    return None
            else:
                if width is None:
                    width = len(clause)
                    if not 3 <= width <= 6:
                        return None
                if len(clause) != width:
                    return None
                clauses.append(clause)
                clause = []
    if clause or not clauses or len(clauses) != declared:
        return None
    return data, variables, clauses


def verified_witness(stdout, variables, clauses):
    model = {}
    sat = ended = False
    witness = []
    for line in stdout.splitlines():
        words = line.split()
        if not words:
            continue
        if words[0] == b"s":
            if sat or words != [b"s", b"SATISFIABLE"]:
                return None
            sat = True
        if words[0] != b"v":
            continue
        if ended or len(words) < 2:
            return None
        witness.append(b"v " + b" ".join(words[1:]))
        for word in words[1:]:
            if not MODEL_INT.fullmatch(word):
                return None
            try:
                lit = int(word)
            except ValueError:
                return None
            if ended or abs(lit) > variables:
                return None
            if lit == 0:
                ended = True
                continue
            var, positive = abs(lit), lit > 0
            if var in model and model[var] != positive:
                return None
            model[var] = positive
    if sat and ended and all(any(model.get(abs(lit)) == (lit > 0) for lit in c) for c in clauses):
        return b"s SATISFIABLE\n" + b"\n".join(witness) + b"\n"
    return None


def run_stage(formula, yalsat, seed):
    data, variables, clauses = formula
    env = {key: value for key, value in os.environ.items() if not key.startswith("yals")}
    start = time.monotonic_ns()
    cancelled = None
    can_interrupt = False

    def cancel(signum, _frame):
        nonlocal cancelled
        cancelled = signum
        # Popen may already have spawned but not yet returned a child handle.
        if can_interrupt:
            raise SystemExit(128 + signum)

    handlers = {sig: signal.signal(sig, cancel) for sig in (signal.SIGINT, signal.SIGTERM)}
    argv = [yalsat, "-v", "-", str(seed), str(FLIPS), str(MEMS)]
    try:
        with subprocess.Popen(
            argv, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        ) as child:
            try:
                can_interrupt = True
                if cancelled is not None:
                    raise SystemExit(128 + cancelled)
                stdout, stderr = child.communicate(data, timeout=STAGE_SECONDS)
                result = subprocess.CompletedProcess(argv, child.returncode, stdout, stderr)
            finally:
                can_interrupt = False
                if child.poll() is None:
                    child.kill()
                child.wait()
    except subprocess.TimeoutExpired:
        result, code = None, 2
    except OSError as error:
        print(f"c YalSAT launch error: {error}")
        result, code = None, 3
    finally:
        for sig, previous in handlers.items():
            signal.signal(sig, previous)
    if cancelled is not None:
        raise SystemExit(128 + cancelled)
    witness = None
    if result is not None:
        if result.returncode == 10:
            witness = verified_witness(result.stdout, variables, clauses)
            code = 5 if witness is not None else 4
        elif result.returncode == 0:
            code = 1
        elif result.returncode == 20:
            code = 6  # Ignore an UNSAT result, even from YalSAT preprocessing.
        else:
            code = 3
        for key, pattern in (
            ("front_flips", rb"(\d+) flips, "),
            ("front_mems", rb"mems limit \d+ after (\d+) mems reached"),
        ):
            match = re.search(pattern, result.stdout)
            if match:
                print(f"c {key} {int(match[1])}")
        if code in (3, 4):
            print(f"c YalSAT exit {result.returncode}; output tail "
                  f"{(result.stderr or result.stdout)[-300:]!r}")
    print(f"c front_stage_ms {(time.monotonic_ns() - start) / 1e6:.6f}")
    print(f"c front_stage {code}", flush=True)
    return witness


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", required=True)
    parser.add_argument("--yalsat", required=True)
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("input")
    parser.add_argument("proof", nargs="?")
    args = parser.parse_args()
    # Prefix the working directory without collapsing '..' across a symlink.
    cwd = os.getcwd()
    path = os.path.join(cwd, args.input) if args.input != "-" else "-"
    try:
        formula = eligible_formula(path) if path != "-" else None
    except (OSError, ValueError):
        formula = None
    if formula is None:
        print("c front_stage 0", flush=True)
    else:
        witness = run_stage(formula, args.yalsat, args.seed)
        if witness is not None:
            sys.stdout.buffer.write(witness)
            return 10
        del formula
    host = [args.host, "--seed", str(args.seed), path]
    if args.proof is not None:
        host.append(os.path.join(cwd, args.proof))
    os.execvp(args.host, host)


if __name__ == "__main__":
    raise SystemExit(main())
