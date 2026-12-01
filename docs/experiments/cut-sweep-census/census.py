# Throwaway census: how many equivalences does cut sweeping (Een 2007) find on the
# gate DAG recoverable from a CNF, against structural hashing and against the
# random-simulation upper bound on the same DAG? Not project code.
#
# Gates: any variable that the clauses over at most five variables define as a
# function of the others (covers AND2/OR2/XOR/ITE/MAJ and redundant encodings),
# plus AND gates of any width in Tseitin form.
import random
import sys
import time
from collections import defaultdict
from itertools import combinations, product


def parse(path):
    clauses, cur, nvars = [], [], 0
    for line in open(path):
        if not line.strip() or line[0] in "cp%":
            continue
        for tok in line.split():
            x = int(tok)
            if x == 0:
                clauses.append(cur)
                cur = []
            else:
                nvars = max(nvars, abs(x))
                cur.append(2 * abs(x) + (x < 0))
    return nvars, clauses


def root_simplify(clauses):
    val = {}
    out = [sorted(set(c)) for c in clauses]
    out = [c for c in out if not any(c[i] ^ 1 == c[i + 1] for i in range(len(c) - 1))]
    changed = True
    while changed:
        changed = False
        nxt = []
        for c in out:
            if any(val.get(l) is True for l in c):
                continue
            c2 = [l for l in c if val.get(l) is None]
            if len(c2) == 1:
                val[c2[0]] = True
                val[c2[0] ^ 1] = False
                changed = True
                continue
            if len(c2) != len(c):
                changed = True
            nxt.append(c2)
        out = nxt
    return list(set(map(tuple, out))), len(val) // 2


K_MAX = 12
FULL = [(1 << (1 << n)) - 1 for n in range(K_MAX + 2)]
P = [[0] * n for n in range(K_MAX + 2)]
for n in range(1, K_MAX + 2):
    for j in range(n):
        block = ((1 << (1 << j)) - 1) << (1 << j)
        t = 0
        for r in range(1 << (n - j - 1)):
            t |= block << (r << (j + 1))
        P[n][j] = t
SW = [[P[n][i] & (FULL[n] ^ P[n][i + 1]) for i in range(n - 1)] for n in range(K_MAX + 2)]


def swap(t, n, i):
    """Exchange variables i and i+1 of an n-variable truth table."""
    m = SW[n][i]
    s = 1 << i
    return (t & (FULL[n] ^ (m | (m << s)))) | ((t & m) << s) | ((t >> s) & m)


INS = {}


def insert(t, n, p):
    """Add an ignored variable at position p of an n-variable truth table."""
    key = (t, n, p)
    r = INS.get(key)
    if r is None:
        r = t | (t << (1 << n))
        for i in range(n - 1, p - 1, -1):
            r = swap(r, n + 1, i)
        INS[key] = r
    return r


def expand(f, l1, l):
    if len(l1) == len(l):
        return f
    j, cur, n1 = 0, len(l1), len(l1)
    for pos, leaf in enumerate(l):
        if j < n1 and l1[j] == leaf:
            j += 1
        else:
            f = insert(f, cur, pos)
            cur += 1
    return f


def reduce_support(leaves, f):
    n = len(leaves)
    i = n - 1
    while i >= 0:
        low = FULL[n] ^ P[n][i]
        if (f & low) == ((f >> (1 << i)) & low):
            for j in range(i, n - 1):
                f = swap(f, n, j)
            n -= 1
            f &= FULL[n]
            leaves = leaves[:i] + leaves[i + 1 :]
        i -= 1
    return leaves, f


