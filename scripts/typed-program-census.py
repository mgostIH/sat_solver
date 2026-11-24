#!/usr/bin/env python3
"""Run the typed-program discovery panel once, sequentially, with native stats."""

import argparse
from collections import Counter
import csv
import hashlib
import json
from pathlib import Path
import re
import resource
import subprocess
import time

NATIVE_SHA256 = 'e9eff4f5a1d31d68100688ef235b65046b514f0ebd5dc14c359e633e59ac1dde'
DEFAULT_ROOT = Path('/dev/shm/typed-study/program')
DEFAULT_MANIFEST = Path(__file__).resolve().parents[1] / 'docs/experiments/typed-program-manifest.tsv'
ATOM = re.compile(rb'"(?:[^"]|"")*"|\|[^|]*\||;[^\r\n]*|[()]|[^\s();"|]+')
TYPED = re.compile(rb'bv[a-z][a-z_]*|BitVec|Array|concat|extract|zero_extend|sign_extend|repeat|'
                   rb'rotate_left|rotate_right|select|store|const|ite')
STATUS = {'sat', 'unsat', 'unknown'}


def file_sha256(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def syntax_counts(data):
    # These are surface occurrences, not distinct nodes, evaluated operators or
    # sort-inferred typed ITEs. Quoted names, literals and comments cannot match.
    return dict(sorted(Counter(match[0].decode() for match in ATOM.finditer(data)
                               if TYPED.fullmatch(match[0])).items()))


def run_row(binary, root, output, index, row):
    relative = Path(row['path'])
    path = (root / relative).resolve()
    if not path.is_relative_to(root):
        raise SystemExit(f'Input outside ROOT: {path}')
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != row['sha256']:
        raise SystemExit(f'Input checksum mismatch: {path}')
    operators = syntax_counts(data)
    args = [str(binary), '--stats', '--print-model', '-t', '5000', str(path)]
    # An external watchdog lets Python block in waitpid without its 50 ms
    # timeout-polling intervals. Its TERM + KILL deadline is at most 10 s.
    command = ['/usr/bin/timeout', '--kill-after=0.25s', '9.75s', *args]
    stem = f'{index:02d}-{relative.stem}'
    stdout = output / f'{stem}.stdout'
    stderr = output / f'{stem}.stderr'
    with stdout.open('xb') as out, stderr.open('xb') as err:
        before = resource.getrusage(resource.RUSAGE_CHILDREN)
        start = time.monotonic()
        rc = subprocess.run(command, stdout=out, stderr=err).returncode
        wall = time.monotonic() - start
        after = resource.getrusage(resource.RUSAGE_CHILDREN)
    stdout_data = stdout.read_bytes()
    lines = stdout_data.decode(errors='replace').splitlines()
    result = [line for line in lines if line in STATUS]
    if rc == 124 or (rc in (-9, 137) and wall >= 9.7):
        status = 'timeout_external'
    elif rc:
        status = 'error_exit'
    elif result and result[-1] == 'unknown' and wall >= 4.9:
        # The pinned CLI prints bare 'unknown' and exits 0 on its 5 s cap.
        # A bare unknown appreciably before the cap is not called a timeout.
        status = 'timeout_native'
    elif result == ['sat']:
        status = 'sat_unchecked'
    elif result == ['unsat']:
        status = 'unsat_unchecked'
    elif result == ['unknown']:
        status = 'unknown'
    else:
        status = 'error_status'
    stats = {}
    for line in lines + stderr.read_text(errors='replace').splitlines():
        key, delimiter, value = line.partition(': ')
        if delimiter and '::' in key and key[0].isalpha() and ' ' not in key:
            stats[key] = value
    return {**row, 'bytes': len(data), 'status': status, 'stdout_statuses': result,
            'returncode': rc, 'wall_s': wall, 'child_user_s': after.ru_utime - before.ru_utime,
            'wall_wrapper': 'gnu_timeout_waitpid',
            'child_system_s': after.ru_stime - before.ru_stime, 'operators': operators,
            'stdout_sha256': hashlib.sha256(stdout_data).hexdigest(),
            'native_stats': stats, 'stdout': stdout.name, 'stderr': stderr.name}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary', type=Path)
    parser.add_argument('out', type=Path, help='new output directory for JSONL and raw stdout/stderr')
    parser.add_argument('--root', type=Path, default=DEFAULT_ROOT)
    parser.add_argument('--manifest', type=Path, default=DEFAULT_MANIFEST)
    args = parser.parse_args()
    binary = args.binary.resolve()
    if file_sha256(binary) != NATIVE_SHA256:
        raise SystemExit(f'Unexpected native binary checksum: {binary}')
    with args.manifest.open(newline='') as manifest:
        reader = csv.DictReader(manifest, delimiter='\t')
        if reader.fieldnames != ['split', 'source', 'path', 'sha256']:
            raise SystemExit(f'Unexpected manifest schema: {args.manifest}')
        rows = [row for row in reader if row['split'] == 'discovery']
    if not rows:
        raise SystemExit(f'No discovery rows: {args.manifest}')
    args.out.mkdir(parents=True)
    started = time.monotonic()
    with (args.out / 'census.jsonl').open('x') as out:
        for i, row in enumerate(rows):
            receipt = run_row(binary, args.root.resolve(), args.out, i, row)
            print(json.dumps(receipt), file=out, flush=True)
            print(receipt['status'], f"{receipt['wall_s']:.3f}s", row['path'], flush=True)
    print(f'Panel elapsed: {time.monotonic() - started:.3f}s', flush=True)


if __name__ == '__main__':
    main()
