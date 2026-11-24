"""Validate and translate native counting hints; no verdict is taken from the hint source."""

from collections import defaultdict
from dataclasses import dataclass, field
from itertools import combinations

from cnf_cutting import CuttingProof, pb_lit
from cnf_capacity import Proof, ScopedProof, emit, hall_witness, maximum_matching
from cnf_evidence import Budget, EDGES, Miss, ROWS, SCAN_WORK, clause_key

HINT_BYTES = 1024 * 1024


def read_hint(stream, nvars, nclauses):
    data = stream.read(HINT_BYTES + 1)
    if len(data) > HINT_BYTES:
        raise Miss('hint-size-cap')
    ids, groups, refuted = [], [], set()
    edges = 0
    for line in data.splitlines():
        words = line.split()
        if words[:2] != [b'c', b'certificate']:
            continue  # Native diagnostic or status; not a premise.
        if len(words) < 4 or any(len(w) > 10 or not w.removeprefix(b'-').isdigit() for w in words[3:]):
            raise Miss('bad-hint-record')
        kind, values = words[2], [int(w) for w in words[3:]]
        if kind == b'clause' and len(values) == 1 and 1 <= values[0] <= nclauses:
            ids.append(values[0])
        elif kind in (b'group', b'refuted') and values[-1] == 0 and all(0 < abs(x) <= nvars for x in values[:-1]):
            terms = values[:-1]
            if len(set(terms)) != len(terms):
                raise Miss('duplicate-hint-literal')
            edges += len(terms)
            if kind == b'group':
                groups.append(terms)
            else:
                refuted.update(terms)
        else:
            raise Miss('bad-hint-record')
        if len(ids) > ROWS or len(groups) > ROWS or edges > EDGES * 2:
            raise Miss('hint-graph-cap')
    if not ids or len(ids) != len(set(ids)):
        raise Miss('missing-or-repeated-demand')
    return ids, groups, refuted


class UnitPropagation:
    """Persistent two watches, but every query starts with exactly the original root trail."""

    def __init__(self, clauses, budget):
        self.budget = budget
        self.binary = defaultdict(list)
        self.watch = defaultdict(list)
        self.truth = set()
        self.trail = []
        self.probes = 0
        self.root_conflict = False
        for clause in clauses:
            budget.spend(len(clause) + 1)
            unique = dict.fromkeys(clause)
            c = list(unique)
            if len(c) == 0:
                self.root_conflict = True
                break
            if len(c) == 1:
                if not self.assign(c[0]):
                    self.root_conflict = True
                    break
            elif len(c) == 2:
                a, b = c
                if a != -b:
                    self.binary[a].append(b)
                    self.binary[b].append(a)
            elif not any(-x in unique for x in c):
                self.watch[c[0]].append(c)
                self.watch[c[1]].append(c)
        self.root_conflict = self.root_conflict or not self.propagate(0)
        self.root = len(self.trail)

    def assign(self, lit):
        if -lit in self.truth:
            return False
        if lit not in self.truth:
            self.truth.add(lit)
            self.trail.append(lit)
        return True

    def propagate(self, head):
        while head < len(self.trail):
            false = -self.trail[head]
            head += 1
            binaries = self.binary.get(false, ())
            self.budget.spend(len(binaries) + 1)
            for y in binaries:
                if not self.assign(y):
                    return False
            watching = self.watch.get(false, ())
            i = 0
            while i < len(watching):
                self.budget.spend()
                c = watching[i]
                if c[0] == false:
                    c[0], c[1] = c[1], c[0]
                if c[0] not in self.truth:
                    for j in range(2, len(c)):
                        if -c[j] not in self.truth:
                            self.budget.spend(j - 1)
                            c[1], c[j] = c[j], false
                            watching[i] = watching[-1]
                            watching.pop()
                            self.watch[c[1]].append(c)
                            break
                    else:
                        self.budget.spend(len(c) - 2)
                        if not self.assign(c[0]):
                            return False
                        i += 1
                    continue
                i += 1
        return True

    def probe(self, lit, second=None):
        self.reset()
        self.probes += 1
        return self.assign(lit) and (second is None or self.assign(second)) and self.propagate(self.root)

    def reset(self):
        while len(self.trail) > self.root:
            self.truth.remove(self.trail.pop())


