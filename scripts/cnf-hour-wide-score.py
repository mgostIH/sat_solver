#!/usr/bin/env python3
"""Bind, replay and score the matched-only 275-case counting router experiment."""

import argparse
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
import csv
from hashlib import file_digest
import json
import os
from pathlib import Path
import re
from statistics import median, quantiles
import subprocess
from tempfile import TemporaryDirectory
from time import monotonic


ARMS = ('base', 'twin', 'route')
TIMED_ROOT = Path('/dev/shm/cnf-hour/wide')
TIMED_BINS = Path('/dev/shm/cnf-hour/bin')
DIGESTS = {
    'sat-solver': 'b0ddf49250e990e00882bd1b1cf1e08924a92e9e4b3cf01b4c568f8c35d459fa',
    'sat-bench': '04c42e3fe7cf237b56d342881a03abe69f0a65b01421776418255ae73a46fefc',
    'drat-trim': 'b85e025e00784cce12619c02c003191ec0586c782fca9c302e2fe50fb9cd2ac4',
    'route': '91bd81173ed3b73cfa91ea9a805d4a455497f9066c2ae865747af86b26b34c70',
    'cnf-hall.py': '71c454fc75ae3d160b40519ce14a769d6479e3911953433f81666cb7781768a0',
    'cnf_evidence.py': '9d66bb467383404cc282411bc53a7fe1a60d725662a939733efc38a7427dac32',
    'cnf_linear.py': 'a92aa40aed00bc049b83ba10b14135d412f0293254cb94684840f84f1e609382',
    'cnf_modular.py': '0f30a132bfc2e44aa5a7c2dcd7d6c0d51f8f275db8fb2913a94b2c7ec44da49d',
}
EXCLUDE = {'cryptography', 'cryptography-cbmc', 'alloy-vpn-models', 'bioinformatics', 'unknown'}
CLAIMS = {'sat_verified': 'SAT', 'unsat_unchecked': 'UNSAT'}


def sha(path):
    with path.open('rb') as f:
        return file_digest(f, 'sha256').hexdigest()


def jsonl(path):
    with path.open() as f:
        return list(map(json.loads, f))


def manifest(path, census):
    assert sha(path) == '8534a39feed9b64e985c60b8ea5790d4d6ac890c1c9be450d97a2d4c6aad1b9a'
    with path.open() as f:
        source = {r['hash']: r for r in csv.DictReader(f, delimiter='\t')}
    with census.open() as f:
        eligibility = {r['case']: (r['family'], r['manifest_sha256'], r['outcome'])
                       for r in csv.DictReader(f, delimiter='\t')}
    assert len(source) == 292 and set(source) == set(eligibility)
    for case, r in source.items():
        family, digest, result = eligibility[case]
        assert (r['family'], r['sha256']) == (family, digest)
        assert (result == 'excluded') == (family in EXCLUDE)
    result = {i: r for i, r in source.items() if r['family'] not in EXCLUDE}
    assert len(result) == 275 and {r['result'] for r in result.values()} <= {'sat', 'unsat'}
    return result


def pin(root, bins, verify):
    if verify:
        assert (root, bins) == (TIMED_ROOT, TIMED_BINS)
        assert all(sha((bins if name.startswith(('sat-', 'drat-')) else root/'pin')/name) == d
                   for name, d in DIGESTS.items())
    root, bins = TIMED_ROOT, TIMED_BINS
    return {
        'base': f'{bins}/sat-solver {{input}} {{proof}}',
        'twin': f'{bins}/sat-solver {{input}} {{proof}}',
        'route': f'{root}/pin/route /usr/bin/uv {root}/pin/cnf-hall.py {bins}/sat-solver {{input}} {{proof}}',
    }


def primary(root, seed, cohort, commands, check_files):
    data = defaultdict(dict)
    for r in jsonl(root/f'matched-{seed}.jsonl'):
        src = Path(r['instance']['path'])
        case, arm = src.stem, r['solver']['name']
        assert case in cohort and arm in ARMS and arm not in data[case]
        assert r['tag'] == f'cnfh-matched-{seed}' and r['jobs'] == 13 and r['timeout_seconds'] == 2
        assert r['solver']['command'] == commands[arm]
        assert r['solver']['sha256'] == DIGESTS['route' if arm == 'route' else 'sat-solver']
        assert not r['instance']['warnings'] and r['repeat'] == 0
        assert r['proof_check'] is None and r['proof_path'] is None
        data[case][arm] = r
    assert set(data) == set(cohort) and all(set(rows) == set(ARMS) for rows in data.values())
    for case, rows in data.items():
        identity = rows['base']['instance']
        assert all(rows[a]['instance'] == identity for a in ARMS)
        if check_files:
            src = Path(identity['path'])
            assert (root/str(seed)/(case+'.cnf')).resolve(strict=True) == src
            assert sha(src) == identity['sha256']
            with src.open('rb') as f:
                header = f.readline().decode('ascii').strip()
            assert re.fullmatch(rf'c sat-scramble "[^"]*/{cohort[case]["sha256"]}\.cnf" seed={seed} flip=0', header)
    return data


