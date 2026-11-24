"""Write the s1008 G3 pairing/timing ledger to stdout and summary to stderr."""
import collections
import csv
import hashlib
import json
import math
from pathlib import Path
import statistics
import sys


ARMS = ('forward', 'reverse', 'all_true', 'all_false')
COMMIT = 'c87b8cb30d30185dc9ee4ac1885e6762d4ed4701'


def product(raw_path, manifest_path, gate_path):
    with manifest_path.open() as stream:
        registration = {row['hash']: row for row in csv.DictReader(stream, delimiter='\t')}
    with raw_path.open() as stream:
        raw = list(csv.DictReader(stream, delimiter='\t'))
    with gate_path.open() as stream:
        bases = [row for line in stream if (row := json.loads(line))['solver']['name'] == 'base']
    by_path = {base['instance']['path']: base for base in bases}
    assert len(registration) == len(raw) == len(bases) == len(by_path) == 292
    assert list(registration) == [Path(row['path']).stem for row in raw]
    assert set(by_path) == {row['path'] for row in raw}

    for row in raw:
        path = Path(row['path'])
        registered = registration[path.stem]
        base = by_path[row['path']]
        assert base['repo']['commit'] == COMMIT and not base['repo']['dirty']
        assert base['repeat'] == 0 and base['jobs'] == 13 and base['timeout_seconds'] == 20.0
        assert base['tag'] == 'G3-race-s1008'
        assert (int(row['vars']), int(row['clauses'])) == (base['instance']['vars'], base['instance']['clauses'])
        assert int(row['bytes']) == path.stat().st_size
        with path.open('rb') as stream:
            expected = f'c sat-scramble ".cache/sat-bench/{registered["sha256"]}.cnf" seed=1008 flip=0'
            assert stream.readline().decode().rstrip('\n') == expected, path
            stream.seek(0)
            observed = hashlib.file_digest(stream, 'sha256').hexdigest()
        assert observed == base['instance']['sha256'], path

        flags = [row[f'{arm}_outcome'] == 'verified' for arm in ARMS]
        arms_us = [int(row[f'{arm}_assign_us']) + int(row[f'{arm}_check_us']) for arm in ARMS]
        graph = int(row['graph_us'])
        scc_us = graph + sum(arms_us[:2])
        skeleton_conflict = row['forward_outcome'] == 'no_candidate'
        assert skeleton_conflict == (row['reverse_outcome'] == 'no_candidate')
        verdict, wall = base['verdict'], base['wall_seconds']
        if verdict == 'sat_verified':
            reference = 'base_sat_sub1s' if wall < 1 else 'base_sat_atleast1s'
        elif verdict == 'timeout':
            reference = 'base_timeout'
        else:
            assert verdict == 'unsat_unchecked', base
            reference = 'base_unsat_unchecked'
        new = any(flags[:2]) and not any(flags[2:])
        first = graph + (arms_us[0] if flags[0] else sum(arms_us[:2])) if any(flags[:2]) else ''
        yield {
            'id': path.stem, 'family': registered['family'], 'base_input_sha256': observed,
            'base_verdict': verdict, 'base_wall_seconds': wall, 'base_class': reference,
            'base_work_ticks': base['work_ticks'], 'read_us': int(row['read_us']),
            'parse_us': int(row['parse_us']), 'graph_us': graph, 'skeleton_us': scc_us,
            'first_scc_witness_us': first, 'controls_us': sum(arms_us[2:]),
            'skeleton_conflict': int(skeleton_conflict), 'verified_arms': '+'.join(arm for arm, hit in zip(ARMS, flags) if hit),
            'scc_only': int(new),
            'stage2_eligible': int(new and reference in ('base_sat_atleast1s', 'base_timeout')),
            'skeleton_pct_base_wall': f'{scc_us / (wall * 1e4):.6f}',
        }


def describe(values):
    ordered = sorted(values)
    return f'total={sum(ordered)} median={statistics.median(ordered)} p95={ordered[math.ceil(.95 * len(ordered)) - 1]} max={ordered[-1]}'


def memo(rows):
    groups = collections.defaultdict(list)
    for row in rows:
        groups[row['base_class']].append(row)
    for key, group in [('all', rows), *sorted(groups.items())]:
        print(key, 'n=', len(group), 'skeleton_conflicts=', sum(r['skeleton_conflict'] for r in group),
              'verified_any=', sum(bool(r['verified_arms']) for r in group),
              'scc_only=', sum(r['scc_only'] for r in group), sep=' ', file=sys.stderr)
        for field in ('read_us', 'parse_us', 'graph_us', 'skeleton_us', 'controls_us'):
            print(f'  {field} {describe(r[field] for r in group)}', file=sys.stderr)
        print(f'  skeleton_pct_base_wall {describe(float(r["skeleton_pct_base_wall"]) for r in group)}', file=sys.stderr)
    print('stage2 IDs:', *(r['id'] for r in rows if r['stage2_eligible']), file=sys.stderr)
    print('G3 unchecked UNSAT discrepancies:',
          *(r['id'] for r in groups['base_unsat_unchecked'] if r['verified_arms']), file=sys.stderr)


if __name__ == '__main__':
    rows = list(product(*(Path(arg) for arg in sys.argv[1:])))
    writer = csv.DictWriter(sys.stdout, fieldnames=list(rows[0]), delimiter='\t', lineterminator='\n')
    writer.writeheader()
    writer.writerows(rows)
    memo(rows)
