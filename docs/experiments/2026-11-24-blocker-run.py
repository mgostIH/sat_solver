#!/usr/bin/env python3
"""Reproduce both preregistered blocker panels; invoke from the main repo."""
import datetime
import hashlib
import json
import lzma
import os
from pathlib import Path
import re
import subprocess
import time


OUT = Path(__file__).resolve().parent
PREFIX = OUT / '2026-11-24-blocker'
CANDIDATES = {
    'retain': (Path('tools/bin/cadical').resolve(), '702e0a9bc33d5cb40df8b4c1c6979b729c33fcd3fdcc67c36258a0921f9fad04'),
    'move': (Path('/tmp/sat-hour-c87b8cb/cadical-blocker/build/cadical'), '92f87af57cdfc80c1ce3aebd294e472fdc63acdbf5137b976c22a2257e43a38a'),
}
FAMILIES = (
    ('fpga-routing', '4c89e8704c4970eaa101e160cc0710dc'),
    ('random-graph-xorsat', 'f4215829cd6dd9c735cf07f2c6355b04'),
    ('ramseycube', 'eab89c4c64875472df90dbff468e3f68'),
)
COPIES = (11, 12, 13, 14, 1000)
SCRAMBLE = Path('target/release/sat-scramble')
COUNTERS = {'conflicts', 'decisions', 'propagations', 'propagations_search', 'propagations_probe',
            'propagations_vivify', 'restarted', 'learned', 'reduced', 'searched', 'stabilizations'}
ENV = dict(os.environ, LC_ALL='C')
WALL_CAP = 15


def sha(data):
    return hashlib.sha256(data).hexdigest()


def stamp():
    return datetime.datetime.now().astimezone().isoformat(timespec='milliseconds')


def validate_sat(path, witness):
    with path.open() as cnf:
        header = next(line.split() for line in cnf if line.startswith('p cnf '))
        variables, clauses = map(int, header[2:])
        tokens = [int(field) for line in witness for field in line.split()[1:]]
        if len(tokens) != variables + 1 or tokens[-1:] != [0]:
            raise ValueError('incomplete or malformed SAT model')
        values = [0] * (variables + 1)
        for lit in tokens[:-1]:
            var = abs(lit)
            if not 0 < var <= variables or values[var]:
                raise ValueError('out-of-range or duplicate SAT assignment')
            values[var] = lit
        count, satisfied, pending = 0, False, False
        for line in cnf:
            if line.lstrip().startswith('c'):
                continue
            for raw in line.split():
                lit = int(raw)
                if lit:
                    pending = True
                    satisfied |= values[abs(lit)] == lit
                else:
                    count += 1
                    if not satisfied:
                        raise ValueError(f'false clause #{count}')
                    satisfied, pending = False, False
        if count != clauses or pending:
            raise ValueError('invalid CNF clause count or final terminator')
    return dict(variables=variables, clauses=clauses, model_sha256=sha(('\n'.join(witness) + '\n').encode()))


def verify():
    for executable, expected in CANDIDATES.values():
        if sha(executable.read_bytes()) != expected:
            raise ValueError(f'wrong solver SHA-256: {executable}')
    manifest = {fields[0]: fields[1:] for fields in (
        line.split('\t') for line in Path('benchmarks/sets/dev-race.tsv').read_text().splitlines())}
    sources = {}
    for family, gbd in FAMILIES:
        digest, manifest_family, expected, _, variables, clauses, _ = manifest[gbd]
        compressed = Path('benchmarks/gbd/dev-race') / f'{gbd}.cnf.xz'
        cached = Path('.cache/sat-bench') / f'{digest}.cnf'
        data = compressed.read_bytes()
        if sha(data) != digest or manifest_family != family or lzma.decompress(data) != cached.read_bytes():
            raise ValueError(f'invalid GBD source {gbd}')
        sources[gbd] = (cached, digest, expected, f'p cnf {variables} {clauses}'.encode())
    panel = []
    for seed_idx, seed in enumerate(COPIES):
        offset = seed_idx % len(FAMILIES)
        for family, gbd in FAMILIES[offset:] + FAMILIES[:offset]:
            cached, digest, expected, header = sources[gbd]
            path = Path('/tmp/sat-bench-scr') / f's{seed}' / f'{gbd}.cnf'
            argv = [str(SCRAMBLE), str(cached), f'seed={seed}']
            data = path.read_bytes()
            if subprocess.check_output(argv, env=ENV) != data or data.split(b'\n', 2)[1] != header:
                raise ValueError(f'invalid frozen copy {path}')
            panel.append(dict(family=family, gbd=gbd, expected=expected, seed=seed, input=str(path),
                              input_sha256=sha(data), compressed_sha256=digest, scramble_argv=argv))
    return panel


