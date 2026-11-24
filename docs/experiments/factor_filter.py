#!/usr/bin/env python3
"""Preregistered capped factor panel; run via uv, with supplied frozen SHAs."""
import argparse
import csv
from datetime import datetime
from hashlib import file_digest, sha256
import json
import math
from pathlib import Path
import re
import statistics
import subprocess
import time

ROOT = Path('/tmp/factor-hour/filter')
BIN = Path('/tmp/sat-hour-c87b8cb/factor')
FIXED_INPUTS = Path('/tmp/sat-bench-scr')
IDS = {'2dcc525ccb3eb88be9dcd4fbed1bab6c': 'cryptography',
       '5cf0eee780d34bf1fd2cb3bc97146e2d': 'termination-analysis'}
SEEDS = (11, 12, 13, 14, 1000)
ORDERS = (('base','twin','signature','width'), ('twin','width','base','signature'),
          ('width','signature','twin','base'), ('signature','base','width','twin'))
ARMS = ('base','twin','width','signature')
STATUS_CODES = {b'SATISFIABLE': 10, b'UNSATISFIABLE': 20, b'UNKNOWN': 0}
TIME_LINE = re.compile(rb'c +(parse_seconds|total_seconds|sweep_seconds|subsume_seconds|sweep_queries_per_second) +[0-9]+(?:\.[0-9]+)?\r?\n')
COUNTER = re.compile(rb'^c +([a-z][a-z0-9_-]*) +(\d+) *$', re.M)
GNU_TIME = re.compile(r'^wall=([\d.]+) user=([\d.]+) sys=([\d.]+) rss_kib=(\d+)$', re.M)
METRICS = ('elapsed_ns','cycles','instructions','rss_kib','cpu_s')


def now():
    return datetime.now().astimezone().isoformat(timespec='milliseconds')


def checksum(path):
    with path.open('rb') as stream:
        return file_digest(stream, 'sha256').hexdigest()


def normalize(raw):
    return b''.join(line for line in raw.splitlines(keepends=True) if not TIME_LINE.fullmatch(line))


def parse_solution(raw, rc):
    normalized = normalize(raw)
    lines = raw.splitlines(keepends=True)
    model = b''.join(line for line in lines if line.startswith(b'v '))
    statuses = re.findall(rb'^s (SATISFIABLE|UNSATISFIABLE|UNKNOWN)\r?$', raw, re.M)
    counters = {key.decode(): int(value) for key,value in COUNTER.findall(raw)}
    assert len(statuses) == 1 and STATUS_CODES[statuses[0]] == rc, (statuses, rc)
    assert rc != 10 or model, 'SAT without printed witness'
    assert rc == 10 or not model, 'non-SAT with printed witness'
    assert rc != 0 or counters['conflicts'] == 1000, 'UNKNOWN not at horizon'
    return {
        'stdout_normalized_sha256': sha256(normalized).hexdigest(),
        'model_lines_sha256': sha256(model).hexdigest() if model else None,
        'status': statuses[0].decode(),
        'verdict': {10:'sat_verified_cli',20:'unsat_unchecked',0:'unknown_conflict_horizon'}[rc],
        **{key: counters[key] for key in ('conflicts','decisions','work-ticks','factor_ticks',
                         'factor_variables','factor_clauses_removed','factor_literals_removed')},
    }


def read_perf(path):
    out = {}
    with path.open() as stream:
        for row in csv.reader(stream):
            if len(row) < 5 or row[2] not in ('cycles:u','instructions:u'):
                continue
            event = row[2].split(':')[0]
            assert event not in out, row
            out[event] = int(row[0])
            out[event+'_enabled_ns'] = int(row[3])
            out[event+'_running_pct'] = float(row[4])
            assert out[event] > 0 and out[event+'_running_pct'] >= 99.9, row
    assert 'cycles' in out and 'instructions' in out, out
    return out