def extract(clauses):
    """Constraint groups: (kind, definable outputs, vars, payload)."""
    by_vars = defaultdict(list)
    bins = set()
    for c in clauses:
        if len(c) <= 5:
            by_vars[tuple(l >> 1 for l in c)].append(c)
        if len(c) == 2:
            bins.add(c)
    groups = []
    counts = defaultdict(int)
    for vs in by_vars:
        n = len(vs)
        if n < 2 or len(set(vs)) != n:
            continue
        allowed = FULL[n]
        for size in range(2, n + 1):
            for idx in combinations(range(n), size):
                for c in by_vars.get(tuple(vs[i] for i in idx), ()):
                    # the clause excludes the assignments that falsify all its literals
                    bad = FULL[n]
                    for i, l in zip(idx, c):
                        bad &= P[n][i] if l & 1 else FULL[n] ^ P[n][i]
                    allowed &= FULL[n] ^ bad
        outs = {}
        for i in range(n):
            low = FULL[n] ^ P[n][i]
            a0 = allowed & low
            a1 = (allowed >> (1 << i)) & low
            if a0 ^ a1 != low:
                continue  # some input assignment allows both or neither value
            f = a1
            for j in range(i, n - 1):
                f = swap(f, n, j)
            f &= FULL[n - 1]
            ins = vs[:i] + vs[i + 1 :]
            outs[vs[i]] = reduce_support(ins, f)
        if outs:
            groups.append(("LUT", outs, vs))
            counts[f"lut{n - 1}"] += 1
    for c in clauses:
        if not 6 <= len(c) <= 64:
            continue
        for o in c:
            if all(x == o or ((o ^ 1, x ^ 1) if o < x else (x ^ 1, o ^ 1)) in bins for x in c):
                ins = tuple(sorted(x ^ 1 for x in c if x != o))
                groups.append(("AND", {o >> 1: (ins, bool(o & 1))}, tuple(l >> 1 for l in c)))
                counts["wide_and"] += 1
    return groups, counts


def orient(nvars, groups):
    """Level the groups: a group defines its last unknown variable. Acyclic by construction."""
    definable = set()
    occ = defaultdict(list)
    for g, (_, outs, vs) in enumerate(groups):
        definable.update(outs)
        for v in vs:
            occ[v].append(g)
    known = [False] * (nvars + 1)
    unknown = [len(vs) for _, _, vs in groups]
    defs = {}
    orient.group_vars = {}
    topo = []
    ready = []

    def learn(v):
        known[v] = True
        topo.append(v)
        for g in occ[v]:
            unknown[g] -= 1
            if unknown[g] == 1:
                ready.append(g)

    for v in range(1, nvars + 1):
        if v not in definable:
            learn(v)
    forced = 0
    pending = sorted(definable, reverse=True)
    while True:
        while ready:
            g = ready.pop()
            kind, outs, vs = groups[g]
            rest = [v for v in vs if not known[v]]
            if len(rest) == 1 and rest[0] in outs:
                defs[rest[0]] = (kind, outs[rest[0]])
                orient.group_vars[rest[0]] = vs
                learn(rest[0])
        while pending and known[pending[-1]]:
            pending.pop()
        if not pending:
            break
        forced += 1
        learn(pending.pop())
    return defs, topo, forced


def merge_leaves(a, b, k):
    if a == b:
        return a
    s = set(a)
    s.update(b)
    if len(s) > k:
        return None
    return tuple(sorted(s))


def apply_lut(table, args, full):
    res = 0
    for m in range(1 << len(args)):
        if (table >> m) & 1:
            term = full
            for i, g in enumerate(args):
                term &= g if (m >> i) & 1 else full ^ g
            res |= term
    return res


# Een, section 3.3: a single-fanout node need not be a cut leaf. On CNF-derived gates the
# fanout counts go stale as merges add sharing; CUT_NO_FANOUT_RULE=1 switches the rule off.
FANOUT_RULE = not __import__("os").environ.get("CUT_NO_FANOUT_RULE")


