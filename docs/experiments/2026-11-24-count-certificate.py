#!/usr/bin/env python3
"""Check clausal/AMO translation and generate sparse-PHP PB or DRAT certificates."""

import argparse
from collections import Counter
import itertools
from pathlib import Path
import re


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def read_cnf(path):
    header = None
    clauses = []
    clause = []
    for line in path.read_text().splitlines():
        tokens = line.split()
        if not tokens or tokens[0] == 'c':
            continue
        if tokens[0] == 'p':
            require(header is None and len(tokens) == 4 and tokens[1] == 'cnf', 'bad CNF header')
            header = tuple(map(int, tokens[2:]))
            require(all(n >= 0 for n in header), 'negative CNF header count')
            continue
        require(header is not None, 'missing CNF header')
        for lit in map(int, tokens):
            if lit:
                require(abs(lit) <= header[0], 'variable outside CNF header')
                clause.append(lit)
            else:
                require(len({abs(x) for x in clause}) == len(clause), 'repeated CNF variable')
                clauses.append(tuple(clause))
                clause = []
    require(header is not None and not clause and len(clauses) == header[1], 'invalid CNF framing/count')
    return header[0], clauses


def clause_constraint(clause):
    return tuple(sorted(clause)), 1 - sum(x < 0 for x in clause)


def write_clausal_opb(nvars, clauses, out):
    out.write(f'* #variable= {nvars} #constraint= {len(clauses)}\n')
    for clause in clauses:
        _, rhs = clause_constraint(clause)
        terms = ' '.join(f'{"+1" if lit > 0 else "-1"} x{abs(lit)}' for lit in clause)
        out.write(f'{terms} >= {rhs} ;\n')


def check_opb(nvars, clauses, opb):
    """Read both concrete representations; do not trust the grouping scan or its metadata."""
    with opb.open() as f:
        header = re.fullmatch(
            r'\* #variable= (\d+) #constraint= (\d+)(?: #equal= 0 intsize= [1-9]\d*)?\s*', f.readline())
        require(header is not None and int(header[1]) == nvars, 'invalid OPB header/domain')
        pending = Counter(map(clause_constraint, clauses))
        groups = 0
        count = 0
        for line in f:
            count += 1
            tokens = line.split()
            require(len(tokens) >= 3 and len(tokens) % 2 == 1 and tokens[-3] == '>=' and tokens[-1] == ';'
                    and re.fullmatch(r'-?\d+', tokens[-2]), 'invalid OPB constraint')
            literals = []
            for c, v in zip(tokens[:-3:2], tokens[1:-3:2], strict=True):
                require(c in ('+1', '-1') and re.fullmatch(r'x[1-9]\d*', v), 'invalid OPB literal')
                var = int(v[1:])
                require(var <= nvars, 'variable outside OPB header')
                literals.append(var if c == '+1' else -var)
            require(len(set(map(abs, literals))) == len(literals), 'repeated OPB variable')
            rhs = int(tokens[-2])
            if len(literals) >= 3 and all(x < 0 for x in literals) and rhs == -1:
                groups += 1
                # On Boolean variables, sum(x) <= 1 iff each pair has sum <= 1.
                atomics = ((pair, -1) for pair in itertools.combinations(sorted(literals), 2))
            else:
                require(rhs == 1 - sum(x < 0 for x in literals), 'unexpected OPB constraint')
                atomics = [(tuple(sorted(literals)), rhs)]
            for atom in atomics:
                # Duplicate binary clauses are semantically redundant, but disallow
                # dropping even those here: this verifies an exact multiset cover.
                require(pending[atom] > 0, f'extra OPB clause after expansion: {atom}')
                pending[atom] -= 1
        require(count == int(header[2]) and not any(pending.values()), 'missing OPB clauses or bad count')
    print(f'TRANSLATION VERIFIED: {len(clauses)} CNF clauses, {count} OPB constraints, {groups} AMOs')