def selections(data):
    for case, rows in sorted(data.items()):
        for arm in ARMS:
            r = rows[arm]
            reasons = []
            if arm == 'route':
                if r['solver_stats']['hall-mode'] == 2:
                    reasons.append('structural')
                if r['verdict'] == 'unsat_unchecked' and any(rows[a]['verdict'] != 'unsat_unchecked' for a in ARMS[:2]):
                    reasons.append('route-unsat-disparity')
            elif r['verdict'] == 'unsat_unchecked' and rows['route']['verdict'] != 'unsat_unchecked':
                reasons.append('incumbent-unsat-disparity')
            if reasons:
                yield case, arm, r, reasons


def replay_one(selection, root, bins, seed, checker_limit):
    case, arm, primary_row, reasons = selection
    raw = primary_row['instance']
    details = dict(order=seed, case=case, arm=arm, reasons=reasons, input_sha256=raw['sha256'])
    # Separate rerun caps do not replace the primary timing or primary outcome.
    with TemporaryDirectory(dir=root/'replay-tmp', prefix=f'{seed}-{case[:8]}-{arm}-') as work:
        out = Path(work)/'result.jsonl'
        cmd = [str(bins/'sat-bench'), 'run', '--solver', f"{arm}={primary_row['solver']['command']}",
               '--instances', raw['path'], '--timeout', '10', '--proof-check', '--proof-timeout', str(checker_limit),
               '--drat-trim', str(bins/'drat-trim'), '--keep-proofs', '--jobs', '1', '--stat', 'hall-mode',
               '--stat', 'router_dispatch', '--cache-dir', str(root/'cache'), '--out', str(out),
               '--tag', f'wide-replay-{seed}']
        start = monotonic()
        p = subprocess.run(cmd, text=True, capture_output=True, env=os.environ | {'TMPDIR': work})
        elapsed = monotonic() - start
        if p.returncode or not out.is_file():
            return details | dict(harness_exit=p.returncode, replay_wall=elapsed, error=p.stdout+p.stderr)
        rec, = jsonl(out)
        assert rec['solver'] == primary_row['solver'] and rec['instance'] == raw
        proof = Path(rec['proof_path']) if rec['proof_path'] else None
        if proof:
            assert proof.parent.parent == Path(work)
        return details | dict(harness_exit=p.returncode, replay_wall=elapsed,
                              proof_bytes=proof.stat().st_size if proof else None,
                              proof_sha256=sha(proof) if proof else None, result=rec)


def replay(args, cohort, commands):
    (args.root/'replay-tmp').mkdir(exist_ok=True)
    for seed in args.seeds:
        data = primary(args.root, seed, cohort, commands, True)
        selected = list(selections(data))
        receipt = args.root/f'replay-{seed}.jsonl'
        if args.retry_inconclusive:
            timed_out = {(r['case'], r['arm']) for r in jsonl(receipt)
                         if r.get('result', {}).get('verdict') == 'unsat_proof_inconclusive'
                         and 's TIMEOUT' in r['result']['proof_check']['output']}
            selected = [s for s in selected if s[:2] in timed_out]
            receipt = args.root/f'replay-{seed}-60s.jsonl'
        for case, arm, row, why in selected:
            print(seed, case, cohort[case]['family'], arm, ','.join(why), row['verdict'], flush=True)
        with receipt.open('x') as f, ThreadPoolExecutor(max_workers=13) as pool:
            for r in pool.map(lambda s: replay_one(s, args.root, args.bins, seed,
                                                   60 if args.retry_inconclusive else 20), selected):
                f.write(json.dumps(r)+'\n')
                f.flush()


