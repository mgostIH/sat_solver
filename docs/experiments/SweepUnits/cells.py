"""Usage: uv run --no-project cells.py [ROOT]; all rows are logged raw runs."""
from pathlib import Path
import json
import re
import sys

root = Path(sys.argv[1] if len(sys.argv) > 1 else '/tmp/SweepUnits')
HORIZON = 120_000


def read_stats(path):
    text = path.read_text()
    stats = dict(re.findall(r'^c ([\w-]+):?\s+(\d+)(?:\s|$)', text, re.M))
    return text, {k: int(v) for k, v in stats.items()}


def native_at(text, cap):
    timeline = [list(map(int, line.split()[2:])) for line in text.splitlines()
                if line.startswith('c sweep_timeline ')]
    keep = [row for row in timeline if row[0] <= cap]
    if not keep:
        return [0] * 7
    # Saturation notes: `units` is cumulative, `equivalences` is a delta.
    return [len(keep), *(sum(row[k] for row in keep) for k in (7, 9, 10, 11)),
            keep[-1][2], sum(row[15] for row in keep)]


def reference_at(text, cap):
    keep = []
    for line in text.splitlines():
        if line.startswith('sp round='):
            row = dict(item.split('=', 1) for item in line.split()[1:])
            if row['skip'] == '-' and int(row['conflict']) <= cap:
                keep.append(row)
    return [len(keep), *(sum(int(row[k]) for row in keep) for k in ('env', 'sat', 'unsat', 'unknown', 'units', 'eq'))]


def row(stem, arm, phase):
    file = root / 'logs' / f'{arm}-{stem}.{phase}'
    if not file.is_file():
        return
    text, stats = read_stats(file)
    conflicts = stats.get('conflicts', '-')
    ref = 'ref' in arm
    if phase == 'solve':
        record_path = root / f'{arm}-{stem}.checked.jsonl'
        records = record_path.read_text().splitlines() if record_path.is_file() else []
        if not records:
            return
        record = json.loads(records[-1])
        verdict = record['verdict']
    else:
        marker = file.with_name(file.name + '.exit')
        if not marker.is_file():
            return
        verdict = {0: 'unknown', 10: 'sat_unchecked', 20: 'unsat_unchecked', 124: 'wall_guard'}.get(int(marker.read_text()), 'error')
    if ref:
        totals = [stats.get(k, '-') for k in ('sweep', 'sweep_variables', 'sweep_sat', 'sweep_unsat', 'sweep_unknown', 'sweep_units', 'sweep_equivalences')]
        if 'sp round=' in text:
            totals = reference_at(text, 2_000_000)
        elif stats.get('sweep_solved') == 0:
            totals[1:5] = [0] * 4
    else:
        totals = [stats.get(k, '-') for k in ('sweep_rounds', 'sweep_environments', 'sweep_sat', 'sweep_unsat', 'sweep_unknown', 'sweep_units', 'sweep_equivalences')]
    print(stem, arm, phase, verdict, conflicts, *totals, sep='\t')
    if phase == 'solve' and not ref and isinstance(conflicts, int) and conflicts > HORIZON:
        print(stem, arm, f'{HORIZON}-trace', 'nonterminal', HORIZON, *native_at(text, HORIZON), sep='\t')


print('copy\tarm\tphase\tverdict\tconflicts\trounds\tenvironments\tsat\tunsat\tunknown\tunits\tequivalences')
for file in sorted((root / 'logs').iterdir()):
    m = re.fullmatch(r'([a-z0-9-]+?)-((?:orig-)?[ab][1-5])\.(h|\d+|solve)', file.name)
    if m:
        arm, stem, phase = m.groups()
        row(stem, arm, phase)
