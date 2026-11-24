"""Research arm only: complete small XOR tables -> linear system -> model or clausal proof.

Usage: uv run THIS.py PGPBS_SRC INPUT.cnf OUTPUT.drat. No CDCL fallback.
The harness, not this wrapper, verifies the final answer on the original CNF.
"""
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def read_cnf(path):
    nvars = count = None
    clauses = []
    pending = []
    with path.open() as stream:
        for line in stream:
            fields = line.split()
            if not fields or fields[0] == 'c':
                continue
            if fields[0] == 'p':
                if nvars is not None or len(fields) != 4 or fields[1] != 'cnf':
                    raise ValueError('invalid header')
                nvars, count = map(int, fields[2:])
                continue
            for word in fields:
                lit = int(word)
                if nvars is None or abs(lit) > nvars:
                    raise ValueError('literal outside declared range')
                if lit:
                    pending.append(lit)
                else:
                    clauses.append(tuple(pending))
                    pending.clear()
    if pending or len(clauses) != count:
        raise ValueError('unterminated clause or wrong clause count')
    return nvars, clauses


def equations(clauses):
    groups = {}
    for cid, clause in enumerate(clauses, 1):
        if not 1 <= len(clause) <= 6:
            continue
        lits = sorted(clause, key=abs)
        support = tuple(map(abs, lits))
        if len(set(support)) != len(lits):
            continue
        # The unique assignment falsifying this clause sets its negative literals true.
        pattern = sum(1 << i for i, lit in enumerate(lits) if lit < 0)
        rhs = 1 ^ (pattern.bit_count() % 2)
        groups.setdefault((support, rhs), {}).setdefault(pattern, cid)
    return [(support, rhs, list(patterns.values())) for (support, rhs), patterns in groups.items()
            if len(patterns) == 1 << (len(support) - 1)]


def solve_linear(eqs):
    basis = {}
    inconsistent = False
    for variables, rhs, _ in eqs:
        mask = sum(1 << (v - 1) for v in variables)
        while mask:
            pivot = mask.bit_length() - 1
            if pivot not in basis:
                basis[pivot] = mask, rhs
                break
            other, value = basis[pivot]
            mask ^= other
            rhs ^= value
        else:
            inconsistent |= bool(rhs)
    if inconsistent:
        return len(basis), None
    model = 0
    for pivot, (mask, rhs) in sorted(basis.items()):
        if rhs ^ ((mask & model).bit_count() % 2):
            model |= 1 << pivot
    return len(basis), model


def strip_hints(lrat, drat, clauses):
    live = {i: ' '.join(map(str, c)) for i, c in enumerate(clauses, 1)}
    empty = False
    with lrat.open() as src, drat.open('w') as dst:
        for line in src:
            words = line.split()
            if not words or words[0] == 'c':
                continue
            if words[1] == 'd':
                if words[-1] != '0':
                    raise ValueError('invalid deletion')
                for item in words[2:-1]:
                    print('d', live.pop(int(item)), '0', file=dst)
            else:
                end = words.index('0', 1)
                clause = ' '.join(words[1:end])
                live[int(words[0])] = clause
                print(clause, '0', file=dst)
                empty |= end == 1
    if not empty:
        raise ValueError('no empty clause in proof')


def main(src, cnf, proof):
    start = time.perf_counter()
    nvars, clauses = read_cnf(cnf)
    eqs = equations(clauses)
    rank, model = solve_linear(eqs)
    print('c xor_equations', len(eqs))
    print('c xor_rank', rank)
    print('c xor_core_ms', round((time.perf_counter() - start) * 1000, 3))
    if model is not None:
        def true(lit):
            return bool(model & (1 << (abs(lit) - 1))) == (lit > 0)
        if not all(any(map(true, clause)) for clause in clauses):
            print('s UNKNOWN')
            return 0
        print('s SATISFIABLE')
        print('v', *(v if true(v) else -v for v in range(1, nvars + 1)), 0)
        return 10
    # PGPBS reads one clause per line. Preserve variable numbers, clause IDs and ordering.
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        canonical = work / 'source.cnf'
        with canonical.open('w') as out:
            print('p cnf', nvars, len(clauses), file=out)
            for clause in clauses:
                print(*clause, 0, file=out)
        schedule = work / 'input.schedule'
        with schedule.open('w') as out:
            for variables, rhs, ids in eqs:
                print('c', *ids, file=out)
                if len(ids) > 1:
                    print('a', len(ids) - 1, file=out)
                print('=2', rhs, *(f'1.{v}' for v in variables), file=out)
        lrat = work / 'proof.lrat'
        subprocess.run([sys.executable, str(src / 'pgpbs.py'), '-v', '1', '-m', '2', '-r', '123456',
                        '-i', str(canonical), '-s', str(schedule), '-o', str(lrat)],
                       check=True, stdout=sys.stderr)
        strip_hints(lrat, proof, clauses)
    print('c xor_proof_bytes', proof.stat().st_size)
    print('s UNSATISFIABLE')
    return 20


if __name__ == '__main__':
    sys.exit(main(*map(Path, sys.argv[1:])))
