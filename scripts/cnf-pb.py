#!/usr/bin/env python3
"""Produce an optional VeriPB proof over the original DIMACS. This is not a DRAT verdict."""

import argparse
import os
from pathlib import Path
import signal
import sys

from cnf_evidence import Budget, Miss, PROOF_BYTES, PROOF_STEPS, SCAN_WORK, input_path, read_cnf, staged_proof
from cnf_linear import find
from cnf_modular import component


def certificate(clauses, support, stream):
    # VeriPB's CNF input IDs are one-based, in original clause order. Never
    # use an assumed rectangular matrix or renumber variables in the file.
    ids = {tuple(sorted(c)): str(i) for i, c in enumerate(clauses, 1)}
    nbytes = lines = 0

    def line(text):
        nonlocal nbytes, lines
        record = (text + '\n').encode('ascii')
        nbytes += len(record)
        lines += 1
        if nbytes > PROOF_BYTES or lines > PROOF_STEPS:
            raise Miss('pb-proof-cap')
        stream.write(record)

    line('pseudo-Boolean proof version 3.0')
    line(f'f {len(clauses)};')
    lower, upper = [], []
    for i, (row, sign) in enumerate(support):
        alo = ids[row]
        if len(row) == 1:
            lit = row[0]
            amo = f'@u{i}'
            line(f'{amo} rup 1 {"~" if lit > 0 else ""}x{abs(lit)} >= 0;')
        else:
            amo = ids[tuple(sorted((-row[0], -row[1])))]
        for k, new in enumerate(row[2:], 2):
            # (k-1) * AMO(k) + k pairwise AMOs, divided by k, gives AMO(k+1).
            pairs = ''.join(' ' + ids[tuple(sorted((-x, -new)))] + ' +' for x in row[:k])
            tag = f'@a{i}_{k}'
            line(f'{tag} pol {amo} {k - 1} *{pairs} {k} d;')
            amo = tag
        lower.append(alo if sign == 1 else amo)
        upper.append(amo if sign == 1 else alo)
    for name, bounds in (('@lo', lower), ('@hi', upper)):
        # Same integer expression bounded from opposite sides. Its coefficients
        # are multiples of three but its constant isn't; division rounds inward.
        expression = bounds[0] + ''.join(f' {idx} +' for idx in bounds[1:])
        line(f'{name} pol {expression} 3 d;')
    line('@bad pol @lo @hi +;')
    line('output NONE;')
    line('conclusion UNSAT : @bad;')
    line('end pseudo-Boolean proof;')
    return lines, nbytes


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--linear', action='store_true', help='recover arbitrary signed exact-one dependencies')
    parser.add_argument('input', type=Path)
    parser.add_argument('proof', type=Path)
    args = parser.parse_args()
    if os.path.lexists(args.proof):
        parser.error('proof destination must be fresh')
    def cancel(signum, _frame):
        raise SystemExit(128 + signum)
    signal.signal(signal.SIGTERM, cancel)
    try:
        _, clauses = read_cnf(input_path(args.input))
        budget = Budget(SCAN_WORK, 'scan-work-cap')
        if args.linear:
            support, _ = find(clauses, budget)
        else:
            rows, _, colors, vertices = component(clauses, budget)
            support = [(rows[i], colors[i]) for i in vertices]
        with staged_proof(args.proof, '.pb-') as stream:
            lines, size = certificate(clauses, support, stream)
    except (Miss, OSError) as why:
        print(f'no certificate: {why}', file=sys.stderr)
        return 2
    print(f'generated {lines} lines, {size} bytes; verify with veripb --cnf INPUT PROOF')
    return 0


if __name__ == '__main__':
    sys.exit(main())
