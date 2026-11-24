# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Report the frozen 5 s native study; this consumes checked receipts, it is not a proof checker."""

import argparse
import csv
import gzip
import json
from pathlib import Path


def rows(path):
    with gzip.open(path, 'rt') as stream:
        return [json.loads(line) for line in stream]


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--data', type=Path, default=Path(__file__).resolve().parents[1] / 'docs/experiments')
    ap.add_argument('--snapshot', action='store_true', help='score the later all-six-arm immutable-input confirmation')
    args = ap.parse_args()
    data = args.data
    with (data / 'typed-source-status.tsv').open() as stream:
        metadata = {r['sha256']: r for r in csv.DictReader(stream, delimiter='\t')}
    evidence = {}
    for e in rows(data / 'typed-check-evidence.jsonl.gz'):
        group = Path(e['ledger']).parent.name
        if 'arm' not in e or e['lane'] == 'not_decisive':
            continue
        key = (group, e['sha256'], e['arm'], e.get('stdout_sha256'), e['lane'])
        if key in evidence:
            raise ValueError(f'duplicate receipt: {key}')
        evidence[key] = e['check']

    def score(r, lane, file_caller=False):
        token = {'unsat_unchecked': 'unsat', 'sat_unchecked': 'sat'}.get(r['status'])
        if token is None:
            return False, 10.0
        t = r['wall_s'] + (r['preflight_s'] if file_caller and r['arm'] == 'range' else 0)
        if lane != 'raw':
            check_lane = 'sat' if token == 'sat' else lane
            key = (r['group'], r['sha256'], r['arm'], r['stdout_sha256'], check_lane)
            check = evidence[key]
            expected = {'sat': 'source_sat_verified', 'clausal': 'clausal_unsat_verified', 'cpc': 'source_cpc_unsat_verified'}[check_lane]
            if check['status'] != expected:
                return False, 10.0
            t += check['wall_s']
        return (True, t) if t <= 5 else (False, 10.0)

    for split, expected_n in [('discovery', 31), ('transfer', 22)]:
        runs = []
        groups = [f'snapshot-{split}'] if args.snapshot else [f'primary-{split}', f'cvc5-{split}']
        for group in groups:
            runs.extend(dict(r, group=group) for r in rows(data / f'typed-{group}.jsonl.gz'))
        arms = ['native', 'twin', 'off', 'range', 'z3', 'cvc5']
        sources = {h for h, m in metadata.items() if m['split'] == split}
        if len(sources) != expected_n or len(runs) != len(arms) * expected_n or {(r['arm'], r['sha256']) for r in runs} != {(a, h) for a in arms for h in sources}:
            raise ValueError(f'incomplete {split} cohort')
        print('split arm evidence caller bucket n solved PAR2_s')
        for arm in arms:
            cells = [r for r in runs if r['arm'] == arm]
            for lane in ['raw', 'clausal', 'cpc']:
                for file_caller in ([False, True] if arm == 'range' else [False]):
                    for bucket in ['sat', 'unsat', 'unknown', 'all']:
                        rs = [r for r in cells if bucket == 'all' or metadata[r['sha256']]['declared'] == bucket]
                        if not rs:
                            continue
                        result = [score(r, lane, file_caller) for r in rs]
                        print(split, arm, lane, 'file' if file_caller else 'typed', bucket, len(rs),
                              sum(ok for ok, _ in result), f'{sum(t for _, t in result)/len(rs):.5f}')
        if split == 'transfer':
            print('transfer family n expensive raw_range/native raw_range/twin clausal_range/native clausal_range/twin cpc_range/native cpc_range/twin')
            for src in sorted({r['source'] for r in runs}):
                fam = {a: {r['sha256']: r for r in runs if r['arm'] == a and r['source'] == src} for a in ['native', 'twin', 'range']}
                expensive = {h for h in fam['native'] if all(fam[a][h]['wall_s'] >= 0.1 or fam[a][h]['status'] == 'timeout_or_unknown' for a in ['native', 'twin'])}
                ratios = []
                for lane in ['raw', 'clausal', 'cpc']:
                    for a in ['native', 'twin']:
                        ratios.append(sum(score(fam['range'][h], lane)[1] for h in expensive) /
                                      sum(score(fam[a][h], lane)[1] for h in expensive) if expensive else None)
                print(src, len(fam['range']), len(expensive), *(f'{r:.4f}' if r is not None else '-' for r in ratios))


if __name__ == '__main__':
    main()
