#!/usr/bin/env -S uv run python
"""Verify the first 200 queries, including failed cores, independently of replay."""
import ctypes
import pathlib
import subprocess
import sys
import tempfile

trace, library, kissat, bench = map(pathlib.Path, sys.argv[1:5])
limit = int(sys.argv[5]) if len(sys.argv) > 5 else 200
lib = ctypes.CDLL(str(library.resolve()))
lib.ipasir_init.restype = ctypes.c_void_p
for name in ("ipasir_add", "ipasir_assume", "ipasir_val", "ipasir_failed"):
    getattr(lib, name).argtypes = [ctypes.c_void_p, ctypes.c_int]
for name in ("ipasir_solve", "ipasir_release"):
    getattr(lib, name).argtypes = [ctypes.c_void_p]
solver = lib.ipasir_init()
clauses, pending, assumptions = [], [], []
query, sat, unsat = 0, 0, 0
mode = False
try:
    for line in trace.read_text().splitlines():
        if not line.strip() or line.lstrip().startswith(("c", "p")):
            continue
        for token in line.split():
            if token == "a":
                assert not mode and not pending
                mode = True
                continue
            lit = int(token)
            if mode:
                if lit:
                    assumptions.append(lit)
                    lib.ipasir_assume(solver, lit)
                    continue
                query += 1
                result = lib.ipasir_solve(solver)
                if result == 10:
                    variables = {abs(x) for c in clauses for x in c} | {abs(x) for x in assumptions}
                    values = {v: lib.ipasir_val(solver, v) for v in variables}
                    def true(x):
                        return values[abs(x)] == x
                    assert all(any(true(x) for x in c) for c in clauses), query
                    assert all(true(x) for x in assumptions), query
                    sat += 1
                elif result == 20:
                    core = [x for x in assumptions if lib.ipasir_failed(solver, x)]
                    all_clauses = clauses + [[x] for x in core]
                    maximum = max((abs(x) for c in all_clauses for x in c), default=0)
                    with tempfile.TemporaryDirectory(prefix="ipasir-check-", dir="/tmp") as d:
                        cnf, proof = pathlib.Path(d) / "check.cnf", pathlib.Path(d) / "check.drat"
                        with cnf.open("w") as f:
                            f.write(f"p cnf {maximum} {len(all_clauses)}\n")
                            for clause in all_clauses:
                                f.write(" ".join(map(str, clause)) + " 0\n")
                        proc = subprocess.run([str(kissat.resolve()), "-q", str(cnf), str(proof)], stdout=subprocess.DEVNULL)
                        assert proc.returncode == 20, (query, proc.returncode)
                        subprocess.run([str(bench.resolve()), "check-proof", str(cnf), str(proof)], check=True, stdout=subprocess.DEVNULL)
                    unsat += 1
                else:
                    raise RuntimeError(f"query {query}: unknown result {result}")
                assumptions = []
                mode = False
                if query == limit:
                    print(f"verified={query} sat={sat} unsat={unsat}")
                    sys.exit(0)
            else:
                lib.ipasir_add(solver, lit)
                if lit:
                    pending.append(lit)
                else:
                    clauses.append(pending)
                    pending = []
    raise RuntimeError(f"only {query} queries; need {limit}")
finally:
    lib.ipasir_release(solver)
