# Throwaway: input CNF plus the census merges as binary equivalences / units (all implied).
import sys
import census

path, k, n, out = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
nvars, clauses = census.parse(path)
simp, _ = census.root_simplify(clauses)
groups, _ = census.extract(simp)
defs, topo, _ = census.orient(nvars, groups)
sig, _, _ = census.simulate(nvars, defs, topo)
census.sweep(nvars, defs, topo, k, n, sig)
lit = lambda c: -(c >> 1) if c & 1 else c >> 1
extra = []
for v, r in census.sweep.merges:
    if r >> 1 == 0:
        extra.append(f"{v if r & 1 else -v} 0")
    else:
        extra.append(f"{-v} {lit(r)} 0")
        extra.append(f"{v} {-lit(r)} 0")
with open(out, "w") as f:
    f.write(f"p cnf {nvars} {len(clauses) + len(extra)}\n")
    for c in clauses:
        f.write(" ".join(str(lit(l)) for l in c) + " 0\n")
    f.write("\n".join(extra) + "\n")
print(out, len(census.sweep.merges), "merges")
