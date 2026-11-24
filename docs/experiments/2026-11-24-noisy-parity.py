"""SAT-only information-set sampling of XOR chains in mixed CNF. Research experiment.

uv run THIS.py informed|random KISSAT INPUT.cnf
"""
from collections import Counter, defaultdict
from pathlib import Path
import random
import runpy
import subprocess
import sys
import tempfile
import time


parity = runpy.run_path(str(Path(__file__).with_name('2026-11-24-algebra-probe.py')))


def boundary(clauses):
    eqs = parity['equations'](clauses)
    used = {i for _, _, ids in eqs for i in ids}
    residual = set()
    binary = defaultdict(set)
    for i, clause in enumerate(clauses, 1):
        if i not in used:
            for lit in clause:
                residual.add(abs(lit))
                if len(clause) == 2:
                    binary[abs(lit)].add(lit > 0)
    degree = Counter(x for vs, _, _ in eqs for x in vs)
    keys = sorted(v for v, n in degree.items() if n >= 4 and v not in residual)
    if not 8 <= len(keys) <= 96:
        return keys, []
    const = 1 << len(keys)
    forms = {v: 1 << i for i, v in enumerate(keys)}
    observations = {}
    changed = True
    while changed:
        changed = False
        for variables, rhs, _ in eqs:
            missing = [v for v in variables if v not in forms]
            if len(missing) != 1:
                continue
            v = missing[0]
            expr = const if rhs else 0
            for x in variables:
                if x != v:
                    expr ^= forms[x]
            if v in residual:
                if len(binary[v]) == 1 and expr & (const - 1):
                    preferred = not next(iter(binary[v]))
                    observations[v] = (expr & (const - 1), int(preferred) ^ int(bool(expr & const)))
            else:
                forms[v] = expr
                changed = True
    return keys, list(observations.values())


def sample(rows, n, flip):
    # First n independent observations form an information set. Dependent noisy
    # rows are not contradictions in the CNF; ignore them when fitting this sample.
    basis = [0] * n
    count = 0
    for mask, rhs in rows:
        value = mask << 1 | (rhs ^ flip)
        while value >= 2:
            p = value.bit_length() - 2
            if not basis[p]:
                basis[p] = value
                count += 1
                break
            value ^= basis[p]
        if count == n:
            break
    if count < n:
        return None
    assignment = 0
    for p, row in enumerate(basis):
        if ((row >> 1 & assignment).bit_count() ^ row) & 1:
            assignment |= 1 << p
    return assignment


def candidates(arm, rows, n):
    scores = {}
    rng = random.Random(41731)
    for trial in range(2048):
        if arm == 'informed':
            rng.shuffle(rows)
            assignment = sample(rows, n, trial % 2)
            if assignment is None:
                break  # Rank is independent of row order.
        else:
            assignment = rng.getrandbits(n)
        if assignment not in scores:
            errors = sum(((mask & assignment).bit_count() ^ rhs) & 1 for mask, rhs in rows)
            scores[assignment] = min(errors, len(rows) - errors)
    return sorted((score, a) for a, score in scores.items())[:4]


def main(arm, kissat, cnf):
    if arm not in ('informed', 'random'):
        raise ValueError(arm)
    start = time.perf_counter()
    nvars, clauses = parity['read_cnf'](cnf)
    keys, rows = boundary(clauses)
    print('c decision_bits', len(keys))
    print('c observed_bits', len(rows))
    choices = candidates(arm, rows, len(keys)) if len(rows) >= len(keys) and rows else []
    print('c search_ms', round((time.perf_counter() - start) * 1000, 3))
    if choices:
        print('c minimum_disagreements', choices[0][0])
    # Keep the original clauses. A bad guess can never certify UNSAT.
    with tempfile.TemporaryDirectory() as tmp:
        child = Path(tmp) / 'assumed.cnf'
        for i, (_, assignment) in enumerate(choices, 1):
            with child.open('w') as output:
                print('p cnf', nvars, len(clauses) + len(keys), file=output)
                for clause in clauses:
                    print(*clause, 0, file=output)
                for bit, v in enumerate(keys):
                    print(v if assignment >> bit & 1 else -v, 0, file=output)
            try:
                run = subprocess.run([kissat, '-q', str(child)], timeout=0.5, capture_output=True, text=True)
            except subprocess.TimeoutExpired:
                continue
            if run.returncode == 10:
                print('c completion_attempts', i)
                print(run.stdout, end='')
                return 10
            if run.returncode not in (0, 20):
                raise RuntimeError(f'Kissat failed with {run.returncode}: {run.stderr[-400:]}')
    print('c completion_attempts', len(choices))
    print('s UNKNOWN')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1], sys.argv[2], Path(sys.argv[3])))