def measure(phase, index, order, arm, row):
    horizon = phase == 'conflicts'
    executable, digest = CANDIDATES[arm]
    argv = [str(executable), '--modelalllits=true', '--stats=2', '--no-colors']
    argv += ['-c', '10000'] if horizon else []
    argv += [row['input']]
    if horizon:
        argv = ['perf', 'stat', '-x', ';', '--no-big-num', '-e', 'cycles:u,instructions:u', '--'] + argv
    timeout = None if horizon else WALL_CAP
    started = stamp()
    begin = time.monotonic()
    try:
        proc = subprocess.run(argv, capture_output=True, text=True, env=ENV, timeout=timeout)
        elapsed = time.monotonic() - begin
        status = {0: 'UNKNOWN', 10: 'SAT', 20: 'UNSAT'}.get(proc.returncode)
        expected_output = {'SAT': 's SATISFIABLE', 'UNSAT': 's UNSATISFIABLE', 'UNKNOWN': 'c UNKNOWN'}
        lines = proc.stdout.splitlines()
        status_lines = [line for line in lines if line.startswith('s ') or line == 'c UNKNOWN']
        if status is None or status_lines != [expected_output[status]] or (status == 'UNKNOWN' and not horizon):
            raise ValueError(f'unexpected answer: {argv!r}, rc={proc.returncode}, {status_lines}, {proc.stderr}')
        counters = {name: int(value) for name, value in re.findall(r'^c\s+(\w+):\s+(\d+)\b', proc.stdout, re.M)
                    if name in COUNTERS}
        perf_lines = [line for line in proc.stderr.splitlines() if line.count(';') >= 4]
        perf = {}
        for line in perf_lines:
            value, _, event, ns, percent, *_ = line.split(';')
            perf[event] = dict(value=int(value), event_run_ns=int(ns), event_run_pct=float(percent))
        if horizon and (not {'conflicts', 'decisions', 'propagations'} <= counters.keys()
                        or perf.keys() != {'cycles:u', 'instructions:u'}):
            raise ValueError(f'missing horizon counters: {argv!r}, {counters!r}, {proc.stderr}')
        if status != 'UNKNOWN' and status.lower() != row['expected']:
            raise ValueError(f'GBD status mismatch: {argv!r}, {status}')
        check_start = time.monotonic()
        witness = [line for line in lines if line.startswith('v ')]
        check = 'independently_checked_sat' if status == 'SAT' else 'unchecked_unsat' if status == 'UNSAT' else 'not_applicable'
        validation = validate_sat(Path(row['input']), witness) if status == 'SAT' else None
        check_s = time.monotonic() - check_start if validation is not None else None
        rc = proc.returncode
    except subprocess.TimeoutExpired:
        elapsed = time.monotonic() - begin
        status, check, rc = 'TIMEOUT', 'not_applicable', None
        counters, perf, validation, check_s = {}, {}, None, None
    return dict(row, phase=phase, index=index, order=order, arm=arm, argv=argv,
                solver_sha256=digest, started=started, wall_s=elapsed, wall_limit_s=timeout,
                rc=rc, status=status, check=check, model_check_s=check_s,
                validation=validation, counters=counters, perf=perf)


def main():
    if os.sched_getaffinity(0) != {14}:
        raise ValueError('invoke under taskset -c 14 from the main repo')
    start = time.monotonic()
    with open(f'{PREFIX}-ledger.tsv', 'x', buffering=1) as ledger, open(f'{PREFIX}-raw.jsonl', 'x', buffering=1) as records:
        print('phase\tindex\torder\tarm\tseed\tfamily\tstatus\tstarted_local\twall_s\tmodel_check_s', file=ledger)
        started = stamp()
        panel = verify()
        print(f'verify\t-\t-\t-\t-\t-\tverified\t{started}\t{time.monotonic()-start:.9f}\t-', file=ledger)
        for phase_idx, phase in enumerate(('conflicts', 'solve')):
            phase_start, phase_stamp = time.monotonic(), stamp()
            for index, row in enumerate(panel, 1):
                arms = tuple(CANDIDATES)
                if (index + phase_idx) % 2 == 0:
                    arms = arms[::-1]
                for order, arm in enumerate(arms, 1):
                    rec = measure(phase, index, order, arm, row)
                    print(json.dumps(rec, separators=(',', ':')), file=records)
                    check_s = rec['model_check_s']
                    print(phase, index, order, arm, 's'+str(row['seed']), row['family'], rec['status'],
                          rec['started'], f'{rec["wall_s"]:.9f}', '-' if check_s is None else f'{check_s:.9f}',
                          file=ledger, sep='\t')
            print(f'{phase}-total\t-\t-\t-\t-\t-\tcomplete\t{phase_stamp}\t{time.monotonic()-phase_start:.9f}\t-', file=ledger)
        print(f'experiment-total\t-\t-\t-\t-\t-\tcomplete\t{started}\t{time.monotonic()-start:.9f}\t-', file=ledger)


if __name__ == '__main__':
    main()
