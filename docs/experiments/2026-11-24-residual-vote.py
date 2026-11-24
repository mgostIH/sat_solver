"""Model-only experiment, see 2026-11-24-residual-vote.md. Never emit UNSAT.
Usage: uv run THIS.py random|exact|one KISSAT INPUT.cnf
"""
from collections import Counter
from pathlib import Path
import random
import runpy
from hashlib import sha256
import subprocess
import sys
import time


parity = runpy.run_path(str(Path(__file__).with_name('2026-11-24-algebra-probe.py')))


def relax(clauses):
    eqs = parity['equations'](clauses)
    encoded = {i for _, _, ids in eqs for i in ids}
    outside = {abs(v) for i, c in enumerate(clauses, 1) if i not in encoded for v in c}
    degree = Counter(x for vs, _, _ in eqs for x in vs)
    keys = sorted(v for v, n in degree.items() if n >= 4 and v not in outside)
    if not 8 <= len(keys) <= 96:
        return keys, {}, []
    const = 1 << len(keys)
    internal = {v: 1 << i for i, v in enumerate(keys)}
    outputs = {}
    removed = set()
    changed = True
    while changed:
        changed = False
        for vs, rhs, ids in eqs:
            missing = [v for v in vs if v not in internal]
            if len(missing) != 1:
                continue
            v = missing[0]
            form = rhs * const
            for x in vs:
                if x != v:
                    form ^= internal[x]
            if v in outside:
                # Do not use a boundary literal to traverse another gate.
                if v not in outputs and form % const:
                    outputs[v] = form
                    removed.update(ids)
            else:
                internal[v] = form
                removed.update(ids)
                changed = True
    return keys, outputs, [c for i, c in enumerate(clauses, 1) if i not in removed]


def witness(solver, n, clauses, signs, units=()):
    text = [f'p cnf {n} {len(clauses) + len(units)}\n']
    for clause in clauses:
        text.append(' '.join(str(lit * signs[abs(lit)]) for lit in clause) + ' 0\n')
    for lit in units:
        text.append(f'{lit * signs[abs(lit)]} 0\n')
    try:
        run = subprocess.run([solver, '-q'], input=''.join(text), text=True, capture_output=True, timeout=0.5)
    except subprocess.TimeoutExpired:
        return None
    if run.returncode in (0, 20):
        return None
    if run.returncode != 10:
        raise RuntimeError(f'Kissat exited {run.returncode}: {run.stderr[-400:]}')
    model = {}
    for line in run.stdout.splitlines():
        if line.split()[:1] != ['v']:
            continue
        for lit in map(int, line.split()[1:]):
            if lit:
                v = abs(lit)
                value = lit * signs[v] > 0
                if v in model and model[v] != value:
                    raise ValueError('contradictory model')
                model[v] = value
    return model


def sample_basis(order, rows, n, expand):
    # Row payload is a bit mask of the selected observations in its derivation.
    limit = 1 << n
    basis = [0] * n
    count = rhs = 0
    for j in order:
        mask, value = rows[j]
        row = mask * limit + (1 << count)
        while row >= limit:
            p = row.bit_length() - n - 1
            if not basis[p]:
                basis[p] = row
                rhs |= value << count
                count += 1
                break
            row ^= basis[p]
        if count == n:
            break
    if count < n:
        return
    inverse_cols = [0] * n
    expr = []
    assignment = 0
    for bit, row in enumerate(basis):
        lower = (row >> n) ^ (1 << bit)
        value = row % limit
        while lower:
            low = lower & -lower
            value ^= expr[low.bit_length() - 1]
            lower ^= low
        expr.append(value)
        assignment |= ((value & rhs).bit_count() % 2) << bit
        if expand:
            while value:
                low = value & -value
                inverse_cols[low.bit_length() - 1] |= 1 << bit
                value ^= low
    yield assignment
    if expand:
        for delta in inverse_cols:
            yield assignment ^ delta


def proposals(arm, n, rows):
    # Eight-input lookup tables give the entire vector of equation LHS values.
    tables = []
    for base in range(0, n, 8):
        cols = [sum(((mask >> (base + i)) & 1) << j for j, (mask, _) in enumerate(rows)) for i in range(8)]
        tab = [0]
        for col in cols:
            tab += [v ^ col for v in tab]
        tables.append(tab)
    target = sum(rhs << j for j, (_, rhs) in enumerate(rows))
    rng = random.Random(41731)
    order = list(range(len(rows)))
    best = []
    tried = 0
    for _ in range(2048):
        if arm == 'random':
            guesses = (rng.getrandbits(n) for _ in range(n + 1))
        else:
            rng.shuffle(order)
            guesses = sample_basis(order, rows, n, arm in ('one', 'shuffled'))
        before = tried
        for guess in guesses:
            tried += 1
            error = target
            tmp = guess
            for table in tables:
                error ^= table[tmp & 255]
                tmp >>= 8
            item = (error.bit_count(), guess)
            if (len(best) < 4 or item < best[-1]) and item not in best:
                best.append(item)
                best.sort()
                del best[4:]
        if before == tried:
            break
    return best, tried


def main(arm, solver, path):
    if arm not in ('exact', 'one', 'random', 'shuffled'):
        raise ValueError(arm)
    start = time.perf_counter()
    n, clauses = parity['read_cnf'](path)
    keys, outputs, relaxed = relax(clauses)
    print('c keys', len(keys))
    print('c observations', len(outputs))
    models = []
    guesses = []
    tried = 0
    if outputs and len(outputs) >= len(keys):
        rnd = random.Random(81937)
        for _ in range(9):
            signs = [rnd.choice((-1, 1)) for _ in range(n + 1)]
            model = witness(solver, n, relaxed, signs)
            if model is not None and all(v in model for v in outputs):
                models.append(model)
        if len(models) >= 5:
            const = 1 << len(keys)
            votes = [sum(m[v] for m in models) * 2 > len(models) for v in outputs]
            bank = bytes(m[v] for m in models for v in outputs)
            print('c vote_bank', int.from_bytes(sha256(bank).digest()[:8], 'big'))
            if arm == 'shuffled':
                random.Random(92821).shuffle(votes)
            rows = [(form % const, vote ^ bool(form & const)) for form, vote in zip(outputs.values(), votes)]
            guesses, tried = proposals(arm, len(keys), rows)
    print('c relaxed_models', len(models))
    print('c proposed', tried)
    print('c search_ms', round((time.perf_counter() - start) * 1000, 3))
    if guesses:
        print('c best_distance', guesses[0][0])
    for i, (_, a) in enumerate(guesses, 1):
        units = [v if a >> j & 1 else -v for j, v in enumerate(keys)]
        model = witness(solver, n, clauses, [1] * (n + 1), units)
        if model is not None:
            print('c completion_attempts', i)
            print('s SATISFIABLE')
            print('v', *(v if value else -v for v, value in model.items()), 0)
            return 10
    print('c completion_attempts', len(guesses))
    print('s UNKNOWN')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1], sys.argv[2], Path(sys.argv[3])))
