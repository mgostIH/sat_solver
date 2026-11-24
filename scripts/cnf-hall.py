#!/usr/bin/env python3
"""Opt-in DIMACS matching prepass; hand proof-producing runs to sat-bench --proof-check."""

import argparse
from collections import defaultdict
from itertools import combinations
import json
import os
from pathlib import Path
from cnf_evidence import (Budget, EDGES, Miss, PROOF_BYTES, PROOF_STEPS, PROOF_WORK, ROWS,
                          SCAN_WORK, clause_key, input_path, read_cnf, staged_proof)
import signal
import sys
from time import monotonic



def lane_graphs(clauses, binaries, phases, budget):
    """Recover graphs from one orientation: explicit opposite ALOs, or AMO cliques."""
    rows = set()
    for clause in clauses:
        budget.spend(len(clause) + 1)
        if all(phases.get(abs(x)) == x for x in clause) and len(set(clause)) == len(clause):
            rows.add(tuple(sorted(clause)))
            if len(rows) > ROWS:
                return
    rows = sorted(rows)
    incidence = defaultdict(list)
    for i, row in enumerate(rows):
        for x in row:
            incidence[x].append(i)
    if sum(map(len, rows)) > EDGES:
        return

    # Each two-occurrence edge joins its ALOs. Colour complete components only;
    # one-occurrence edges get their own private capacity on the opposite side.
    colors = {}
    exact = [[], []]
    for root in range(len(rows)):
        if root in colors or not any(len(incidence[x]) > 1 for x in rows[root]):
            continue
        colors[root] = 0
        todo = [root]
        valid = True
        for i in todo:
            for x in rows[i]:
                ends = incidence[x]
                if len(ends) > 2:
                    valid = False
                for j in ends:
                    budget.spend()
                    if j == i:
                        continue
                    if j not in colors:
                        colors[j] = 1 - colors[i]
                        todo.append(j)
                    elif colors[j] == colors[i]:
                        valid = False
        if valid and all(has_capacity(rows[i], binaries, budget) for i in todo):
            mapped = {}
            for i in sorted(todo):
                mapped[i] = {next((j for j in incidence[x] if j != i), -abs(x)): x for x in rows[i]}
            # One choice per cell: projecting out a parallel edge would
            # strengthen the original row, so leave such components alone.
            if all(len(mapped[i]) == len(rows[i]) for i in todo):
                for i, row in mapped.items():
                    exact[colors[i]].append(row)
    for side in exact:
        if side:
            yield 'exact-cover', side

    # The one-occurrence ALOs are disjoint. Ignore within-row AMO edges because
    # a matching already chooses at most one such literal. A connected group
    # can serve as a single capacity only if every exact pair clause exists.
    disjoint = [row for row in rows if all(len(incidence[x]) == 1 for x in row)]
    owner = {x: i for i, row in enumerate(disjoint) for x in row}
    if not owner:
        return
    nearby = defaultdict(list)
    for a, b in binaries:
        budget.spend()
        x, y = -a, -b
        if x in owner and y in owner and owner[x] != owner[y]:
            nearby[x].append(y)
            nearby[y].append(x)
    columns = {}
    for root in owner:
        if root in columns:
            continue
        todo = [root]
        columns[root] = root
        for x in todo:
            for y in nearby[x]:
                budget.spend()
                if y not in columns:
                    columns[y] = root
                    todo.append(y)
        if len({owner[x] for x in todo}) != len(todo) or not has_capacity(todo, binaries, budget):
            for x in todo:
                columns[x] = x
    yield 'pairwise-amo', [{columns[x]: x for x in row} for row in disjoint]


def has_capacity(lits, binaries, budget):
    for a, b in combinations(lits, 2):
        budget.spend()
        if clause_key(-a, -b) not in binaries:
            return False
    return True


def maximum_matching(rows, budget):
    """Augment from each new row once; return a maximum matching of this graph."""
    left = {}
    right = {}
    for root in range(len(rows)):
        queue = [root]
        parent = {}
        found = False
        for i in queue:
            for j in rows[i]:
                budget.spend()
                if j in parent:
                    continue
                parent[j] = i
                if j in right:
                    queue.append(right[j])
                    continue
                while j is not None:
                    i = parent[j]
                    old = left.get(i)
                    left[i] = j
                    right[j] = i
                    j = old
                found = True
                break
            if found:
                break
    return left, right


def hall_witness(rows, left, right, budget):
    """One unmatched-root alternating closure has exactly one more row than hole."""
    for root in range(len(rows)):
        if root in left:
            continue
        queue = [root]
        holes = set()
        selected = {root}
        for i in queue:
            for j in rows[i]:
                budget.spend()
                if j in holes:
                    continue
                holes.add(j)
                if j not in right:
                    raise Miss('not-deficient')
                mate = right[j]
                if mate not in selected:
                    selected.add(mate)
                    queue.append(mate)
        if len(holes) + 1 == len(selected):
            return {i: rows[i] for i in sorted(selected)}, {i: left[i] for i in sorted(selected) if i in left}
    raise Miss('not-deficient')


