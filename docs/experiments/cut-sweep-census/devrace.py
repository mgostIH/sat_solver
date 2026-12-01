# Throwaway: one TSV line per instance for the dev-race census.
import sys
import census

path = sys.argv[1]
nvars, clauses = census.parse(path)
clauses, units = census.root_simplify(clauses)
groups, _ = census.extract(clauses)
defs, topo, forced = census.orient(nvars, groups)
sig, upper, const = census.simulate(nvars, defs, topo, bits=2048)
strash, _, _ = census.sweep(nvars, defs, topo, census.K_MAX, 0, sig)
cut, st, _ = census.sweep(nvars, defs, topo, 6, 8, sig)
print(nvars, len(clauses), units, len(defs), upper, strash, cut, st.get("const", 0), sep="\t")
