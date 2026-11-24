# /// script
# requires-python = ">=3.11"
# dependencies = ["z3-solver==4.16.0.0"]
# ///
"""Exercise the opt-in native pass, with independent evidence from unmodified single-check inputs."""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def cases():
    # name, width, index/value facts, chosen address, required byte, verdict, implication count
    run = [(k, 7) for k in range(4, 12)]
    for i in (3, 4, 7, 8, 11, 12):
        yield f'cross-sign-{i}', 4, run, i, 6, 'unsat' if 4 <= i <= 11 else 'sat', 1
    yield 'hole', 4, [(k, 7) for k in range(9) if k != 4], 4, 6, 'sat', 0
    yield 'duplicate-not-a-cell', 4, [(k, 7) for k in [0, 1, 2, 3, 4, 5, 6, 6]], 7, 6, 'sat', 0
    yield 'adjacent-values', 4, [(k, 7 if k < 8 else 6) for k in range(16)], 8, 6, 'sat', 2
    yield 'conflicting-pins', 4, run + [(6, 9)], 8, 7, 'unsat', 0
    start = 2**64 - 8
    for address, verdict in ((0, 'sat'), (start, 'unsat'), (2**64 - 1, 'unsat')):
        yield f'max64-{address}', 64, [(k, 7) for k in range(start, start + 8)], address, 6, verdict, 1
    yield 'shadow', 4, run, 7, 6, 'sat', 0
    yield 'guarded', 4, run, 7, 6, 'sat', 0
    yield 'store', 4, run, 7, 6, 'sat', 0
    yield 'core-request', 4, run, 7, 6, 'unsat', 0


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('solver', type=Path)
    args = ap.parse_args()
    checker = Path(__file__).with_name('typed-check.py')
    env = os.environ | {'TYPED_MEMORY_RANGES': '1'}
    with tempfile.TemporaryDirectory() as tmp:
        file, out = Path(tmp) / 'test.smt2', Path(tmp) / 'model'
        for name, width, facts, index, byte, verdict, count in cases():
            sort = f'(_ BitVec {width})'
            arr = f'(Array {sort} (_ BitVec 8))'
            lines = ['(set-logic QF_ABV)', f'(declare-const a {arr})', f'(declare-const i {sort})']
            subject = '(select a i)'
            if name == 'shadow':
                lines.append(f'(declare-const b {arr})')
                subject = '(let ((a b)) (select a i))'
            if name == 'store':
                subject = '(select (store a i #x06) i)'
            if name == 'guarded':
                lines.extend(['(declare-const guard Bool)', '(assert (not guard))'])
            for n, (k, v) in enumerate(facts):
                operands = [f'(select a (_ bv{k} {width}))', f'(_ bv{v} 8)']
                if n % 2:
                    operands.reverse()
                eq = f'(= {" ".join(operands)})'
                lines.append(f'(assert {"(=> guard " + eq + ")" if name == "guarded" else eq})')
            lines.extend([f'(assert (= i (_ bv{index} {width})))', f'(assert (= {subject} (_ bv{byte} 8)))', '(check-sat)'])
            file.write_text('\n'.join(lines) + '\n')
            flags = ['--produce-unsat-cores'] if name == 'core-request' else []
            run = subprocess.run([args.solver.resolve(), '--print-model', *flags, file], env=env, capture_output=True, check=True)
            assert run.stdout.splitlines()[0].decode() == verdict, (name, run.stdout)
            assert sum(map(int, re.findall(rb'implications=(\d+)', run.stderr))) == count, (name, run.stderr)
            if name == 'core-request':
                assert b'typed-memory begin' not in run.stderr
            out.write_bytes(run.stdout)
            cmd = [sys.executable, checker, verdict, file] + ([out] if verdict == 'sat' else [])
            record = json.loads(subprocess.check_output(cmd))
            expected = 'source_sat_verified' if verdict == 'sat' else 'clausal_unsat_verified'
            assert record['status'] == expected, (name, record)
            print(name, verdict, count, expected, flush=True)


if __name__ == '__main__':
    main()