def assignment(nvars, rows, left, clauses, phases):
    truth = bytearray(nvars + 1)
    for lit in phases.values():
        truth[abs(lit)] = lit < 0
    for i, j in left.items():
        lit = rows[i][j]
        truth[abs(lit)] = lit > 0
    if all(any(bool(truth[abs(lit)]) == (lit > 0) for lit in clause) for clause in clauses):
        return truth
    return None


def recognize(nvars, clauses, budget):
    binaries = {clause_key(*c) for c in clauses if len(c) == 2 and abs(c[0]) != abs(c[1])}
    if not binaries:
        raise Miss('no-binaries')
    observed = {abs(x) for c in clauses for x in c}
    for sign in (1, -1, 0):
        if sign:
            phases = {v: sign * v for v in observed}
        else:
            # A bounded extra orientation for mixed-sign images. ALO evidence
            # prefers the nonbinary side; AMO evidence prefers its opposite.
            long = defaultdict(int)
            binary = defaultdict(int)
            for clause in clauses:
                if len(clause) != 2:
                    for x in clause:
                        long[x] += 1
            for a, b in binaries:
                binary[a] += 1
                binary[b] += 1
            phases = {v: max((v, -v), key=lambda x: (long[x], binary[-x])) for v in observed}
            if all(x > 0 for x in phases.values()) or all(x < 0 for x in phases.values()):
                continue
        for kind, rows in lane_graphs(clauses, binaries, phases, budget):
            left, right = maximum_matching(rows, budget)
            if len(left) < len(rows):
                witness, matching = hall_witness(rows, left, right, budget)
                validate_witness(witness, clauses, binaries, budget)
                return kind, witness, matching, None
            model = assignment(nvars, rows, left, clauses, phases)
            if model is not None:
                return kind, dict(enumerate(rows)), left, model
    raise Miss('no-match')


def validate_witness(rows, clauses, binaries, budget):
    originals = {tuple(sorted(c)) for c in clauses}
    columns = defaultdict(list)
    variables = set()
    for row in rows.values():
        if tuple(sorted(row.values())) not in originals:
            raise Miss('unbacked-row')
        for j, lit in row.items():
            if abs(lit) in variables:
                raise Miss('overlapping-rows')
            variables.add(abs(lit))
            columns[j].append(lit)
    if len(columns) >= len(rows) or not all(has_capacity(c, binaries, budget) for c in columns.values()):
        raise Miss('unbacked-capacity')


class Proof:
    def __init__(self, out, nvars, steps=PROOF_STEPS, size=PROOF_BYTES):
        self.out = out
        self.nvars = nvars
        self.step_limit = steps
        self.size_limit = size
        self.steps = 0
        self.size = 0
        self.pivots = 0

    def add(self, *lits):
        line = (' '.join(map(str, (*lits, 0))) + '\n').encode('ascii')
        self.steps += 1
        self.size += len(line)
        if self.steps > self.step_limit or self.size > self.size_limit:
            raise Miss('proof-size-cap')
        self.out.write(line)

    def extension(self, a, b, c):
        # v = a OR (b AND c). Each definition line begins with its RAT pivot.
        self.nvars += 1
        v = self.nvars
        if a is None:
            self.add(-v, b)
            self.add(-v, c)
        else:
            self.add(-v, a, b)
            self.add(-v, a, c)
            self.add(v, -a)
        self.add(v, -b, -c)
        return v


def contract(rows, columns, r, h, proof, budget):
    """Contract an incident row and hole, keeping every unaffected cell and clause."""
    pivot = rows.pop(r)
    previous = columns.pop(h)
    affected = [(i, b) for i, b in previous.items() if i != r]
    for i, _ in affected:
        del rows[i][h]
    for j, c in pivot.items():
        if j == h:
            continue
        column = columns[j]
        del column[r]
        changed = set()
        for i, b in affected:
            budget.spend()
            v = proof.extension(rows[i].get(j), b, c)
            rows[i][j] = column[i] = v
            changed.add(i)
        for i in sorted(changed):
            for k, y in column.items():
                budget.spend()
                if k == i or (k in changed and k < i):
                    continue
                # If c=false both live choices must be old choices. If c=true
                # any expanded choice uses h, and the old j choices conflict
                # with c. The added ternary and original AMOs make the binary RUP.
                x = column[i]
                proof.add(-x, -y, c)
                proof.add(-x, -y)
        if not column:
            del columns[j]
    for i, _ in affected:
        proof.add(*rows[i].values())
        if not rows[i]:
            return True
    return False


