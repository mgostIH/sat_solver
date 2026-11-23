#!/usr/bin/env -S uv run
# /// script
# requires-python = ">=3.11"
# ///
"""Conservative CNF structure scan and equivalence-preserving CNF-to-OPB.

AMOs are disjoint greedy cliques of negative binary clauses; the scanner is
intentionally incomplete. XORs are complete parity sign patterns of length
3 or 4. A size-four AM2 is reported only when all four negative triples occur.
"""
import collections
import itertools
import json
from pathlib import Path
import sys


def clauses(path):
    pending = []
    with open(path) as f:
        for line in f:
            line = line.strip()
            if line.startswith('%'):
                break
            if not line or line[0] in 'cp':
                continue
            for token in line.split():
                lit = int(token)
                if lit:
                    pending.append(lit)
                else:
                    yield pending
                    pending = []
    if pending:
        yield pending


def scan(path):
    graph = collections.defaultdict(set)
    patterns = {}
    triples = set()
    positives = set()
    hist = collections.Counter()
    for c in clauses(path):
        hist[len(c)] += 1
        if len(c) == 2 and c[0] < 0 and c[1] < 0 and c[0] != c[1]:
            a, b = -c[0], -c[1]
            graph[a].add(b)
            graph[b].add(a)
        if 2 <= len(c) <= 12 and all(x > 0 for x in c):
            positives.add(tuple(sorted(c)))
        if len(c) in (3, 4) and len({abs(x) for x in c}) == len(c):
            s = tuple(sorted(c, key=abs))
            key = tuple(map(abs, s))
            mask = sum((1 << i) for i, v in enumerate(s) if v < 0)
            patterns[key] = patterns.get(key, 0) | (1 << mask)
            if len(c) == 3 and all(x < 0 for x in c):
                triples.add(key)
    unused = set(graph)
    cliques = []
    for v in sorted(graph, key=lambda x: (len(graph[x]), x)):
        if v not in unused:
            continue
        unused.remove(v)
        cand = graph[v] & unused
        clique = [v]
        while cand:
            w = min(cand, key=lambda x: (len(graph[x]), x))
            clique.append(w)
            cand.intersection_update(graph[w])
        if len(clique) >= 3:
            unused.difference_update(clique[1:])
            cliques.append(sorted(clique))
    xors = collections.Counter()
    for key, mask in patterns.items():
        n = len(key)
        for parity in (0, 1):
            needed = sum(1 << m for m in range(1 << n) if m.bit_count() % 2 == parity)
            if mask & needed == needed:
                xors[n] += 1
    by_pair = collections.defaultdict(set)
    for a, b, c in triples:
        by_pair[a, b].add(c)
        by_pair[a, c].add(b)
        by_pair[b, c].add(a)
    amo2 = set()
    for (a, b), rest in by_pair.items():
        if len(rest) > 20:
            continue
        for c, d in itertools.combinations(sorted(rest), 2):
            q = tuple(sorted((a, b, c, d)))
            if all(t in triples for t in itertools.combinations(q, 3)):
                amo2.add(q)
    exactly = [c for c in cliques if tuple(c) in positives]
    return {'hist': dict(sorted(hist.items())), 'amo_sizes': dict(sorted(collections.Counter(map(len, cliques)).items())),
            'exactly_one_sizes': dict(sorted(collections.Counter(map(len, exactly)).items())),
            'am2_size4': len(amo2), 'xor_sizes': dict(sorted(xors.items())), 'cliques': cliques}


def opb(path, output, data):
    removed = set()
    for c in data['cliques']:
        removed.update(itertools.combinations(c, 2))
    def constraints():
        for c in data['cliques']:
            yield c, ' '.join(f'-1 x{x}' for x in c) + ' >= -1 ;\n'
        for c in clauses(path):
            if len(c) == 2 and c[0] < 0 and c[1] < 0 and tuple(sorted((-c[0], -c[1]))) in removed:
                continue
            if not c:
                yield [], '>= 1 ;\n'
            else:
                yield c, (' '.join(f'{"+1" if x > 0 else "-1"} x{abs(x)}' for x in c)
                          + f' >= {1 - sum(x < 0 for x in c)} ;\n')
    with open(path) as f:
        header = next(line.split() for line in f if line.split()[:2] == ['p', 'cnf'])
    variables = int(header[2])
    count = sum(1 for _ in constraints())
    with open(output, 'w') as out:
        out.write(f'* #variable= {variables} #constraint= {count}\n')
        for _, text in constraints():
            out.write(text)


if __name__ == '__main__':
    path = Path(sys.argv[1])
    data = scan(path)
    if len(sys.argv) > 2:
        opb(path, sys.argv[2], data)
    data.pop('cliques')
    print(json.dumps(data, sort_keys=True))