def run_one(prefix, binary, cnf, timeout_secs):
    perf = prefix.with_suffix('.perf')
    timing = prefix.with_suffix('.time')
    command = ['taskset','-c','14','timeout','-k','3s',f'{timeout_secs}s','perf','stat','-x,','-o',str(perf),
               '-e','cycles:u,instructions:u','--','/usr/bin/time','-o',str(timing),
               '-f','wall=%e user=%U sys=%S rss_kib=%M',str(binary),'--conflicts','1000',str(cnf)]
    output, errors = prefix.with_suffix('.out'), prefix.with_suffix('.err')
    with output.open('wb') as stdout, errors.open('wb') as stderr:
        started_at = now()
        start = time.monotonic_ns()
        result = subprocess.run(command, stdout=stdout, stderr=stderr, check=False)
        elapsed = time.monotonic_ns()-start
        ended_at = now()
    raw = output.read_bytes()
    r = {'argv':command, 'started_at':started_at, 'ended_at':ended_at, 'elapsed_ns':elapsed,
         'exit_code': result.returncode, 'stdout_sha256':sha256(raw).hexdigest(),
         'stdout_path':str(output), 'stderr_path':str(errors),
         'stderr_sha256':checksum(errors), 'stdout_bytes':len(raw)}
    try:
        r.update(parse_solution(raw, result.returncode))
        r.update(read_perf(perf))
        mt, = GNU_TIME.findall(timing.read_text())
        wall,user,sys = map(float,mt[:3])
        r.update(child_wall_s=wall, user_s=user, sys_s=sys, cpu_s=user+sys, rss_kib=int(mt[3]))
        assert r['rss_kib'] > 0 and r['cpu_s'] > 0
    except (AssertionError, ValueError, OSError, KeyError) as ex:
        r['error'] = f'{type(ex).__name__}: {ex}'
    return r


def planned_blocks():
    panel = [(i,j,h,s) for j,s in enumerate(SEEDS) for i,h in enumerate(IDS)]
    for repeat in range(3):
        for i,j,h,s in panel if repeat != 1 else reversed(panel):
            yield h,s,repeat+1,ORDERS[(j+repeat+2*i)%4]


def summarize(runs):
    blocks, reference, errors = {}, {}, {arm:[] for arm in ARMS}
    reference_bytes = {}
    for r in runs:
        key = (r['id'], r['seed'], r['repeat'])
        blocks.setdefault(key,{})[r['arm']] = r
        if r['arm'] == 'base' and 'error' not in r:
            reference.setdefault(key[:2], r)
    for key, r in reference.items():
        reference_bytes[key] = normalize(Path(r['stdout_path']).read_bytes())
    for h,s,repeat,order in planned_blocks():
        key = (h,s,repeat)
        for arm in order:
            r = blocks.get(key,{}).get(arm)
            anchor = reference.get(key[:2])
            if r is None:
                errors[arm].append([*key, 'absent'])
            elif 'error' in r:
                errors[arm].append([*key, r['error']])
            elif anchor is None:
                errors[arm].append([*key, 'no usable base'])
            elif (r['stdout_normalized_sha256'] != anchor['stdout_normalized_sha256']
                  or r['exit_code'] != anchor['exit_code']
                  or normalize(Path(r['stdout_path']).read_bytes()) != reference_bytes[key[:2]]):
                errors[arm].append([*key, 'non-time output or exit differs from input base'])
    metrics = {}
    for left,right in (('twin','base'),('width','base'),('signature','base'),('signature','width')):
        key = f'{left}/{right}'
        if errors[left] or errors[right]:
            continue
        subsets = {'all':list(blocks.values())}
        for h,family in IDS.items():
            subsets[family] = [b for p,b in blocks.items() if p[0]==h]
        for subset,rows in subsets.items():
            ratios = {m:[b[left][m]/b[right][m] for b in rows] for m in METRICS}
            summary = {m:statistics.median(vals) for m,vals in ratios.items()}
            if left == 'twin':
                summary['p90_absolute_deviation'] = {
                    m:sorted(abs(x-1) for x in v)[math.ceil(0.90*len(v))-1] for m,v in ratios.items()}
            metrics.setdefault(key,{})[subset] = summary
    twin = metrics.get('twin/base',{}).get('all',{}).get('p90_absolute_deviation')
    gates = {}
    for arm in ('width','signature'):
        scores = metrics.get(f'{arm}/base')
        if not scores or not twin:
            gates[arm] = {'outputs_and_control':False, 'pass':False}
            continue
        decision = {'outputs_and_control': True}
        for m in ('elapsed_ns','cycles'):
            decision[m+'_overall'] = scores['all'][m] <= 0.98
            decision[m+'_beats_twin'] = 1-scores['all'][m] > twin[m]
        for family in IDS.values():
            decision[family] = (scores[family]['elapsed_ns']<=1.03 and scores[family]['rss_kib']<=1.10)
        decision['pass'] = all(decision.values())
        gates[arm] = decision
    passed = [arm for arm,d in gates.items() if d['pass']]
    selected = ('signature' if metrics['signature/width']['all']['elapsed_ns']<=0.99 else 'width') if len(passed)==2 else next(iter(passed),None)
    by_arm = {}
    for arm in ARMS:
        subset = [r for r in runs if r['arm']==arm]
        by_arm[arm] = {k:sum(r.get(k,0) for r in subset) for k in
                       ('elapsed_ns','child_wall_s','user_s','sys_s','cpu_s')}
        by_arm[arm]['runs'] = len(subset)
    return {'type':'summary','runs':len(runs),'errors_per_arm':errors,'ratios':metrics,
            'gates':gates,'selected':selected, 'time_sums_by_arm':by_arm}


