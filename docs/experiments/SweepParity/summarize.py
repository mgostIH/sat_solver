"""Usage: uv run --no-project summarize.py LOG_DIR [--rounds|--all-events]."""
import csv
from pathlib import Path
import re
import sys

logs = Path(sys.argv[1])
missing = '-'
sums = 'offered used visited stale env sat unsat unknown eq units completed actual_mini setup work extraction rewrite'.split()
fields = ('round conflict due next skip offered used search delta input_pending candidates visited '
          'retained live_retained depth depth_sum env vars clauses sat unsat unknown eq units '
          'completed flip_success stale rebuild actual_mini setup work extraction rewrite delay probe').split()
compare = ('round conflict due next skip offered used search delta input_pending candidates visited retained live_retained '
           'depth depth_sum env vars clauses sat unsat unknown eq units completed probe').split()


def counter(log, key):
    match = re.search(rf'^c {re.escape(key)}:?\s+(\d+)(?:\s|$)', log, re.M)
    return int(match[1]) if match else missing


def result(exit_code, checker, reference):
    if exit_code == 20:
        return {0: 'unsat_proof_verified', 1: 'unsat_proof_failed', None: 'unsat_unchecked'}.get(checker, 'unsat_proof_inconclusive')
    if exit_code == 10:
        return 'sat_unchecked' if reference else 'sat_verified'
    return {0: 'unknown', 124: 'wall_guard'}.get(exit_code, f'error_{exit_code}')


details = {}
summary = []
for marker in sorted(logs.glob('*.exit')):
    name = marker.stem
    match = re.fullmatch(r'(h|solve)-(.+)-([xfb])(\d)', name)
    if not match:
        continue
    phase, arm, family, seed = match.groups()
    log = (logs / name).read_text(errors='replace')
    exit_code = int(marker.read_text())
    proof = logs / f'{name}.check-exit'
    reference = arm.startswith('ref')
    verdict = result(exit_code, int(proof.read_text()) if proof.exists() else None, reference)
    rows = [dict(kv.split('=', 1) for kv in line[3:].split()) for line in log.splitlines() if line.startswith('sp ')]
    details[name] = rows
    ran = [row for row in rows if row['skip'] == '-']
    depth3 = sum(r['depth'] == '3' for r in ran)
    first_complete = next((r['conflict'] for r in ran if int(r['completed']) > 0), missing)
    scores = {k: sum(int(r[k]) for r in ran if k in r) if any(k in r for r in ran) else missing for k in sums}
    if scores['eq'] == missing:
        scores['eq'] = counter(log, 'sweep_equivalences')
        if scores['eq'] == missing and exit_code in (0, 10, 20):
            scores['eq'] = 0
    search = counter(log, 'search_ticks')
    if not reference:
        tick_parts = [counter(log, k) for k in ('ticks', 'vivify_ticks', 'probe_ticks', 'substitute_ticks')]
        if all(isinstance(v, int) for v in tick_parts):
            search = tick_parts[0] - sum(tick_parts[1:])
    if not arm.endswith('-notrace'):
        summary.append([phase, family, seed, arm, verdict, counter(log, 'conflicts'), counter(log, 'decisions'),
                        counter(log, 'propagations'), search, counter(log, 'work-ticks'), len(rows), len(ran),
                        len(rows) - len(ran), depth3, first_complete, *(scores[k] for k in sums)])

write = csv.writer(sys.stdout, delimiter='\t', lineterminator='\n').writerow
if '--rounds' in sys.argv:
    write(['family', 'seed', 'call', *(f'{e}_{k}' for e in ('native', 'kissat') for k in compare)])
    for family in 'xfb':
        for seed in range(1, 6):
            native = details[f'h-on-{family}{seed}']
            kissat = details[f'h-ref-{family}{seed}']
            for i in range(max(len(native), len(kissat))):
                write([family, seed, i + 1, *(rows[i].get(k, missing) if i < len(rows) else missing
                                             for rows in (native, kissat) for k in compare)])
elif '--all-events' in sys.argv:
    write(['run', 'call', *fields])
    for name, rows in details.items():
        if name.startswith('h-'):
            for i, row in enumerate(rows, 1):
                write([name, i, *(row.get(k, missing) for k in fields)])
else:
    write(['phase', 'family', 'seed', 'arm', 'verdict', 'conflicts', 'decisions', 'propagations', 'search_ticks',
           'total_work_ticks', 'attempts', 'runs', 'skips', 'depth3_runs', 'completion_conflict',
           *('sweep_work_ticks' if k == 'work' else k for k in sums)])
    for row in summary:
        write(row)