def score(args, cohort, commands):
    parsed = {seed: primary(args.root, seed, cohort, commands, False) for seed in args.seeds}
    replayed, initial = {}, {}
    for seed, data in parsed.items():
        selected = list(selections(data))
        expected = {(seed, case, arm): (row['instance']['sha256'], why) for case, arm, row, why in selected}
        checks = {(r['order'], r['case'], r['arm']): r for r in jsonl(args.root/f'replay-{seed}.jsonl')}
        assert set(checks) == set(expected)
        assert all((c['input_sha256'], c['reasons']) == expected[k] for k,c in checks.items())
        initial.update(checks)
        followup = args.root/f'replay-{seed}-60s.jsonl'
        if args.retry_inconclusive and followup.is_file():
            for candidate in jsonl(followup):
                k = (candidate['order'], candidate['case'], candidate['arm'])
                before = checks[k]
                assert before['result']['verdict'] == 'unsat_proof_inconclusive'
                assert (candidate['input_sha256'], candidate['reasons']) == expected[k]
                checks[k] = candidate
        replayed.update(checks)
    groups = defaultdict(list)
    differences, invalid = [], []
    for seed, data in parsed.items():
        for case, rows in sorted(data.items()):
            family, cls = cohort[case]['family'], cohort[case]['result']
            record = (seed, case, family, cls, rows)
            for g in (('all', 'all'), ('all', cls), (seed, 'all'), (seed, cls), ('family', family)):
                groups[g].append(record)
            states = tuple(CLAIMS.get(rows[a]['verdict']) for a in ARMS)
            errors = {a: rows[a]['verdict'] for a in ARMS if rows[a]['verdict'] not in (*CLAIMS, 'timeout', 'unknown')}
            contrary = {s for s in states if s is not None} - {cls.upper()}
            if errors or contrary or len(set(states)-{None}) > 1:
                invalid.append((seed,case,states,errors,sorted(contrary)))
            if len(set(states)) > 1:
                differences.append(dict(seed=seed, case=case, family=family, cls=cls, states=states,
                                        times=[rows[a]['wall_seconds'] for a in ARMS],
                                        routed=rows['route']['solver_stats']))
    scores = {}
    for key, records in sorted(groups.items(), key=lambda x:str(x[0])):
        scores[':'.join(map(str,key))] = {}
        for arm in ARMS:
            wall = cpu = cost = adjudicated_cost = 0
            status = Counter()
            for seed, case, _, _, rows in records:
                r = rows[arm]
                check = replayed.get((seed,case,arm))
                outcome = r['verdict']
                if outcome == 'unsat_unchecked' and check is not None:
                    review = check.get('result', {})
                    outcome = review.get('verdict', 'unsat_proof_inconclusive')
                    if outcome not in ('unsat_proof_verified', 'unsat_proof_failed', 'unsat_proof_inconclusive'):
                        invalid.append((seed, case, arm, 'replay failed', outcome))
                        outcome = 'unsat_proof_inconclusive'
                    if outcome == 'unsat_proof_failed':
                        invalid.append((seed, case, arm, outcome))
                    if 'structural' in check['reasons'] and review.get('solver_stats', {}).get('hall-mode') != 2:
                        invalid.append((seed, case, arm, 'structural route not reproduced'))
                status[outcome] += 1
                w = r['wall_seconds']
                wall += w
                cpu += r['user_seconds'] + r['sys_seconds']
                cost += w if r['verdict'] in CLAIMS else 4
                adjudicated_cost += w if outcome in (*CLAIMS, 'unsat_proof_verified') else 4
            n = len(records)
            scores[':'.join(map(str,key))][arm] = dict(n=n, status=dict(status), claims_par2=cost/n,
                                                      adjudicated_par2=adjudicated_cost/n, wall=wall, cpu=cpu)
    stats = Counter((r['solver_stats']['router_dispatch'],r['solver_stats']['hall-mode'],r['verdict'])
                    for _,_,_,_,rows in groups['all','all'] for r in [rows['route']])
    stable = [rows for _,_,_,_,rows in groups['all','all']
              if rows['route']['solver_stats']['router_dispatch'] == 0 and
              len({rows[a]['verdict'] for a in ARMS}) == 1 and rows['base']['verdict'] in CLAIMS]
    def quant(v):
        if not v:
            return {}
        return dict(n=len(v), median=median(v), p95=quantiles(v,n=100,method='inclusive')[94])
    overhead = dict(route_minus_twin_mean=quant([r['route']['wall_seconds']-(r['base']['wall_seconds']+r['twin']['wall_seconds'])/2
                                                for r in stable]),
                    twins_absolute=quant([abs(r['base']['wall_seconds']-r['twin']['wall_seconds']) for r in stable]))
    checks = []
    for k, row in sorted(replayed.items()):
        item = row.get('result',{})
        p = item.get('proof_check') or {}
        first = initial[k]
        checks.append({**{key:v for key,v in row.items() if key!='result'}, 'verdict':item.get('verdict'),
                       'solver_wall':item.get('wall_seconds'), 'checker_wall':p.get('wall_seconds'),
                       'route_stats':item.get('solver_stats'), 'followup':row is not first,
                       'first_verdict':first.get('result', {}).get('verdict'),
                       'first_proof_sha256':first.get('proof_sha256')})
    print(json.dumps(dict(scores=scores, differences=differences, invalid=invalid, checks=checks, overhead=overhead,
                          routing=[[a,b,v,n] for (a,b,v),n in stats.items()]), indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', choices=('replay', 'score'))
    parser.add_argument('--retry-inconclusive', action='store_true', help='retain first check and retry only checker time caps at 60 s')
    parser.add_argument('root', type=Path)
    parser.add_argument('seeds', nargs='+', type=int, choices=(1008,1009))
    parser.add_argument('--bins', type=Path, default=TIMED_BINS)
    parser.add_argument('--manifest', type=Path, default=Path('benchmarks/sets/dev-race.tsv'))
    parser.add_argument('--census', type=Path, default=Path('docs/experiments/cnf-hour-hall-mixed-dev.tsv'))
    args = parser.parse_args()
    cohort = manifest(args.manifest,args.census)
    commands = pin(args.root, args.bins, verify=args.mode == 'replay')
    (replay if args.mode=='replay' else score)(args,cohort,commands)


if __name__ == '__main__':
    main()
