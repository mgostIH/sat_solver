"""Usage: uv run --no-project trace.py rounds|compare|formula TRACE [ARGS]."""
from collections import Counter
from pathlib import Path
import sys


def load(path):
    rounds = []
    for line in Path(path).read_text().splitlines():
        if not line.startswith('su ') or line.startswith('su clause '):
            continue
        row = dict(part.split('=', 1) for part in line[3:].split())
        if 'round' in row:
            current = {**row, 'state': {}, 'envs': []}
            rounds.append(current)
        elif 'state' in row or 'pos' in row:
            seed = row['state'] if 'state' in row else row['queued']
            current['state'][int(seed)] = row
        elif 'env' in row:
            env = {**row, 'query': Counter(), 'units': []}
            current['envs'].append(env)
        elif 'query' in row:
            env['query'][row['query']] += 1
        elif 'unit' in row:
            env['units'].append(int(row['unit']))
    return rounds


def ranges(values):
    return f'{min(values)}..{max(values)}' if values else '-'


def size(row):
    return f"{row['vars']}/{row['clauses']}/{row['depth']}"

def formula(path, match_round, match_seed, assumption):
    clauses = []
    copying = False
    for line in Path(path).read_text().splitlines():
        if line.startswith('su round='):
            round_number = line.split()[1].split('=')[1]
        elif line.startswith('su begin='):
            copying = round_number == match_round and line.strip().split('=')[1] == match_seed
        elif copying and line.startswith('su clause '):
            clause = [int(lit) for lit in line.split()[2:]]
            assert clause and all(clause), 'missing external literal mapping'
            clauses.append(clause)
        elif copying and line.startswith('su env='):
            count = int(line.split()[3].split('=')[1])
            assert len(clauses) == count > 0, 'formula was not traced or clipped'
            break
    else:
        raise SystemExit('environment not found')
    clauses.append([int(assumption)])
    print('p cnf', max(abs(lit) for clause in clauses for lit in clause), len(clauses))
    for clause in clauses:
        print(*clause, 0)


if sys.argv[1] == 'formula':
    formula(*sys.argv[2:])
    raise SystemExit(0)


mode, path, *other = sys.argv[1:]
rows = load(path)
if mode == 'rounds':
    print('round\tconflicts\tdepth cap\tqueued\tenvs\tvars (range)\tclauses (range)\tSAT\tUNSAT\tUNKNOWN\tcore units')
    for row in rows:
        envs = row['envs']
        queries = sum((e['query'] for e in envs), Counter())
        print(row['round'], row['conflicts'], row['depth'],
              sum(s['queued'] != '0' for s in row['state'].values()), len(envs),
              *(ranges([int(e[k]) for e in envs]) for k in ('vars', 'clauses')),
              *(queries[k] for k in ('10', '20', '0')),
              sum(len(e['units']) for e in envs), sep='\t')
elif mode == 'compare':
    native = load(other[0])
    print('ref round\tconflicts\tseed\tvars/clauses/depth\tSAT/UNSAT/UNKNOWN\tunits\tnative queued rounds\tnative visited (conflicts:vars/clauses/depth)')
    for row in rows:
        for ref in row['envs']:
            if not ref['units']:
                continue
            seed = int(ref['env'])
            queued = [r['round'] for r in native if r['state'].get(seed, {}).get('queued') == '1']
            visited = [f"{r['conflicts']}:{size(e)}" for r in native for e in r['envs'] if e['env'] == str(seed)]
            print(row['round'], row['conflicts'], seed, size(ref),
                  '/'.join(str(ref['query'][k]) for k in ('10', '20', '0')),
                  ','.join(map(str, ref['units'])), ','.join(queued), ','.join(visited), sep='\t')
else:
    raise SystemExit(f'unknown mode: {mode}')
