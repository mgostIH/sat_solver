"""Audit the measured residual-vote assumptions against the actual confirmation files.

uv run THIS.py DIR   # DIR holds vote-23??.jsonl and vote-23??/gen-*.cnf
"""
import hashlib
import json
from pathlib import Path
import runpy
import sys


solver = runpy.run_path(str(Path(__file__).with_name('2026-11-24-residual-vote.py')))
root = Path(sys.argv[1])
print('input\tinput_sha256\tkeys\tobservations\trank\tretained_clauses\texact_provenance_match\tvote_bank\texact_proposals\tone_proposals')
for seed in range(2301, 2306):
    records = [json.loads(line) for line in (root / f'vote-{seed}.jsonl').read_text().splitlines()]
    for n in (32, 48):
        path = root / f'vote-{seed}/gen-{n}-{seed}.cnf'
        input_hash = hashlib.sha256(path.read_bytes()).hexdigest()
        matches = [r for r in records if r['instance']['sha256'] == input_hash]
        assert len(matches) == 7 and len({r['solver']['name'] for r in matches}) == 7
        rows = {r['solver']['name']: r['solver_stats'] for r in matches}
        _, cnf = solver['parity']['read_cnf'](path)
        keys, outputs, measured = solver['relax'](cnf)
        eqs = solver['parity']['equations'](cnf)
        used = {i for _, _, ids in eqs for i in ids}
        boundary = {abs(x) for i, c in enumerate(cnf, 1) if i not in used for x in c}
        forms = {v: 1 << j for j, v in enumerate(keys)}
        support = {v: set() for v in keys}
        observed = {}
        needed = set()
        while True:
            count = len(forms)
            for vs, rhs, ids in eqs:
                missing = [v for v in vs if v not in forms]
                if len(missing) != 1:
                    continue
                v = missing[0]
                form = rhs << len(keys)
                source = set(ids)
                for x in vs:
                    if x != v:
                        form ^= forms[x]
                        source.update(support[x])
                if v not in boundary:
                    forms[v], support[v] = form, source
                elif v not in observed and form % (1 << len(keys)):
                    observed[v] = form
                    needed.update(source)
            if len(forms) == count:
                break
        assert outputs == observed
        assert measured == [c for i, c in enumerate(cnf, 1) if i not in needed]
        basis = {}
        for f in observed.values():
            row = f % (1 << len(keys))
            while row:
                p = row.bit_length() - 1
                if p not in basis:
                    basis[p] = row
                    break
                row ^= basis[p]
        assert len(basis) == len(keys) == n
        bank = rows['one']['vote_bank']
        assert bank is not None
        for arm in ('one', 'random', 'shuffled', 'exact'):
            r = rows[arm]
            assert r['vote_bank'] == bank and r['relaxed_models'] == 9
            assert r['proposed'] == 2048 * (1 if arm == 'exact' else n + 1)
        print(path.stem, input_hash, len(keys), len(outputs), len(basis), len(measured), 1, bank,
              rows['exact']['proposed'], rows['one']['proposed'], sep='\t')