def emit(rows, matching, proof, budget):
    columns = defaultdict(dict)
    for i, row in rows.items():
        for j, lit in row.items():
            columns[j][i] = lit
    while matching:
        # Stay on the known matching; its remaining edges survive contraction.
        # Prefer low-degree pivots and estimate changed column pair clauses.
        def cost(edge):
            i, j = edge
            budget.spend(len(rows[i]) + 1)
            fanout = len(columns[j]) - 1
            return (fanout * sum(len(columns[k]) + fanout for k in rows[i] if k != j), i, j)

        r, h = min(matching.items(), key=cost)
        del matching[r]
        proof.pivots += 1
        if contract(rows, columns, r, h, proof, budget):
            return
    proof.add()


def describe(rows):
    return {'rows': len(rows), 'holes': len({j for row in rows.values() for j in row}),
            'edges': sum(map(len, rows.values()))}


def prepass(path, proof_path, scan, steps, size, modular=False):
    nvars, clauses = read_cnf(path)
    if () in clauses:
        kind, rows, matching, model = 'original-empty', {0: {}}, {}, None
    else:
        kind, rows, matching, model = recognize(nvars, clauses, Budget(SCAN_WORK, 'scan-work-cap'))
    info = describe(rows) | {'kind': kind}
    if model is not None:
        return info | {'outcome': 'model'}, model
    if scan:
        return info | {'outcome': 'witness'}, None
    if proof_path is None:
        return info | {'outcome': 'miss', 'reason': 'proof-path-required'}, None
    started = monotonic()
    # A closed exact cover supplies both sides' equalities, not just the
    # one-sided Hall obstruction. Some Hall witnesses lack that extra premise.
    if modular and kind == 'exact-cover':
        import cnf_modular
        try:
            with staged_proof(proof_path, '.mod3-') as out:
                cert = cnf_modular.emit(clauses, nvars, out, step_limit=steps, size_limit=size)
            return info | cert | {'kind': 'mod3', 'outcome': 'proof', 'proof_seconds': monotonic() - started}, None
        except Miss:
            pass
    try:
        with staged_proof(proof_path, '.hall-') as out:
            proof = Proof(out, nvars, steps, size)
            emit(rows, matching, proof, Budget(PROOF_WORK, 'proof-work-cap'))
    except Miss as why:
        return info | {'outcome': 'miss', 'reason': str(why), 'steps_attempted': proof.steps}, None
    return info | {'outcome': 'proof', 'steps': proof.steps, 'bytes': proof.size,
                   'pivots': proof.pivots, 'proof_seconds': monotonic() - started}, None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--host', help='fallback executable (receives original input and proof path)')
    parser.add_argument('--scan', action='store_true', help='report recoverable structure, not a solver verdict')
    parser.add_argument('--modular', action='store_true', help='use modulo-three certificates on closed exact covers')
    parser.add_argument('--proof-step-limit', type=int, default=PROOF_STEPS)
    parser.add_argument('--proof-byte-limit', type=int, default=PROOF_BYTES)
    parser.add_argument('input', type=Path)
    parser.add_argument('proof', type=Path, nargs='?')
    args = parser.parse_args()
    args.input = input_path(args.input)
    if args.proof is not None:
        args.proof = Path.cwd() / args.proof
    if not args.scan and not args.host:
        parser.error('--host is required when solving')
    if not 0 <= args.proof_step_limit <= PROOF_STEPS or not 0 <= args.proof_byte_limit <= PROOF_BYTES:
        parser.error('proof limits may only lower the default caps')
    if args.proof is not None and os.path.lexists(args.proof):
        parser.error('proof destination must be a fresh path (never the input)')

    def cancel(signum, _frame):
        raise SystemExit(128 + signum)

    signal.signal(signal.SIGTERM, cancel)
    started = monotonic()
    try:
        info, model = prepass(args.input, args.proof, args.scan, args.proof_step_limit, args.proof_byte_limit, args.modular)
    except (Miss, OSError) as why:
        info, model = {'outcome': 'miss', 'reason': str(why)}, None
    info['seconds'] = monotonic() - started
    if args.scan:
        print(json.dumps(info, sort_keys=True))
        return 0
    mode = {'miss': 0, 'model': 1, 'proof': 2}[info['outcome']]
    print('c hall ' + json.dumps(info, sort_keys=True))
    print(f'c hall-mode {mode}')
    for field in ('rows', 'holes', 'edges', 'steps', 'bytes', 'pivots', 'seconds', 'proof_seconds', 'steps_attempted'):
        if field in info:
            print(f'c hall-{field} {info[field]}')
    if mode == 0:
        if args.proof is not None and os.path.lexists(args.proof):
            parser.error('proof destination appeared before fallback')
        sys.stdout.flush()
        cmd = [args.host, str(args.input)]
        if args.proof is not None:
            cmd.append(str(args.proof))
        os.execvp(args.host, cmd)
    if mode == 2:
        print('s UNSATISFIABLE')
        return 20
    print('s SATISFIABLE')
    for first in range(1, len(model), 60):
        end = min(first + 60, len(model))
        lits = (str(v if model[v] else -v) for v in range(first, end))
        print('v ' + ' '.join(lits) + (' 0' if end == len(model) else ''))
    return 10


if __name__ == '__main__':
    sys.exit(main())
