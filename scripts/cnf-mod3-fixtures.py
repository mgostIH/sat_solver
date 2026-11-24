#!/usr/bin/env python3
"""Generate the preregistered native DIMACS controls for modulo-three proof emission."""

import argparse
from collections import Counter
from hashlib import sha256
from itertools import combinations
import json
from pathlib import Path
from random import Random


MAX_DEGREE = 5


def random_graph(left, right, seed):
    rng = Random(seed)
    lo, hi = list(range(left)), list(range(left, left + right))
    rng.shuffle(lo)
    rng.shuffle(hi)
    adj = [set() for _ in range(left + right)]
    edges = set()

    def add(a, b):
        assert a < left <= b and b not in adj[a]
        assert len(adj[a]) < MAX_DEGREE and len(adj[b]) < MAX_DEGREE
        adj[a].add(b)
        adj[b].add(a)
        edges.add((a, b))

    planted = set(zip(lo, hi[:left], strict=True))
    for i, a in enumerate(lo):
        add(a, hi[i])
        add(a, hi[(i - 1) % left])
    for b in hi[left:]:
        for a in rng.sample([a for a in lo if len(adj[a]) < MAX_DEGREE], 2):
            add(a, b)
    a = lo[0]
    extra = MAX_DEGREE - len(adj[a])
    for b in rng.sample([b for b in hi if b not in adj[a] and len(adj[b]) < MAX_DEGREE], extra):
        add(a, b)
    for b in hi:
        while len(adj[b]) < 3:
            add(rng.choice([a for a in lo if b not in adj[a] and len(adj[a]) < MAX_DEGREE]), b)

    reached = {0}
    queue = [0]
    for x in queue:
        for y in adj[x] - reached:
            reached.add(y)
            queue.append(y)
    assert len(reached) == len(adj) and max(map(len, adj)) == MAX_DEGREE
    assert all(2 <= len(row) <= MAX_DEGREE for row in adj)
    assert all(len(adj[b]) >= 3 for b in hi)
    assert planted <= edges and len(planted) == left
    assert len({a for a, _ in planted}) == left and len({b for _, b in planted}) == left
    return sorted(edges), planted, hi[-1] if right > left else None


def encode(num_vertices, edges):
    by_edge = {e: i for i, e in enumerate(edges, 1)}
    assert len(by_edge) == len(edges)
    rows = [[] for _ in range(num_vertices)]
    for (a, b), lit in by_edge.items():
        rows[a].append(lit)
        rows[b].append(lit)
    clauses = []
    for row in rows:
        clauses.append(tuple(row))
        clauses.extend((-a, -b) for a, b in combinations(row, 2))
    return by_edge, rows, clauses


def transform(clauses, nvars, seed, extra_ids=0):
    rng = Random(seed)
    perm = list(range(1, nvars + extra_ids + 1))
    rng.shuffle(perm)
    image = {i: v if rng.getrandbits(1) else -v for i, v in enumerate(perm[:nvars], 1)}
    out = []
    for clause in clauses:
        changed = [image[x] if x > 0 else -image[-x] for x in clause]
        rng.shuffle(changed)
        out.append(tuple(changed))
    rng.shuffle(out)
    return out, image, perm[nvars:]


def remove_one(clauses, fact):
    key = tuple(sorted(fact))
    found = [i for i, clause in enumerate(clauses) if tuple(sorted(clause)) == key]
    assert len(found) == 1, (fact, found)
    pos = found[0]
    changed = clauses[:pos] + clauses[pos + 1:]
    assert Counter(clauses) - Counter(changed) == Counter([clauses[pos]])
    return changed, clauses[pos]


def write(path, nvars, clauses, facts, model=None):
    assert all(abs(lit) <= nvars and lit for clause in clauses for lit in clause)
    if model is not None:
        true = {abs(x) for x in model if x > 0}
        false = {abs(x) for x in model if x < 0}
        assert not true & false
        assert all(any((abs(x) in true) == (x > 0) for x in c) for c in clauses)
        facts = facts | {'planted_model_true': sorted(true)}
    content = f'p cnf {nvars} {len(clauses)}\n'
    content += ''.join(' '.join(map(str, (*clause, 0))) + '\n' for clause in clauses)
    raw = content.encode('ascii')
    path.write_bytes(raw)
    return facts | dict(case=path.stem, vars=nvars, clauses=len(clauses), sha256=sha256(raw).hexdigest())