def sparse_php(nvars, clauses):
    """Recover the matrix, then demand all necessary original ALOs and AMOs."""
    rows = [clause for clause in clauses if clause and all(x > 0 for x in clause)]
    holes = len(rows) - 1
    require(holes > 0 and nvars == len(rows) * holes, 'not the expected sparse-PHP matrix')
    matrix = []
    missing = []
    for i, row in enumerate(rows):
        require(all((x - 1) // holes == i for x in row), f'bad pigeon clause {i + 1}')
        matrix.append(list(range(i * holes + 1, (i + 1) * holes + 1)))
        missing.extend(x for x in matrix[-1] if x not in row)
    pairs = {tuple(sorted(-x for x in clause)) for clause in clauses if len(clause) == 2 and max(clause) < 0}
    supported = 0
    for column in zip(*matrix, strict=True):
        for a, b in itertools.combinations(column, 2):
            if a in rows[(a - 1) // holes] and b in rows[(b - 1) // holes]:
                require((a, b) in pairs, f'missing pairwise hole exclusion: {a} {b}')
                supported += 1
    print(f'SPARSE PHP VERIFIED: {len(rows)} pigeon clauses, {holes} hole capacities, '
          f'{sum(map(len, rows))} present edges, {supported} pair exclusions')
    return matrix, missing


def write_php_pbp(out, clauses, matrix, missing):
    out.write(f'pseudo-Boolean proof version 3.0\nf {len(clauses)};\n')
    ids = {tuple(sorted(c)): i for i, c in enumerate(clauses, 1)}
    sum_ids = [str(i) for i, c in enumerate(clauses, 1) if c and min(c) > 0]
    missing = set(missing)
    steps = 1  # Final contradiction.
    for j, column in enumerate(zip(*matrix, strict=True)):
        present = [x for x in column if x not in missing]
        if not present:
            continue
        if len(present) == 1:
            label = f'@hole{j}_1'
            out.write(f'{label} rup 1 ~x{present[0]} >= 0;\n')
            steps += 1
        else:
            label = str(ids[tuple(sorted((-present[0], -present[1])))])
        for k, new in enumerate(present[2:], 2):
            # (k-1) * AMO(first k) + all k new pair clauses, divide by k.
            # Each coefficient is k and the degree rounds up from k^2-k+1.
            pair_ids = [str(ids[tuple(sorted((-x, -new)))]) for x in present[:k]]
            expression = f'{label} {k - 1} * ' + ' + '.join(pair_ids) + f' + {k} d'
            label = f'@hole{j}_{k + 1}'
            out.write(f'{label} pol {expression};\n')
            steps += 1
        sum_ids.append(label)
    # Every present edge cancels against the opposite literal. There is one
    # more pigeon than holes, so normalization leaves 0 >= 1 (or stronger).
    expression = sum_ids[0] + ''.join(f' {i} +' for i in sum_ids[1:])
    out.write(f'@contradiction pol {expression};\n')
    out.write('output NONE;\nconclusion UNSAT : @contradiction;\nend pseudo-Boolean proof;\n')
    print(f'PBP GENERATED: {steps} steps')


def write_php_drat(out, nvars, matrix, missing):
    def add(*lits):
        nonlocal steps
        out.write(' '.join(map(str, (*lits, 0))) + '\n')
        steps += 1

    steps = 0
    for x in missing:
        # Use a fresh false variable for each missing slot, regardless of
        # whether its original grid variable appears in other clauses.
        nvars += 1
        matrix[(x - 1) // len(matrix[0])][(x - 1) % len(matrix[0])] = nvars
        add(-nvars)
    while len(matrix[0]) > 1:
        # Reduce PHP(m+1,m) to PHP(m,m-1). Drop the last pigeon and hole.
        # If i used the removed hole, let it use a hole of the removed pigeon.
        m = len(matrix[0])
        y = []
        for row in matrix[:-1]:
            y.append([])
            for a, c in zip(row[:-1], matrix[-1][:-1], strict=True):
                nvars += 1
                v, b = nvars, row[-1]
                # Extension definition v = a OR (b AND c); first literal is RAT pivot.
                add(-v, a, b)
                add(-v, a, c)
                add(v, -a)
                add(v, -b, -c)
                y[-1].append(v)
        for row in y:
            add(*row)  # RUP: falsifying the row forces two pigeons to use the dropped hole.
        for j in range(m - 1):
            c = matrix[-1][j]
            for i, k in itertools.combinations(range(m), 2):
                a, b = -y[i][j], -y[k][j]
                add(a, b, c)  # RUP when c=false: both pigeons must already occupy j.
                add(a, b)  # RUP when c=true: both pigeons must occupy the dropped hole.
        matrix = y
    add()  # RUP: PHP(2,1) directly conflicts.
    print(f'DRAT GENERATED: {steps} steps, max variable {nvars}')


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('mode', choices=('clausal-opb', 'check-opb', 'count', 'drat', 'pbp'))
    p.add_argument('cnf', type=Path)
    p.add_argument('artifact', type=Path, nargs='?')
    a = p.parse_args()
    nvars, clauses = read_cnf(a.cnf)
    if a.mode == 'count':
        sparse_php(nvars, clauses)
    elif a.mode in ('drat', 'pbp'):
        matrix, missing = sparse_php(nvars, clauses)
        with a.artifact.open('w') as f:
            if a.mode == 'drat':
                write_php_drat(f, nvars, matrix, missing)
            else:
                write_php_pbp(f, clauses, matrix, missing)
    elif a.mode == 'clausal-opb':
        with a.artifact.open('w') as f:
            write_clausal_opb(nvars, clauses, f)
    else:
        check_opb(nvars, clauses, a.artifact)


if __name__ == '__main__':
    main()
