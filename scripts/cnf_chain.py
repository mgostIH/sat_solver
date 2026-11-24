"""Recognize a sufficient propagation chain for an at-most-one bound; no numbering assumptions."""

from cnf_evidence import clause_key


def recognize(atoms, choice_vars, follows, budget):
    if len(atoms) < 3:
        return None
    # Only attempt unambiguous endpoints; a missing/crowded chain is a miss,
    # not evidence that two choices can coexist. Pairwise checking is fallback.
    aux = {}
    for x in atoms:
        out = follows.get(x, ())
        budget.spend(len(out) + 1)
        aux[x] = {q for q in out if abs(q) not in choice_vars}
        if not aux[x]:
            return None
    starts = sorted(x for x in atoms if len(aux[x]) == 1)
    if not 1 <= len(starts) <= 2:
        return None
    for first in starts:
        p, = aux[first]
        initial = clause_key(-first, p)
        used = {abs(p)}
        remaining = set(atoms)
        remaining.remove(first)
        steps = []
        while remaining:
            out = follows.get(p, ())
            budget.spend(len(out) + 1)
            after = out
            if len(remaining) == 1:
                last, = remaining
                if -last in after:
                    return initial, steps, clause_key(-p, -last)
                break
            options = []
            for y in after:
                x = -y
                if x in remaining:
                    budget.spend(len(aux[x]) + 1)
                    options.extend((x, q) for q in aux[x] if q in after and abs(q) not in used)
            if len(options) != 1:
                break
            x, q = options[0]
            steps.append((clause_key(-p, -x), clause_key(-p, q), clause_key(-x, q)))
            used.add(abs(q))
            remaining.remove(x)
            p = q
    return None


def bound(proof, column, cert, ids):
    initial, steps, final = cert
    bounds = [ids[initial]]
    for i, (exclusive, carries, enters) in enumerate(steps):
        # Add the three original binaries as PB constraints and round up by
        # two. This proves q >= previous + choice, not just each implication.
        name = f'@s{column}_{i}'
        proof.line(f'{name} pol {ids[exclusive]} {ids[carries]} + {ids[enters]} + 2 d;')
        bounds.append(name)
    bounds.append(ids[final])
    name = f'@cap{column}'
    proof.line(f'{name} pol ' + bounds[0] + ''.join(f' {x} +' for x in bounds[1:]) + ';')
    return name
