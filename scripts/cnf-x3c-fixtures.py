#!/usr/bin/env python3
"""Materialize direct 3-set exact covers and verify their native clause facts."""

import argparse
from collections import Counter
import csv
from hashlib import sha256
from itertools import combinations
from pathlib import Path
from random import Random
import subprocess


PARENTS = ((80, (74011, 74012, 74013)), (161, (74021, 74022, 74023)))
PLANTED = ((81, 74031), (162, 74032))
COPIES = {80: range(74111, 74116), 161: range(74121, 74126)}
SCRAMBLE_SHA = '1d99c9a30385e326af2dd15660b7eb6dbe6ecca3b0b29c2732267e364075452c'


def partitions(items):
    return [tuple(sorted(items[i:i+3])) for i in range(0, len(items), 3)]


def connected(n, triples):
    adjacency = [[] for _ in range(n)]
    for a, b, c in triples:
        adjacency[a].extend((b, c))
        adjacency[b].extend((a, c))
        adjacency[c].extend((a, b))
    seen = {0}
    queue = [0]
    for v in queue:
        for u in adjacency[v]:
            if u not in seen:
                seen.add(u)
                queue.append(u)
    return len(seen) == n


def hypergraph(n, seed, plant):
    rng = Random(seed)
    vertices = list(range(n))
    rng.shuffle(vertices)
    planted = set(partitions(vertices)) if plant else set()
    assert not plant or n % 3 == 0
    for attempt in range(1, 10001):
        ports = vertices * (5 if plant else 6)
        rng.shuffle(ports)
        triples = partitions(ports)
        if any(len(set(t)) != 3 for t in triples):
            continue
        distinct = set(triples) | planted
        if len(distinct) != len(triples) + len(planted) or not connected(n, distinct):
            continue
        assert len(distinct) == 2*n
        assert Counter(v for t in distinct for v in t) == {v: 6 for v in vertices}
        if plant:
            assert Counter(v for t in planted for v in t) == {v: 1 for v in vertices}
        return sorted(distinct), planted, attempt
    raise ValueError(f'no simple connected configuration at n={n}, seed={seed}')


def clauses(n, triples):
    rows = [[] for _ in range(n)]
    for index, triple in enumerate(triples, 1):
        for v in triple:
            rows[v].append(index)
    mutexes = {tuple(sorted((-x, -y))) for row in rows for x, y in combinations(row, 2)}
    return rows + sorted(mutexes)


def write_cnf(path, nvars, cnf):
    with path.open('w', encoding='ascii', newline='\n') as f:
        f.write(f'p cnf {nvars} {len(cnf)}\n')
        for row in cnf:
            f.write(' '.join(map(str, (*row, 0))) + '\n')


def validate(path, n, planted_model=None):
    """Reload the exact output; verify ALO occurrence, degree, AMO, and extent."""
    raw = path.read_bytes()
    lines = (line.split() for line in raw.splitlines() if line and not line.startswith(b'c'))
    typ, fmt, vars_text, clauses_text = next(lines)
    assert (typ, fmt) == (b'p', b'cnf') and int(vars_text) == 2*n
    cnf = [tuple(map(int, line)) for line in lines]
    assert len(cnf) == int(clauses_text)
    assert all(line[-1] == 0 and all(0 < abs(x) <= 2*n for x in line[:-1]) for line in cnf)
    unary_rows = [line[:-1] for line in cnf if len(line) == 7]
    assert len(unary_rows) == n and all(len({abs(x) for x in row}) == 6 for row in unary_rows)
    assert len({tuple(sorted(row)) for row in unary_rows}) == n
    counts = Counter(x for row in unary_rows for x in row)
    assert len(counts) == 2*n and set(counts.values()) == {3}
    assert len({abs(x) for x in counts}) == 2*n
    ends = {x: [] for x in counts}
    for row_id, row in enumerate(unary_rows):
        for x in row:
            ends[x].append(row_id)
    assert len({tuple(v) for v in ends.values()}) == 2*n
    assert connected(n, ends.values())
    binary = {tuple(sorted(line[:-1])) for line in cnf if len(line) == 3}
    expected = {tuple(sorted((-x, -y))) for row in unary_rows for x, y in combinations(row, 2)}
    assert binary == expected and len(binary) + len(unary_rows) == len(cnf)
    if planted_model is not None:
        assert len(planted_model) * 3 == n
        assert all(any((abs(x) in planted_model) == (x > 0) for x in line[:-1]) for line in cnf)
    return dict(sha256=sha256(raw).hexdigest(), vars=2*n, clauses=len(cnf), vertices=n,
                sets=2*n, degree=6, incidence=3, positive_choices=sum(x > 0 for x in counts),
                negative_choices=sum(x < 0 for x in counts), bytes=len(raw))


def make(root, scramble):
    for mode in ('orig', 'signed'):
        (root/mode).mkdir(exist_ok=True, parents=True)
    params = [(n, s, False) for n, seeds in PARENTS for s in seeds]
    params += [(n, s, True) for n, s in PLANTED]
    for n, seed, plant in params:
        triples, matching, attempt = hypergraph(n, seed, plant)
        path = Path('orig')/f'x3c-n{n}-s{seed}.cnf'
        write_cnf(root/path, 2*n, clauses(n, triples))
        model = {i for i, t in enumerate(triples, 1) if t in matching} if plant else None
        data = validate(root/path, n, model)
        intent = 'SAT-by-planted-cover' if plant else 'UNSAT-by-counting'
        yield dict(path=path.as_posix(), seed=seed, parent_seed=seed, flip=0, attempt=attempt,
                   intent=intent, planted_true=' '.join(map(str, sorted(model or ()))), **data)
        if not plant and seed == dict(PARENTS)[n][0]:
            for copy in COPIES[n]:
                out = Path('signed')/f'x3c-n{n}-s{seed}-flip{copy}.cnf'
                with (root/out).open('wb') as f:
                    subprocess.run([str(scramble), path.as_posix(), f'seed={copy}', 'flip=1'],
                                   cwd=root, stdout=f, check=True)
                data = validate(root/out, n)
                assert 0 < data['positive_choices'] < 2*n
                yield dict(path=out.as_posix(), seed=copy, parent_seed=seed, flip=1, attempt=attempt,
                           intent=intent, planted_true='', **data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path)
    parser.add_argument('--scramble', required=True, type=Path)
    args = parser.parse_args()
    root = args.output.resolve()
    scramble = args.scramble.resolve()
    if sha256(scramble.read_bytes()).hexdigest() != SCRAMBLE_SHA:
        parser.error('sat-scramble does not match the frozen binary')
    rows = list(make(root, scramble))
    with (root/'manifest.tsv').open('w', newline='', encoding='ascii') as f:
        writer = csv.DictWriter(f, delimiter='\t', fieldnames=list(rows[0]), lineterminator='\n')
        writer.writeheader()
        writer.writerows(rows)


if __name__ == '__main__':
    main()
