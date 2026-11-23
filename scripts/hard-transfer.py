#!/usr/bin/env -S uv run
# /// script
# requires-python = ">=3.11"
# ///
"""Preprocess a CNF and solve it, preserving the original-variable witness.

Usage: uv run scripts/hard-transfer.py {satsuma,sbva} INPUT
The outer sat-bench timeout covers the entire pipeline. Telemetry is saved under
/tmp/hard-transfer, keyed by a hash of the input path and arm.
"""
import json
from hard_common import canonicalize, input_key, scratch
from pathlib import Path
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parent.parent
arm, input_name = sys.argv[1:]
assert arm in ("satsuma", "sbva")
source = Path(input_name).resolve()
telemetry = Path('/tmp/hard-transfer')
telemetry.mkdir(exist_ok=True)


def header(path):
    with open(path) as f:
        for line in f:
            if line.startswith('p cnf '):
                fields = line.split()
                return [int(fields[2]), int(fields[3])]
    raise ValueError(f'no CNF header: {path}')


with scratch() as tmp:
    canonical = tmp / 'input.cnf'
    original = canonicalize(source, canonical)
    reduced = tmp / 'reduced.cnf'
    log = Path(tmp) / 'pre.log'
    if arm == 'satsuma':
        cmd = [str(ROOT/'tools/bin/satsuma'), 'fix', str(canonical), '--add-reduced-as-unit', '--out-file', str(reduced)]
    else:
        cmd = [str(ROOT/'tools/bin/sbva'), '-i', str(canonical), '-o', str(reduced), '-t', '10']
    start = time.monotonic()
    with log.open('w') as f:
        proc = subprocess.run(cmd, stdout=f, stderr=subprocess.STDOUT)
    elapsed = time.monotonic() - start
    record = {'arm': arm, 'input': str(source), 'pre_seconds': elapsed,
              'pre_exit': proc.returncode, 'before': original,
              'after': header(reduced) if reduced.exists() else None,
              'pre_log': log.read_text(errors='replace')}
    with (telemetry / f'{input_key(source)}.{arm}.json').open('w') as f:
        json.dump(record, f)
    if proc.returncode != 0 or record['after'] is None:
        print('c preprocessing failed')
        sys.exit(1)
    proc = subprocess.run([str(ROOT/'tools/bin/kissat'), '-q', str(reduced)], stdout=subprocess.PIPE)
    for line in proc.stdout.decode(errors='replace').splitlines():
        if line.startswith('v '):
            lits = [int(x) for x in line[2:].split()]
            lits = [x for x in lits if x != 0 and abs(x) <= original[0]]
            if lits:
                print('v', *lits)
        else:
            print(line)
    if proc.returncode == 10:
        print('v 0')
    sys.exit(proc.returncode)
