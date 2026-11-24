"""Clausal certificates for modulo-three dependencies of original exact-one constraints."""

from collections import defaultdict, deque
from itertools import combinations

from cnf_evidence import Budget, EDGES, Miss, PROOF_BYTES, PROOF_STEPS, PROOF_WORK, ROWS, SCAN_WORK, clause_key

T = 1 << 60  # Private constant in the BDD, never a DIMACS literal.
EMPTY = (T, -T, -T)


def component(clauses, budget):
    binary = {clause_key(*c) for c in clauses if len(c) == 2 and abs(c[0]) != abs(c[1])}
    if not binary:
        raise Miss('no-mutexes')
    long, opposite = defaultdict(int), defaultdict(int)
    for c in clauses:
        if len(c) != 2:
            for x in c:
                long[x] += 1
    for a, b in binary:
        opposite[-a] += 1
        opposite[-b] += 1
    for orient in (1, -1, 0):
        def eligible(x):
            if orient:
                return orient * x > 0
            return (long[x], opposite[x], x > 0) > (long[-x], opposite[-x], x < 0)
        vertices = set()
        for c in clauses:
            if not 1 <= len(c) <= 64 or not all(eligible(x) for x in c):
                continue
            if len(set(c)) != len(c):
                continue
            budget.spend(len(c) * (len(c) - 1) // 2 + 1)
            if all(clause_key(-a, -b) in binary for a, b in combinations(c, 2)):
                vertices.add(tuple(sorted(c)))
        if not vertices or len(vertices) > ROWS:
            continue
        rows = sorted(vertices)
        ends = defaultdict(list)
        for i, c in enumerate(rows):
            for x in c:
                ends[x].append(i)
        if len(ends) > EDGES:
            continue
        graph = [[] for _ in rows]
        invalid = set()
        for adjacent in ends.values():
            if len(adjacent) != 2:
                invalid.update(adjacent)
            else:
                u, v = adjacent
                graph[u].append(v)
                graph[v].append(u)
        colors = {}
        for root in range(len(rows)):
            if root in colors:
                continue
            colors[root] = 1
            order, queue = [], deque([root])
            valid = True
            while queue:
                u = queue.popleft()
                order.append(u)
                valid &= u not in invalid
                for v in graph[u]:
                    if v not in colors:
                        colors[v] = -colors[u]
                        queue.append(v)
                    elif colors[v] == colors[u]:
                        valid = False
            if valid and sum(colors[u] for u in order) % 3:
                return rows, graph, colors, order
    raise Miss('no-closed-imbalanced-component')


class ScopedProof:
    """One epoch proves one equation. Keep its result, not its derivation."""

    def __init__(self, nvars, budget, step_limit, size_limit):
        self.step_limit = step_limit
        self.size_limit = size_limit
        self.original_vars = self.nvars = nvars
        self.budget = budget
        self.indices = {}
        self.clauses = []
        self.last = []
        self.ends = []
        self.definitions = {}
        self.size = self.deletions = 0

    def add(self, *lits):
        self.budget.spend()
        key = tuple(sorted(lits))
        idx = self.indices.get(key)
        if idx is None:
            idx = len(self.clauses)
            if idx >= self.step_limit:
                raise Miss('proof-step-cap')
            self.indices[key] = idx
            self.clauses.append(lits)  # Retain first-add order, including its RAT pivot.
            self.last.append(len(self.ends))
        else:
            self.last[idx] = len(self.ends)
        return idx

    def close_epoch(self, *equations):
        epoch = len(self.ends)
        for equation in equations:
            self.budget.spend(len(equation))
            for _, suffix in equation.values():
                for node in suffix:
                    for idx in self.definitions.get(abs(node), ()):
                        self.last[idx] = epoch
        self.ends.append(len(self.clauses))

    def serialize(self, stream):
        # Original clauses and units are never deleted, including aliases of
        # original clauses rediscovered as intermediate implications.
        dead = [[] for _ in self.ends]
        for idx, epoch in enumerate(self.last):
            clause = self.clauses[idx]
            if epoch + 1 < len(self.ends) and len(clause) > 1 and any(abs(x) > self.original_vars for x in clause):
                dead[epoch].append(idx)
        def emit_line(prefix, clause):
            self.budget.spend()
            line = (prefix + ' '.join(map(str, (*clause, 0))) + '\n').encode('ascii')
            self.size += len(line)
            if self.size > self.size_limit:
                raise Miss('proof-byte-cap')
            stream.write(line)
        begin = 0
        for end, remove in zip(self.ends, dead, strict=True):
            for idx in range(begin, end):
                emit_line('', self.clauses[idx])
            for idx in remove:
                emit_line('d ', self.clauses[idx])
            self.deletions += len(remove)
            begin = end


class Diagram:
    def __init__(self, proof, choices):
        self.proof = proof
        self.choices = choices
        self.nodes = {}
        self.joins = 0

    def clause(self, *lits):
        kept = []
        for x in lits:
            if x == T or -x in kept:
                return
            if x != -T and x not in kept:
                kept.append(x)
        return self.proof.add(*kept)

    def ite(self, x, hi, lo):
        if hi == lo:
            return lo
        if hi == T and lo == -T:
            return x
        if hi == -T and lo == T:
            return -x
        key = (x, hi, lo)
        if key not in self.nodes:
            self.proof.nvars += 1
            v = self.proof.nvars
            self.nodes[key] = v
            # Fresh pivot first; all opposite-polarity resolvents tautological.
            ids = (self.clause(-v, -x, hi), self.clause(-v, x, lo),
                   self.clause(v, -x, -hi), self.clause(v, x, -lo))
            self.proof.definitions[v] = tuple(idx for idx in ids if idx is not None)
        return self.nodes[key]

    def level(self, i, k, tail):
        x = self.choices[i]
        self.proof.budget.spend(3)
        return tuple(self.ite(x, tail[(r - k) % 3], tail[r]) for r in range(3))

    def vertex(self, terms, guards, target):
        steps, suffix = {}, EMPTY
        for i, coefficient in sorted(terms, reverse=True):
            suffix = self.level(i, coefficient, suffix)
            steps[i] = (coefficient, suffix)
        root = suffix[target]
        # Each edge implies this residue: the original AMOs force the other
        # choices false. The original ALO then implies the residue outright.
        for lit in guards:
            self.clause(-lit, root)
        self.clause(root)
        self.proof.close_epoch(steps)
        return steps, target

    def combine(self, lhs, rhs):
        self.joins += 1
        left, a = lhs
        right, b = rhs
        keys = sorted(left.keys() | right.keys())
        demand = {(a, b)}
        levels = []
        # Only generate implications used in the two Shannon branches of the
        # requested root implication. At most nine pairs per variable.
        for i in keys:
            self.proof.budget.spend(len(demand) + 1)
            k = left[i][0] if i in left else 0
            m = right[i][0] if i in right else 0
            levels.append((i, (k + m) % 3, demand))
            demand = demand | {((s - k) % 3, (t - m) % 3) for s, t in demand}
        l = r = out = EMPTY
        steps = {}
        for i, coeff, demand in reversed(levels):
            if i in left:
                l = left[i][1]
            if i in right:
                r = right[i][1]
            if coeff:
                out = self.level(i, coeff, out)
                steps[i] = (coeff, out)
            x = self.choices[i]
            for s, t in demand:
                # Under x=false the low-child implication is already proved.
                # The bridge forces x=true in the RUP check of its parent.
                consequence = (-l[s], -r[t], out[(s + t) % 3])
                self.clause(x, *consequence)
                self.clause(*consequence)
        target = (a + b) % 3
        self.clause(out[target])
        self.proof.close_epoch(left, right, steps)
        return steps, target


def separator_tree(graph, nodes, budget):
    if len(nodes) == 1:
        return nodes[0]
    members = set(nodes)

    def visit(start):
        seen, order = {start}, []
        queue = deque([start])
        while queue:
            u = queue.popleft()
            order.append(u)
            budget.spend(len(graph[u]) + 1)
            for v in graph[u]:
                if v in members and v not in seen:
                    queue.append(v)
                    seen.add(v)
        return order

    ordered = visit(visit(nodes[0])[-1])
    # A previous cut may split an induced component: never omit an island.
    if len(ordered) == len(nodes):
        cut = len(nodes) // 2
        lo, hi = ordered[:cut], ordered[cut:]
    else:
        used = set(ordered)
        lo, hi = ordered, [u for u in nodes if u not in used]
        # Keep the recursive stack logarithmic even for many isolated islands.
        if min(len(lo), len(hi)) < len(nodes) // 4:
            ordered = lo + hi
            cut = len(nodes) // 2
            lo, hi = ordered[:cut], ordered[cut:]
    return separator_tree(graph, lo, budget), separator_tree(graph, hi, budget)


def linear_component(clauses, budget):
    from cnf_linear import find

    support, _ = find(clauses, budget)
    rows = [row for row, _ in support]
    weights = [k for _, k in support]
    graph = [[] for _ in rows]
    owners = defaultdict(list)
    for i, row in enumerate(rows):
        for x in row:
            owners[abs(x)].append(i)
    # Incidence rings only order the merges; they are not an inference rule.
    for ids in owners.values():
        for i, j in zip(ids, ids[1:]):
            graph[i].append(j)
            graph[j].append(i)
    return rows, graph, weights, list(range(len(rows)))


def emit(clauses, nvars, stream, *, linear=False, step_limit=PROOF_STEPS, size_limit=PROOF_BYTES, budget=None):
    scan = budget if budget is not None else Budget(SCAN_WORK, 'scan-work-cap')
    if linear:
        rows, graph, colors, vertices = linear_component(clauses, scan)
    else:
        rows, graph, colors, vertices = component(clauses, scan)
    if budget is None:
        budget = Budget(PROOF_WORK, 'proof-work-cap')
    tree = separator_tree(graph, vertices, budget)
    choices, rank = [], {}

    def register(node):
        if isinstance(node, tuple):
            register(node[0])
            register(node[1])
        else:
            for x in rows[node]:
                if linear:
                    x = abs(x)
                if x not in rank:
                    rank[x] = len(choices)
                    choices.append(x)
    register(tree)
    proof = ScopedProof(nvars, budget, step_limit, size_limit)
    bdd = Diagram(proof, choices)

    def reduce(node):
        if isinstance(node, tuple):
            return bdd.combine(reduce(node[0]), reduce(node[1]))
        row, weight = rows[node], colors[node]
        if linear:
            terms = [(rank[abs(x)], weight if x > 0 else -weight) for x in row]
            target = weight * (1 - sum(x < 0 for x in row)) % 3
        else:
            terms = [(rank[x], weight) for x in row]
            target = weight % 3
        return bdd.vertex(terms, row, target)
    steps, residue = reduce(tree)
    if steps or residue == 0:
        raise Miss('not-a-closed-contradiction')
    proof.serialize(stream)
    return dict(vertices=len(vertices), edges=len(choices), residue=residue, nodes=len(bdd.nodes),
                joins=bdd.joins, steps=len(proof.clauses), deletions=proof.deletions, bytes=proof.size)