@dataclass
class Witness:
    rows: dict             # demand index -> {group: original signed choices}
    matching: dict
    ids: list              # original one-based clause ID for each demand index
    false: set             # literals whose negations have original RUP proofs
    derived: list          # signed choice pairs proved exclusive by original BCP
    root_conflict: bool
    probes: int
    chains: dict = field(default_factory=dict)  # Only for the optional PB proof.


def validate(clauses, hint, *, flat=False):
    ids, groups, refuted = hint
    scan = Budget(SCAN_WORK, 'hint-work-cap')
    up = UnitPropagation(clauses, scan)
    if up.root_conflict:
        return Witness({}, {}, ids, set(), [], True, 0)
    relevant = {x for i in ids for x in clauses[i - 1]}
    false = {x for x in relevant if -x in up.truth}
    for x in sorted((refuted & relevant) - false):
        if up.probe(x):
            raise Miss('unproved-failed-literal')
        false.add(x)
    up.reset()
    owner = {}
    for j, group in enumerate(groups):
        for x in group:
            if x in relevant and x not in false:
                owner.setdefault(x, j)  # A choice only needs one checked capacity.
    rows, seen = [], set()
    for idx in ids:
        live = set(clauses[idx - 1]) - false
        if not live:
            return Witness({}, {}, ids, false, [], True, up.probes)
        if seen & live or not live <= owner.keys():
            raise Miss('shared-or-uncovered-choice')
        seen.update(live)
        cells = defaultdict(list)
        for x in sorted(live):
            cells[owner[x]].append(x)
        rows.append(dict(cells))
    left, right = maximum_matching(rows, scan)
    if len(left) == len(rows):
        raise Miss('not-hall-deficient')
    rows, matching = hall_witness(rows, left, right, scan)
    columns = defaultdict(list)
    for i, row in rows.items():
        for j, atoms in row.items():
            columns[j].extend((i, x) for x in atoms)
    explicit = {clause_key(-c[0], -c[1]) for c in clauses if len(c) == 2}
    derived = []
    chains = {}
    if flat:
        from cnf_chain import recognize
        # Use only physical binary clauses: normalized long clauses lack a
        # corresponding two-term VeriPB premise. Optional work is capped
        # separately so an unsuccessful chain cannot exhaust the RUP budget.
        chain_budget = Budget(100_000, 'chain-proposal-cap')
        follows = defaultdict(set)
        if len(explicit) <= chain_budget.remaining:
            chain_budget.spend(len(explicit))
            for a, b in explicit:
                if a != -b:
                    follows[a].add(-b)
                    follows[b].add(-a)
        choice_vars = {abs(x) for x in seen}
    for j, atoms in columns.items():
        if flat and follows and chain_budget.remaining > 0:
            try:
                chain = recognize([a for _, a in atoms], choice_vars, follows, chain_budget)
            except Miss:
                chain = None
            if chain is not None:
                chains[j] = chain
                continue
        scan.spend(len(atoms) * (len(atoms) - 1) // 2)
        missing = set()
        neighbors = defaultdict(list)
        for (i, a), (k, b) in combinations(atoms, 2):
            if not flat and i == k:
                continue  # DRAT reifies OR occupancy; no within-cell mutex needed.
            key = clause_key(a, b)
            if a != -b and key not in explicit:
                missing.add(key)
                neighbors[a].append((b, key))
                neighbors[b].append((a, key))
        for a, peers in neighbors.items():
            scan.spend(len(peers))
            if not any(key in missing for _, key in peers):
                continue
            conflict = not up.probe(a)
            for b, key in peers:
                if key in missing and (conflict or -b in up.truth):
                    missing.remove(key)
                    derived.append(key)
        for key in sorted(missing):
            if up.probe(*key):
                raise Miss('unproved-exclusion')
            derived.append(key)
    return Witness(rows, matching, ids, false, derived, False, up.probes, chains)


def clausal(w, clauses, nvars, stream, budget):
    if w.chains:
        raise Miss('capacity-has-only-pb-premises')
    complete = len(w.rows) > 1 and all(len(r) + 1 == len(w.rows) for r in w.rows.values())
    proof = ScopedProof(stream, nvars) if complete else Proof(stream, nvars)
    for x in sorted(w.false):
        proof.add(-x)
    if w.root_conflict:
        proof.add()
        return proof.steps, proof.size
    for a, b in w.derived:
        proof.add(-a, -b)
    rows, columns = {}, defaultdict(list)
    all_choices = {x for r in w.rows.values() for atoms in r.values() for x in atoms}
    for i, r in w.rows.items():
        row = {}
        for j, atoms in r.items():
            if len(atoms) == 1 and -atoms[0] not in all_choices:
                v = atoms[0]
            else:
                # One distinct occupancy literal per projected cell; an exact
                # OR is valid even when several of its choices can be true.
                proof.nvars += 1
                v = proof.nvars
                proof.add(-v, *atoms)
                for x in atoms:
                    proof.add(v, -x)
            row[j] = v
            columns[j].append((v, atoms))
        rows[i] = row
        if set(row.values()) != set(clauses[w.ids[i] - 1]):
            proof.add(*row.values())
    for column in columns.values():
        for (x, a), (y, b) in combinations(column, 2):
            budget.spend()
            if a == [x] and b == [y]:
                continue
            if a != [x] and b != [y]:
                for atom in a:
                    proof.add(-atom, -y)
            proof.add(-x, -y)
    emit(rows, dict(w.matching), proof, budget)
    return proof.steps, proof.size


def arithmetic(w, clauses, stream):
    proof = CuttingProof(stream, len(clauses))
    for x in sorted(w.false):
        proof.line(f'rup 1 {pb_lit(-x)} >= 1;')
    if w.root_conflict:
        proof.line('@bad rup >= 1;')
        return proof.finish('@bad')
    binary_ids = {clause_key(c[0], c[1]): str(i) for i, c in enumerate(clauses, 1) if len(c) == 2}
    for i, (a, b) in enumerate(w.derived):
        label = f'@p{i}'
        proof.line(f'{label} rup 1 {pb_lit(-a)} 1 {pb_lit(-b)} >= 1;')
        binary_ids[clause_key(-a, -b)] = label

    def pair(a, b):
        key = clause_key(-a, -b)
        if a == -b and key not in binary_ids:
            label = f'@taut{abs(a)}'
            proof.line(f'{label} rup 1 {pb_lit(a)} 1 {pb_lit(b)} >= 1;')
            binary_ids[key] = label
        if key not in binary_ids:
            raise Miss('missing-flat-exclusion')
        return binary_ids[key]

    bounds, columns = [], defaultdict(list)
    for i, r in w.rows.items():
        atoms = []
        for j, members in r.items():
            columns[j].extend(members)
            atoms.extend(members)
        idx = w.ids[i]
        if len(clauses[idx - 1]) == len(atoms):
            bounds.append(str(idx))
        else:
            tag = f'@r{i}'
            terms = ' '.join('1 ' + pb_lit(x) for x in atoms)
            proof.line(f'{tag} rup {terms} >= 1;')
            bounds.append(tag)
    for j, atoms in columns.items():
        if j in w.chains:
            from cnf_chain import bound
            bounds.append(bound(proof, j, w.chains[j], binary_ids))
        else:
            bounds.append(proof.upper(atoms, j, pair))
    proof.line('@bad pol ' + bounds[0] + ''.join(f' {x} +' for x in bounds[1:]) + ';')
    return proof.finish('@bad')