def sweep(nvars, defs, topo, k, ncuts, sigs):
    """ncuts == 0 is structural hashing: only the depth-one cut of a gate is hashed."""
    rep = list(range(0, 2 * nvars + 2, 2))  # var -> literal code of its representative

    def find(lit):
        v, s = lit >> 1, lit & 1
        while rep[v] != 2 * v:
            s ^= rep[v] & 1
            v = rep[v] >> 1
        return 2 * v + s

    fo = [0] * (nvars + 1)
    for kind, payload in defs.values():
        for x in payload[0]:
            fo[x >> 1 if kind == "AND" else x] += 1
    cuts = {0: [((), 0, 0)]}
    table = {}
    wide = {}
    stats = defaultdict(int)
    hist = defaultdict(int)
    limit = max(1, ncuts)

    def quality(leaves):
        return sum(1.0 / max(1, fo[x]) for x in leaves)

    def funcs(lit):
        r = find(lit)
        v, s = r >> 1, r & 1
        cs = cuts.get(v)
        if cs is None:
            cs = cuts[v] = [((v,), 2, 0)]
        out = []
        for leaves, tt, inv in cs:
            # Een 3.3: a single-fanout node need not be a leaf.
            if FANOUT_RULE and ncuts > 0 and leaves == (v,) and fo[v] < 2:
                continue
            out.append((leaves, tt ^ FULL[len(leaves)] if inv ^ s else tt))
        return out

    def prune(items, cap):
        items = list(dict.fromkeys(items))
        if len(items) > cap:
            items.sort(key=lambda c: (quality(c[0]), len(c[0])))
            del items[cap:]
        return items

    def merge_into(v, target):
        target = find(target)
        rep[v] = target
        fo[target >> 1] += fo[v]

    for v in topo:
        d = defs.get(v)
        if d is None:
            continue
        kind, payload = d
        out_neg = False
        if kind == "AND":
            ins, out_neg = payload
            if len(ins) > k:
                key = tuple(sorted(find(l) for l in ins))
                if key in wide:
                    merge_into(v, wide[key] ^ out_neg)
                    stats["wide"] += 1
                else:
                    wide[key] = 2 * v + out_neg
                continue
            res = funcs(ins[0])
            for pos, lit in enumerate(ins[1:]):
                nxt = []
                for (l1, f1), (l2, f2) in product(res, funcs(lit)):
                    l3 = merge_leaves(l1, l2, k)
                    if l3 is None:
                        continue
                    nxt.append(reduce_support(l3, expand(f1, l1, l3) & expand(f2, l2, l3)))
                last = pos == len(ins) - 2
                res = prune(nxt, 1 << 30 if last else 4 * limit)
        else:
            ins, lut = payload
            if not ins:
                merge_into(v, lut & 1)
                stats["const"] += 1
                continue
            # partial tuples: leaves plus every input function expanded to them
            acc = [(l, (f,)) for l, f in funcs(2 * ins[0])]
            for x in ins[1:]:
                nxt = []
                for (l1, fs), (l2, f2) in product(acc, funcs(2 * x)):
                    l3 = merge_leaves(l1, l2, k)
                    if l3 is None:
                        continue
                    nxt.append((l3, tuple(expand(f, l1, l3) for f in fs) + (expand(f2, l2, l3),)))
                acc = prune(nxt, 4 * limit * limit)
            res = [reduce_support(l, apply_lut(lut, fs, FULL[len(l)])) for l, fs in acc]
        merged = False
        final = []
        for leaves, f in prune(res, 1 << 30):
            n = len(leaves)
            if out_neg:
                f ^= FULL[n]
            if n == 0:
                merge_into(v, 1 if f else 0)
                stats["const"] += 1
                merged = True
                break
            if n == 1:
                merge_into(v, 2 * leaves[0] + (f == 1))
                stats["alias"] += 1
                merged = True
                break
            inv = f & 1
            final.append((leaves, f ^ FULL[n] if inv else f, inv))
        if merged:
            continue
        for leaves, tt, inv in final:
            hit = table.get((leaves, tt))
            if hit is not None:
                merge_into(v, hit ^ inv)
                stats["cut"] += 1
                hist[len(leaves)] += 1
                merged = True
                break
        if merged:
            continue
        if len(final) > limit:
            final.sort(key=lambda c: (quality(c[0]), len(c[0])))
            del final[limit:]
        for leaves, tt, inv in final:
            table.setdefault((leaves, tt), 2 * v + inv)
        cuts[v] = [((v,), 2, 0)] + (final if ncuts > 0 else [])
    mask = sigs[0]
    merged_total = 0
    for v in range(1, nvars + 1):
        if rep[v] == 2 * v:
            continue
        merged_total += 1
        r = find(2 * v)
        base = sigs[r >> 1] if r >> 1 else 0
        assert sigs[v] == base ^ (mask if r & 1 else 0), f"unsound merge {v} -> {r}"
    sweep.merges = [(v, find(2 * v)) for v in range(1, nvars + 1) if rep[v] != 2 * v]
    return merged_total, dict(stats), dict(sorted(hist.items()))