def main():
    start = time.monotonic_ns()
    launched_at = now()
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--base',required=True,help='SHA-256 supplied by director')
    ap.add_argument('--width',required=True,help='SHA-256 supplied by director')
    ap.add_argument('--signature',required=True,help='SHA-256 supplied by director')
    ap.add_argument('--budget-seconds',required=True,type=int,help='remaining wall budget at launch')
    args = ap.parse_args()
    deadline = start + args.budget_seconds*1_000_000_000
    frozen = {arm:getattr(args,arm) for arm in ('base','width','signature')}
    for arm,expected in frozen.items():
        assert re.fullmatch('[a-f0-9]{64}', expected) and checksum(BIN/arm)==expected, (arm,expected)
    frozen['twin'] = frozen['base']
    ledger = (ROOT.parent/'input-checks.txt').read_text()
    expected = {Path(p):h for h,p in re.findall(r'^([a-f0-9]{64})  (/tmp/sat-bench-scr/[^\n]+\.cnf)$',ledger,re.M)}
    pairs = {(h,s):FIXED_INPUTS/f's{s}'/f'{h}.cnf' for h in IDS for s in SEEDS}
    for cnf in pairs.values():
        assert expected[cnf] == checksum(cnf), cnf
    raw_dir = ROOT/'runs'
    raw_dir.mkdir(parents=True,exist_ok=False)
    runs = []
    with (ROOT/'observations.jsonl').open('x') as raw:
        def emit(row):
            raw.write(json.dumps(row,separators=(',',':'))+'\n')
            raw.flush()
        emit({'type':'header','launched_at':launched_at,'verified_at':now(),'preflight_ns':time.monotonic_ns()-start,
              'budget_seconds':args.budget_seconds,'binary_shas':frozen,'cpu':14,'cpu_sibling':30,
              'inputs':{str(cnf):expected[cnf] for cnf in pairs.values()}, 'families':IDS,
              'balanced_orders':ORDERS,'solvers_at_a_time':1,'conflict_horizon':1000})
        stopping = False
        measure_start = time.monotonic_ns()
        measure_started_at = now()
        for h,s,repeat,order in planned_blocks():
            for position,arm in enumerate(order,1):
                remaining = (deadline-time.monotonic_ns())//1_000_000_000
                if remaining < 5:
                    stopping = True
                    break
                prefix = raw_dir/f'{h}-s{s}-r{repeat}-{position}-{arm}'
                r = run_one(prefix,BIN/('base' if arm=='twin' else arm),pairs[h,s],min(90,remaining-4))
                r.update(type='run',id=h,seed=s,repeat=repeat,position=position,arm=arm,solver_sha256=frozen[arm],
                         input_sha256=expected[pairs[h,s]])
                emit(r)
                runs.append(r)
            if stopping:
                break
        measure_end = time.monotonic_ns()
        measure_ended_at = now()
        summary = summarize(runs)
        summary.update(measure_started_at=measure_started_at,measure_ended_at=measure_ended_at,
                       measurement_wall_ns=measure_end-measure_start, summary_ns=time.monotonic_ns()-measure_end,
                       ended_at=now(), study_wall_ns=time.monotonic_ns()-start)
        emit(summary)
    print(json.dumps(summary,indent=2))


if __name__=='__main__':
    main()
