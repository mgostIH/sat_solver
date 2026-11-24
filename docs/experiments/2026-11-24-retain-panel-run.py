#!/usr/bin/env python3
"""Run the frozen transfer or broad panel, sequentially on CPU 14."""
import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import subprocess
import sys
import time

D = Path('/tmp/sat-hour-c87b8cb')
PLAIN, NEW, BENCH = D/'retain/plain', D/'retain/solver-final', D/'bench-stats'
SHA = ('6e3ff52922ee4f59b34279a5702534f40dffb6250edb62577dfefeabc7d6f986',
       '899fa3d7c7af3ae5f1cb6dea5b06651a53c108ee531941821f5beb75e33b5aa7',
       '173d26ec946e927fa469b5ea394ad806f200d12b8d6542c858a58ca2beed37bc')
STATS = ('conflicts', 'decisions', 'propagations', 'retained_satisfied_watches',
         'watch_replacement_probes', 'sweep_seconds', 'subsume_seconds')
EXTRA = ('search_propagations', 'total_seconds', 'parse_seconds', 'work_ticks')
OUT = Path(__file__).resolve().parent / '2026-11-24-retain-panel.jsonl'
ORIGINAL = OUT.with_name('2026-11-24-blocker-raw.jsonl')
SEED1 = Path('/tmp/SpeedCensus/copy1')
FLAG = '--retain-satisfied-watch'
ENV = dict(os.environ, LC_ALL='C')


def digest(data):
    return hashlib.sha256(data).hexdigest()


def stamp():
    return datetime.datetime.now().astimezone().isoformat(timespec='milliseconds')


def emit(record):
    with OUT.open('a') as out:
        print(json.dumps(record, separators=(',', ':')), file=out)


def verify():
    assert os.sched_getaffinity(0) == {14}
    assert tuple(digest(path.read_bytes()) for path in (PLAIN, NEW, BENCH)) == SHA


def transfer():
    paths = {}
    for line in ORIGINAL.read_text().splitlines():
        row = json.loads(line)
        paths[row['input']] = {k: row[k] for k in ('input_sha256','gbd','family','seed','expected')}
    assert len(paths) == 15
    for p, data in paths.items():
        assert digest(Path(p).read_bytes()) == data['input_sha256']
    return paths


def broad():
    paths = {}
    for line in SEED1.with_name('copy-hashes.txt').read_text().splitlines():
        signature, p = line.split(maxsplit=1)
        assert Path(p).parent == SEED1 and digest(Path(p).read_bytes()) == signature
        paths[p] = {'input_sha256': signature, 'gbd': Path(p).stem, 'seed': 1}
    assert len(paths) == 40 and set(paths) == {str(p) for p in SEED1.glob('*.cnf')}
    return paths


def horizon(paths):
    validate_sat = runpy.run_path(str(ORIGINAL.with_name('2026-11-24-blocker-run.py')))['validate_sat']
    for i, (p, data) in enumerate(sorted(paths.items())):
        arms = ('plain','off','on')
        signatures = {}
        for arm in arms[i % 3:] + arms[:i % 3]:
            argv = [str(PLAIN if arm == 'plain' else NEW), '--conflicts', '10000']
            if arm == 'on':
                argv.append(FLAG)
            argv.append(p)
            started, begin = stamp(), time.monotonic()
            proc = subprocess.run(argv, capture_output=True, text=True, env=ENV)
            elapsed = time.monotonic()-begin
            status = {0: 'UNKNOWN', 10: 'SATISFIABLE', 20: 'UNSATISFIABLE'}[proc.returncode]
            lines = proc.stdout.splitlines()
            assert [line for line in lines if line.startswith('s ')] == ['s '+status]
            stats = {}
            non_time = []
            for line in lines:
                m = re.fullmatch(r'c (\w+)\s*[:=]?\s+([0-9]+(?:\.[0-9]+)?)', line)
                if m:
                    key, value = m.groups()
                    if key in (*STATS, *EXTRA):
                        stats[key] = float(value) if '.' in value else int(value)
                    if key.endswith('_seconds') or key == 'retained_satisfied_watches':
                        continue
                non_time.append(line)
            checked = ('sat_verified' if status == 'SATISFIABLE' else 'unsat_unchecked' if status == 'UNSATISFIABLE' else 'unknown')
            if checked == 'sat_verified':
                validate_sat(Path(p), [line for line in lines if line.startswith('v ')])
            assert set(STATS) - {'retained_satisfied_watches'} <= stats.keys(), (argv, stats, proc.stdout[-3000:])
            assert arm == 'plain' or 'retained_satisfied_watches' in stats
            signatures[arm] = digest(('\n'.join(non_time)+'\n').encode())
            emit(dict(data, phase='horizon', arm=arm, argv=argv, input=p, started=started,
                      wall_seconds=elapsed, verdict=checked, exit_code=proc.returncode,
                      stdout_nontime_sha256=signatures[arm], solver_stats=stats))
        emit(dict(data, phase='off_equivalence', input=p, matches=signatures['plain'] == signatures['off']))


def timing(paths, phase, timeout, arms):
    raw = D/'retain'/f'panel-{phase}-bench.jsonl'
    assert not raw.exists()
    argv = [str(BENCH), 'run', '--jobs', '1', '--timeout', str(timeout), '--out', str(raw), '--tag', 'retain-'+phase]
    for arm in arms:
        flag = ' '+FLAG if arm == 'on' else ''
        argv.extend(['--solver', f'{arm}={NEW}{flag} {{input}}'])
    for name in STATS:
        argv.extend(['--stat', name])
    argv.extend(['--instances', *sorted(paths)])
    started, begin = stamp(), time.monotonic()
    emit(dict(phase=phase+'_start', started=started, argv=argv, bench_sha256=SHA[2], solver_sha256=SHA[1]))
    rc = subprocess.run(argv, env=ENV).returncode
    ended, elapsed = stamp(), time.monotonic()-begin
    n = 0
    for line in raw.read_text().splitlines():
        row = json.loads(line)
        row['phase'] = phase
        emit(row)
        n += 1
    emit(dict(phase=phase+'_end', started=started, ended=ended, wall_seconds=elapsed, rc=rc, records=n))
    assert rc == 0 and n == len(paths)*len(arms)


if __name__ == '__main__':
    verify()
    if sys.argv[1:] == ['transfer']:
        assert not OUT.exists()
        paths = transfer()
        started, begin = stamp(), time.monotonic()
        emit(dict(phase='horizon_start', started=started, plain_sha256=SHA[0], new_sha256=SHA[1]))
        horizon(paths)
        emit(dict(phase='horizon_end', started=started, ended=stamp(), wall_seconds=time.monotonic()-begin))
        timing(paths, 'transfer', 15, ('on','off'))
    elif sys.argv[1:] == ['broad']:
        timing(broad(), 'broad', 20, ('off','on','off_twin'))
    else:
        raise SystemExit('expected transfer or broad')