def simulate(nvars, defs, topo, bits=4096, seed=1):
    rng = random.Random(seed)
    mask = (1 << bits) - 1
    sig = [0] * (nvars + 1)
    sig[0] = mask  # slot 0 carries the mask
    for v in topo:
        d = defs.get(v)
        if d is None:
            sig[v] = rng.getrandbits(bits)
            continue
        kind, payload = d
        if kind == "AND":
            r = mask
            for l in payload[0]:
                r &= sig[l >> 1] ^ (mask if l & 1 else 0)
            sig[v] = r ^ (mask if payload[1] else 0)
        else:
            sig[v] = apply_lut(payload[1], [sig[x] for x in payload[0]], mask)
    classes = defaultdict(int)
    for v in range(1, nvars + 1):
        classes[min(sig[v], sig[v] ^ mask)] += 1
    const = classes.get(0, 0)
    classes[0] += 1  # the constant itself
    upper = sum(n - 1 for n in classes.values())
    return sig, upper, const


def selftest():
    rng = random.Random(7)
    for _ in range(2000):
        n = rng.randint(1, 7)
        l = tuple(sorted(rng.sample(range(100), n)))
        l1 = tuple(x for x in l if rng.random() < 0.6)
        f = rng.getrandbits(1 << len(l1))
        g = expand(f, l1, l)
        for m in range(1 << n):
            sub = sum(((m >> l.index(x)) & 1) << i for i, x in enumerate(l1))
            assert (g >> m) & 1 == (f >> sub) & 1
        l2, h = reduce_support(l, g)
        assert set(l2) <= set(l1)
        assert expand(h, l2, l) == g
    # z = x & y and z = x ^ y as CNF, each in the minimal encoding
    for cnf, want in (([[-3, 1], [-3, 2], [3, -1, -2]], 0b1000), ([[-3, 1, 2], [-3, -1, -2], [3, -1, 2], [3, 1, -2]], 0b0110)):
        cls = [tuple(sorted(2 * abs(x) + (x < 0) for x in c)) for c in cnf]
        groups, _ = extract(cls)
        got = [g for g in groups if g[2] == (1, 2, 3)][0][1]
        assert got[3] == ((1, 2), want), got


def main():
    selftest()
    path = sys.argv[1]
    configs = [tuple(map(int, a.split(","))) for a in sys.argv[2:]] or [(4, 4), (6, 8), (8, 8)]
    nvars, clauses = parse(path)
    clauses, units = root_simplify(clauses)
    groups, counts = extract(clauses)
    defs, topo, forced = orient(nvars, groups)
    kinds = defaultdict(int)
    for kind, payload in defs.values():
        kinds[kind if kind == "AND" else f"lut{len(payload[0])}"] += 1
    print(f"vars {nvars} clauses {len(clauses)} root_units {units}")
    print(f"groups {dict(sorted(counts.items()))} | defined {len(defs)} {dict(sorted(kinds.items()))} forced_inputs {forced}")
    sig, upper, const = simulate(nvars, defs, topo)
    print(f"simulation upper bound on merges (4096 patterns): {upper} (constant-looking: {const})")
    t = time.time()
    m, st, hist = sweep(nvars, defs, topo, K_MAX, 0, sig)
    print(f"strash            merged {m:6d}  {st}  {time.time() - t:.1f}s", flush=True)
    for k, n in configs:
        t = time.time()
        m, st, hist = sweep(nvars, defs, topo, k, n, sig)
        print(f"cutsweep k={k:2d} N={n:2d} merged {m:6d}  {st} cut_sizes {hist}  {time.time() - t:.1f}s", flush=True)


if __name__ == "__main__":
    main()
