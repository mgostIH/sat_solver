import csv
import hashlib
import itertools
import json
import resource
import subprocess
import sys
import time
from pathlib import Path

LEADS = (
    'ce4345ce697134021029c2686d5eb04c',
    '37382b66a104f6387b5750bf51942996',
    '9cd3acdb765c15163bc239ae3a57f880',
)
ARCHIVES = (
    '10f58658725d26a71262cd04f3088a1d',
    '18babbd2835b8a37c6299f8b0301c7c9',
    '0c9da400944b002f90fd385d4fdab385',
    '74931e82fd208ed949fa44bccd80df6b',
)
MISSES = ('0876c518e5653369e20fb1ee0bb8db40', 'bd4029974222c7876aba4d12d20fc41e')
BINARY_SHA = 'de55954cf0247d20b5de21ae62e16367ea6fa873d2a61162a2245e6e383bc912'
ARGS = ['--sweep', '--sweep-min-effort', '100000', '--sweep-trace', '--conflicts', '40000', '-n']


def sha256(path):
    with open(path, 'rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


def select(rows, excluded, per_status):
    for status in ('sat', 'unsat'):
        eligible = sorted(
            (r for r in rows if r['result'] == status and r['hash'] not in excluded
             and 10000 <= int(r['clauses']) <= 150000 and 1 <= float(r['kissat_seconds']) <= 20),
            key=lambda r: r['hash'],
        )
        first = {}
        for row in eligible:
            first.setdefault(row['family'], row)
        preferred = list(first.values())
        preferred += [r for r in eligible if r != first[r['family']]]
        yield from preferred[:per_status]


def child_cpu():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def main(manifest, copies_root, solver, out, replicate=False):
    with open(manifest) as f:
        rows = list(csv.DictReader(f, delimiter='\t'))
    by_id = {row['hash']: row for row in rows}
    if replicate:
        suite = [('replication', seed, by_id[gid])
                 for seed, gid in itertools.product(('11', '12', '13', '14'), MISSES)]
    else:
        panel = list(select(rows, set(LEADS + ARCHIVES), 12))
        suite = ([('panel', '1001', row) for row in panel] +
                 [('lead', seed, by_id[gid])
                  for seed, gid in itertools.product(('11', '12', '13', '14', '1000'), LEADS)])
    digest = sha256(solver)
    if digest != BINARY_SHA:
        raise ValueError(f'not the frozen G3 binary: {digest}')
    out.mkdir(parents=True, exist_ok=True)
    with open(out / 'fresh.jsonl', 'x') as ledger:
        for group, seed, row in suite:
            gid = row['hash']
            path = copies_root / f's{seed}' / f'{gid}.cnf'
            digest = sha256(path)
            log = out / f'{gid}-{seed}.log'
            cmd = [str(solver), *ARGS, str(path)]
            start, cpu = time.monotonic(), child_cpu()
            with log.open('xb') as stream:
                try:
                    rc = subprocess.run(cmd, stdout=stream, stderr=subprocess.STDOUT, timeout=45).returncode
                except subprocess.TimeoutExpired:
                    rc = 'timeout'
            record = dict(row, group=group, seed=seed, input_sha256=digest, command=cmd,
                          log=log.name, rc=rc, wall_s=round(time.monotonic() - start, 6),
                          solver_cpu_s=round(child_cpu() - cpu, 6))
            print(json.dumps(record), file=ledger, flush=True)
            print(group, gid[:8], seed, rc, record['wall_s'], flush=True)


if __name__ == '__main__':
    args = sys.argv[1:]
    replicate = args[:1] == ['--replicate-misses']
    main(*(Path(arg) for arg in args[replicate:]), replicate=replicate)
