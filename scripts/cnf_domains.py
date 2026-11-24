"""Find a common capacity labeling for disjoint domain clauses by propagation, independent of signs."""

from collections import defaultdict

from cnf_evidence import Budget, EDGES, Miss, ROWS, SCAN_WORK
from cnf_hint import UnitPropagation


def clique(adj, candidates, need, budget):
    """Bounded DFS on bitset intersections; depth <= the bounded domain width."""
    if need == 0:
        return []
    while candidates.bit_count() >= need:
        bit = candidates & -candidates
        candidates ^= bit
        v = bit.bit_length() - 1
        budget.spend(1 + len(adj) // 64)
        result = clique(adj, candidates & adj[v], need - 1, budget)
        if result is not None:
            result.append(v)
            return result
    return None


def discover(clauses):
    budget = Budget(SCAN_WORK, 'domain-discovery-cap')
    rows, ids, owner = [], [], {}
    sizes = defaultdict(list)
    seen_vars = set()
    for idx, c in enumerate(clauses, 1):
        if len(c) < 3:
            continue
        if len(c) > 64 or len(rows) == ROWS or len(owner) + len(c) > EDGES:
            raise Miss('domain-shape-cap')
        vs = {abs(x) for x in c}
        if len(vs) != len(c) or not vs.isdisjoint(seen_vars):
            raise Miss('overlapping-long-domains')
        i = len(rows)
        sizes[len(c)].append(i)
        seen_vars.update(vs)
        owner.update((x, i) for x in c)
        rows.append(c)
        ids.append(idx)
    viable = {k for k, candidates in sizes.items() if len(candidates) > k}
    if not viable:
        raise Miss('too-few-equal-domains')
    up = UnitPropagation(clauses, budget)
    if up.root_conflict:
        return [ids[0]], [], set()
    edges = {x: set() for x, i in owner.items() if len(rows[i]) in viable}
    inactive = set()
    for a, neighbors in edges.items():
        if owner[a] in inactive:
            continue
        if not up.probe(a):
            # This row no longer has its declared uniform width. Other rows
            # can still witness a deficit; don't discard their exclusions.
            inactive.add(owner[a])
            continue
        for pos in range(up.root, len(up.trail)):
            other = -up.trail[pos]
            if other in edges and owner[other] != owner[a]:
                neighbors.add(other)
                edges[other].add(a)
        budget.spend(len(up.trail) - up.root)
    for size in sorted(viable):
        anchors = sorted((i for i in sizes[size] if i not in inactive),
                         key=lambda i: -min(len(edges[x]) for x in rows[i]))
        for root in anchors:
            base = rows[root]
            if any(len(edges[x]) < size for x in base):
                continue
            # For each anchor value, retain only rows with ONE excluded value
            # for that slot. A complete permutation aligns the two domains.
            by_row = defaultdict(list)
            for x in base:
                hits = {}
                budget.spend(len(edges[x]) + 1)
                for y in edges[x]:
                    i = owner[y]
                    if i not in inactive and len(rows[i]) == size:
                        hits[i] = y if i not in hits else None
                for i, y in hits.items():
                    if y is not None:
                        by_row[i].append(y)
            aligned = [(i, values) for i, values in sorted(by_row.items())
                       if len(values) == size and len(set(values)) == size]
            if len(aligned) < size:
                continue
            adj = [0] * len(aligned)
            for j, (_, ys) in enumerate(aligned):
                for k in range(j):
                    budget.spend(size)
                    if all(z in edges[y] for y, z in zip(ys, aligned[k][1], strict=True)):
                        adj[j] |= 1 << k
                        adj[k] |= 1 << j
            selected = clique(adj, (1 << len(adj)) - 1, size, budget)
            if selected is not None:
                domains = [(root, base)] + [aligned[i] for i in selected]
                selected_ids = [ids[i] for i, _ in domains]
                groups = list(zip(*(lits for _, lits in domains), strict=True))
                return selected_ids, groups, set()
    raise Miss('no-consistent-overfull-clique')
