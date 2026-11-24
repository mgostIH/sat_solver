"""Find an inconsistent GF(3) combination of verified one-hot rows in a DIMACS CNF."""

from itertools import combinations

from cnf_evidence import Miss


def find(clauses, budget, max_rows=4096, max_vars=8192):
    binaries = {(min(c), max(c)) for c in clauses if len(c) == 2 and abs(c[0]) != abs(c[1])}
    groups = set()
    for c in clauses:
        if not 1 <= len(c) <= 64 or len({abs(x) for x in c}) != len(c):
            continue
        budget.spend(1 + len(c) * (len(c) - 1) // 2)
        if all((min(-a, -b), max(-a, -b)) in binaries for a, b in combinations(c, 2)):
            groups.add(tuple(sorted(c)))
            if len(groups) > max_rows:
                raise Miss('linear-row-cap')
    if not groups:
        raise Miss('no-exact-one-rows')
    rows = sorted(groups, key=lambda c: (len(c), c))
    variables = sorted({abs(x) for c in rows for x in c})
    n = len(variables)
    if n > max_vars:
        raise Miss('linear-var-cap')
    rank = {v: i for i, v in enumerate(variables)}
    rhs = 1 << n
    var_mask = rhs - 1
    pivots = {}
    operations = 0
    # Two disjoint bitsets hold field coefficients 1 and 2. Appending the
    # identity matrix gives the actual signed combination, not just a rank.
    for i, row in enumerate(rows):
        one = 1 << (n + 1 + i)
        two = 0
        constant = 1
        for x in row:
            if x > 0:
                one |= 1 << rank[x]
            else:
                two |= 1 << rank[-x]
                constant -= 1
        if constant % 3 == 1:
            one |= rhs
        elif constant % 3 == 2:
            two |= rhs
        while (live := (one | two) & var_mask):
            p = live & -live
            old = pivots.get(p)
            if old is None:
                pivots[p] = (two, one) if two & p else (one, two)
                break
            budget.spend(1 + (n + i) // 64)
            operations += 1
            a, b = old
            if one & p:
                a, b = b, a  # Subtract the normalized pivot row.
            azero = ~(a | b)
            zero = ~(one | two)
            one, two = (one & azero) | (a & zero) | (two & b), (two & azero) | (b & zero) | (one & a)
        else:
            if (one | two) & rhs:
                pos, neg = one >> (n + 1), two >> (n + 1)
                support = [(row, 1 if (pos >> j) & 1 else -1)
                           for j, row in enumerate(rows) if ((pos | neg) >> j) & 1]
                # Check the claimed dependency over original variable IDs with
                # independent scalar arithmetic before handing it to the prover.
                lhs = {}
                total = 0
                for clause, k in support:
                    total += k
                    for x in clause:
                        v = abs(x)
                        lhs[v] = lhs.get(v, 0) + (k if x > 0 else -k)
                        if x < 0:
                            total -= k
                if total % 3 == 0 or any(v % 3 for v in lhs.values()):
                    raise RuntimeError('invalid linear dependency')
                return support, dict(rows=len(rows), vars=n, rank=len(pivots), eliminations=operations,
                                     support=len(support), residue=total % 3)
    raise Miss('consistent-linear-relaxation')
