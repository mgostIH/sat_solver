# Throwaway: write a CNF that is unsatisfiable iff every merge of the census follows
# from the clauses that define the chosen gates (a satisfiable subset of the input).
import sys
from collections import defaultdict
from itertools import combinations

import census


def lit(code):
    return -(code >> 1) if code & 1 else code >> 1


def main():
    path, k, n, out = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
    nvars, clauses = census.parse(path)
    clauses, _ = census.root_simplify(clauses)
    groups, _ = census.extract(clauses)
    defs, topo, _ = census.orient(nvars, groups)
    sig, _, _ = census.simulate(nvars, defs, topo)
    census.sweep(nvars, defs, topo, k, n, sig)
    merges = census.sweep.merges
    by_vars = defaultdict(list)
    for c in clauses:
        by_vars[tuple(l >> 1 for l in c)].append(c)
    keep = set()
    for v in defs:
        vs = census.orient.group_vars[v]
        if len(vs) > 5:
            # wide AND: the long clause and its binaries
            for c in by_vars[vs]:
                keep.add(c)
            for a, b in combinations(vs, 2):
                keep.update(by_vars.get((a, b), ()))
            continue
        for size in range(2, len(vs) + 1):
            for idx in combinations(range(len(vs)), size):
                keep.update(by_vars.get(tuple(vs[i] for i in idx), ()))
    lines = [" ".join(str(lit(l)) for l in c) + " 0" for c in sorted(keep)]
    true_var = nvars + 1  # stands for the constant
    lines.append(f"{true_var} 0")
    sel = []
    for i, (v, r) in enumerate(merges):
        d = nvars + 2 + i
        sel.append(d)
        other = lit(r) if r >> 1 else (true_var if r & 1 else -true_var)
        # d -> (v != other)
        lines.append(f"-{d} {v} {other} 0")
        lines.append(f"-{d} -{v} {-other} 0")
    lines.append(" ".join(map(str, sel)) + " 0")
    with open(out, "w") as f:
        f.write(f"p cnf {nvars + 1 + len(merges)} {len(lines)}\n")
        f.write("\n".join(lines) + "\n")
    with open(out + ".defs", "w") as f:
        f.write(f"p cnf {nvars} {len(keep)}\n")
        f.write("\n".join(lines[: len(keep)]) + "\n")
    print(f"{path}: {len(keep)} defining clauses of {len(clauses)}, {len(merges)} merges -> {out}")


main()
