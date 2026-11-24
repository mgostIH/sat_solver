"""Maximum matching, Hall witnesses, and a bounded clausal proof by contraction."""

from collections import defaultdict
from itertools import combinations

from cnf_evidence import Miss, PROOF_BYTES, PROOF_STEPS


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


class ScopedProof(Proof):
    """After a contraction, only the new row ALOs and column AMOs are premises."""

    def __init__(self, out, nvars):
        super().__init__(out, nvars)
        self.original = nvars
        self.active = {}
        self.deletions = 0

    def add(self, *lits):
        if len(lits) > 1 and any(abs(x) > self.original for x in lits):
            key = tuple(sorted(lits))
            if key in self.active:
                return
            self.active[key] = lits
        super().add(*lits)  # Keep RAT pivot order, not sorted lookup order.

    def close_table(self, rows, columns, budget):
        keep = {}
        for row in rows.values():
            budget.spend(len(row))
            key = tuple(sorted(row.values()))
            if key in self.active:
                keep[key] = self.active.pop(key)
        for col in columns.values():
            budget.spend(len(col) * (len(col) - 1) // 2)
            for x, y in combinations(col.values(), 2):
                key = (-x, -y) if x > y else (-y, -x)
                if key in self.active:
                    keep[key] = self.active.pop(key)
        budget.spend(len(self.active))
        for lits in self.active.values():
            line = ('d ' + ' '.join(map(str, (*lits, 0))) + '\n').encode('ascii')
            self.size += len(line)
            if self.size > self.size_limit:
                raise Miss('proof-size-cap')
            self.out.write(line)
        self.deletions += len(self.active)
        self.active = keep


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
        if isinstance(proof, ScopedProof):
            proof.close_table(rows, columns, budget)
    proof.add()
