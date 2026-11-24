#!/usr/bin/env python3
"""Forward a pure-XOR expert result or exec the original DIMACS host.

Invoke via cnf-hour-dense-route --portfolio. The explicitly supplied probe
checks its SAT witness on the original CNF and emits DRAT for UNSAT. This
wrapper stages DRAT, never treats routing as evidence, and relies on the
caller to independently verify the final result.
"""

import os
from pathlib import Path
import signal
import stat
import subprocess
import sys
import tempfile

def expert(probe, pgbps, cnf, proof, expected):
    parent = Path(proof).parent.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix=".xor-", dir=parent) as tmp:
        staged = Path(tmp) / "candidate.drat"
        run = subprocess.run([sys.executable, probe, pgbps, cnf, staged],
                             env=os.environ | {"TMPDIR": tmp}, capture_output=True)
        lines = run.stdout.splitlines()
        statuses = [line for line in lines if line.startswith(b"s ")]
        model = any(line.startswith(b"v ") for line in lines)
        if (expected == "SAT" and run.returncode == 10 and statuses == [b"s SATISFIABLE"]
                and model and not os.path.lexists(staged)):
            return run.stdout, 10
        if (expected == "UNSAT" and run.returncode == 20 and statuses == [b"s UNSATISFIABLE"]
                and not model):
            info = staged.lstat()
            if stat.S_ISREG(info.st_mode) and info.st_size:
                os.link(staged, proof, follow_symlinks=False)
                return run.stdout, 20
    return None


def fresh(path):
    try:
        os.lstat(path)
    except FileNotFoundError:
        return True
    except OSError:
        pass
    return False


def cancel(signum, _frame):
    raise SystemExit(128 + signum)


def main(argv):
    if len(argv) != 6 or not all(path.startswith("/") for path in argv[:5]) or argv[5] not in {"SAT", "UNSAT"}:
        print("usage: cnf-xor.py ABS_PROBE ABS_PGPBS_SRC ABS_HOST ABS_INPUT ABS_PROOF SAT|UNSAT", file=sys.stderr)
        return 2
    probe, pgbps, host, cnf, proof, expected = argv
    if not fresh(proof):
        print("XOR driver requires a fresh proof destination", file=sys.stderr)
        return 2
    # The outer timeout signals the entire solver process group. Unwind our
    # private stage even if the probe dies without unwinding its own tempdir.
    signal.signal(signal.SIGTERM, cancel)
    try:
        result = expert(probe, pgbps, cnf, proof, expected)
    except OSError:
        result = None
    if result is None:
        if not fresh(proof):
            print("proof destination appeared before XOR fallback", file=sys.stderr)
            return 2
        print("c xor_route_accepted 0", flush=True)
        os.execv(host, [host, cnf, proof])
    output, exit_code = result
    print("c xor_route_accepted 1", flush=True)
    sys.stdout.buffer.write(output)
    return exit_code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
