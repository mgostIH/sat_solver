#!/usr/bin/env python3
"""Generate native CNFs for Hall certification and the balanced-model panel."""

import argparse
from collections import defaultdict
from itertools import combinations, product
from pathlib import Path
import runpy


def clauses_for(rows, exact_rows=False, exact_columns=False):
    columns = defaultdict(list)
    clauses = [tuple(row.values()) for row in rows.values()]
    for row in rows.values():
        for j, lit in row.items():
            columns[j].append(lit)
        if exact_rows:
            clauses.extend((-a, -b) for a, b in combinations(row.values(), 2))
    for column in columns.values():
        if exact_columns:
            clauses.append(tuple(column))
        clauses.extend((-a, -b) for a, b in combinations(column, 2))
    return clauses, columns


def write(path, clauses, nvars=None):
    if nvars is None:
        nvars = max((abs(x) for clause in clauses for x in clause), default=0)
    text = [f'p cnf {nvars} {len(clauses)}\n']
    text.extend(' '.join(map(str, (*clause, 0))) + '\n' for clause in clauses)
    path.write_text(''.join(text), encoding='ascii')


def balanced(out):
    cycle = {i: {i: 2*i + 1, (i+1) % 8: 2*i + 2} for i in range(8)}
    write(out / 'balanced-sparse.cnf', clauses_for(cycle, exact_rows=True)[0])
    grid = {}
    edge = 0
    for i in range(8):
        for j in range(8):
            if (i + j) % 2:
                continue
            row = grid[i*8 + j] = {}
            for r, c in ((i+1, j), (i, j+1), (i-1, j), (i, j-1)):
                if 0 <= r < 8 and 0 <= c < 8:
                    edge += 1
                    row[r*8 + c] = edge
    write(out / 'balanced-domino.cnf', clauses_for(grid, exact_rows=True, exact_columns=True)[0])


def degenerates(out):
    dense = clauses_for({i: {0: 2*i + 1, 1: 2*i + 2} for i in range(3)})[0]
    write(out / 'empty.cnf', [()])
    write(out / 'units.cnf', [(1,), (2,), (-1, -2)], nvars=30)
    write(out / 'strict-subset.cnf', dense + [(7, 8)], nvars=31)
    write(out / 'dark-subset.cnf', [tuple(-x for x in c) for c in dense] + [(-7, -8)], nvars=31)
    write(out / 'signed.cnf', [tuple(-x if abs(x) in {1, 4, 6} else x for x in c) for c in dense])
    write(out / 'noise.cnf', dense + [dense[0], (9, -9), (9, 9), (-7, -7, -8)], nvars=40)
    write(out / 'capacity-one-pair-missing.cnf', [c for c in dense if c != (-1, -3)])
    write(out / 'overlap-trap.cnf', [(1, 2), (1, 3), (1, 4), (-2, -3), (-2, -4), (-3, -4)])
    shifted = [tuple((abs(x) + 4) * (1 if x > 0 else -1) for x in c) for c in dense]
    parallel = [(1, 2), (3, 4)] + list(combinations((-1, -2, -3, -4), 2))
    write(out / 'parallel-component.cnf', parallel + shifted)
    extra = (10, 11, 12, 13)
    force_mixed_model = [tuple(-v if bit else v for v, bit in zip(extra, assignment, strict=True))
                         for assignment in product((False, True), repeat=4)
                         if assignment != (True, True, False, False)]
    write(out / 'extra-constraint.cnf', [(1, 2), (3, 4), (-1, -3), (-2, -4)] + force_mixed_model)
    split = ['c not a header: p cnf 100 1\n', f'p cnf 600 {len(dense)}\n', '1\n',
             'c middle of clause\n', '2 0 3 4 0 5 6 0\n']
    split.extend(' '.join(map(str, (*c, 0))) + '\n' for c in dense[3:])
    (out / 'split.cnf').write_text(''.join(split), encoding='ascii')
    (out / 'noncanonical.cnf').write_text('p cnf 2 2\n01 0\n-1 0\n', encoding='ascii')

    # Force the (row 3, hole 0) pivot, with both expanded forms, reused and
    # missing cells, an unchanged capacity, and a header beyond observed IDs.
    rows = {0: {0: 1, 2: 2}, 1: {0: 3, 1: 4}, 2: {1: 5, 2: 6},
            3: {0: 7, 1: 8}, 4: {1: 9, 3: 10}}
    original, columns = clauses_for(rows)
    by_row = {j: {i: row[j] for i, row in rows.items() if j in row} for j in columns}
    write(out / 'forced-sparse.cnf', original, nvars=37)
    hall = runpy.run_path(str(Path(__file__).with_name('cnf-hall.py')))
    budget = hall['Budget'](2000, 'fixture-cap')
    with (out / 'forced-sparse.drat').open('wb') as stream:
        proof = hall['Proof'](stream, 37)
        assert not hall['contract'](rows, by_row, 3, 0, proof, budget)
        assert rows == {0: {2: 2, 1: 38}, 1: {1: 39}, 2: {1: 5, 2: 6}, 4: {1: 9, 3: 10}}
        hall['emit'](rows, {0: 2, 1: 1, 4: 3}, proof, budget)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    balanced(args.output)
    degenerates(args.output)


if __name__ == '__main__':
    main()