def parent(out, left, right, seed, intent):
    graph, planted, extra = random_graph(left, right, seed)
    by_edge, rows, clauses = encode(left + right, graph)
    nvars = len(graph)
    planted = [by_edge[e] for e in sorted(planted)]
    facts = dict(left=left, right=right, edges=nvars, seed=seed, positive_choices=nvars,
                 negative_choices=0, max_degree=MAX_DEGREE, intent=intent)
    expected_model = planted if intent == 'sat-abstain' else None
    record = write(out/f'random-{left}x{right}-s{seed}.cnf', nvars, clauses, facts, expected_model)
    return record, (by_edge, rows, clauses, planted, extra)


def signed_controls(out, base):
    by_edge, rows, clauses, planted, extra = base
    nvars = len(by_edge)
    mixed, image, unused = transform(clauses, nvars, 71101, extra_ids=7)
    declared = nvars + len(unused)
    selected = set(planted)
    signed_plant = {lit if x in selected else -lit for x, lit in image.items()}
    positive = sum(x > 0 for x in image.values())
    facts = dict(left=20, right=21, edges=nvars, seed=71101, parent_seed=71011,
                 positive_choices=positive, negative_choices=nvars-positive)
    assert 0 < positive < nvars
    yield write(out/'signed-parent.cnf', declared, mixed, facts | {'intent': 'proof'})
    raw_alo = [tuple(image[x] for x in row) for row in (rows[0], rows[extra])]
    a, b, c = unused[:3]
    noise = [*raw_alo, (a, -a), (b, b), (-c, -c, b), (a, b, -c)]
    yield write(out/'signed-duplicate-noise.cnf', declared, mixed + noise, facts | {'intent': 'proof'})
    new, removed = remove_one(mixed, raw_alo[1])
    yield write(out/'signed-missing-alo.cnf', declared, new,
                facts | {'intent': 'sat-abstain', 'removed_clause': removed}, signed_plant)
    # Overload the left endpoint of an actual extra edge. Its unique planted
    # incident choice is already true; drop exactly their original signed mutex.
    left = next(i for i, j in by_edge if j == extra)
    from_plant = next(x for x in rows[left] if x in planted)
    from_extra = by_edge[left, extra]
    x, y = image[from_plant], image[from_extra]
    new, removed = remove_one(mixed, (-x, -y))
    yield write(out/'signed-missing-amo.cnf', declared, new,
                facts | {'intent': 'sat-abstain', 'removed_clause': removed}, signed_plant - {-y} | {y})


def fixtures(out):
    for left, right, seeds in ((20, 21, range(71011, 71014)), (54, 56, range(71021, 71024))):
        for seed in seeds:
            record, base = parent(out, left, right, seed, 'proof')
            yield record
            if seed == 71011:
                yield from signed_controls(out, base)
    for left, right, seed, intent in ((24, 24, 71031, 'sat-abstain'),
                                      (20, 23, 71041, 'mod3-abstain'),
                                      (33, 36, 71042, 'mod3-abstain'),
                                      (330, 331, 71051, 'cap-stress')):
        record, _ = parent(out, left, right, seed, intent)
        yield record
    by_edge, _, clauses = encode(4, list(combinations(range(4), 2)))
    yield write(out/'odd-cycle-k4.cnf', 6, clauses, {'intent': 'sat-abstain', 'edges': 6},
                [by_edge[0, 1], by_edge[2, 3]])
    for name, raw, intent in (
        ('leading-zero', b'p cnf 2 2\n01 0\n-1 0\n', 'strict-dimacs'),
        ('unterminated', b'p cnf 2 2\n1 0\n-1\n', 'strict-dimacs'),
        ('header-cap', b'p cnf 200001 3\n1 0\n2 0\n-1 -2 0\n', 'input-cap'),
    ):
        (out/f'{name}.cnf').write_bytes(raw)
        yield dict(case=name, sha256=sha256(raw).hexdigest(), intent=intent)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    for record in fixtures(args.output):
        print(json.dumps(record, sort_keys=True))


if __name__ == '__main__':
    main()
