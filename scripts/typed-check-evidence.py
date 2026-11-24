#!/usr/bin/env python3
"""Replay evidence for native census/race JSONL. Run --jobs >1 under scripts/queue.sh."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tempfile
import time


HERE = Path(__file__).resolve().parent
FILES = runpy.run_path(str(HERE / 'typed-check.py'))
digest = FILES['file_sha256']
copy_and_hash = FILES['copy_and_hash']
SAT = 'sat_unchecked'
UNSAT = 'unsat_unchecked'
LANES = ('sat', 'clausal', 'cpc')
VM_BYTES = 4 << 30


def jsonl(path):
    with FILES['regular_file'](path) as stream:
        for line in stream:
            if line.strip():
                yield json.loads(line)


def rooted(root, filename):
    path = (root / filename).resolve()
    if not path.is_relative_to(root):
        raise ValueError(f'evidence path outside {root}: {path}')
    return path


def witness_path(raw, row):
    if row.get('stdout'):
        relative = row['stdout']
    elif 'arm' in row:
        relative = Path(row['sha256']) / (row['arm'] + '.stdout')
    else:
        relative = row['path'] + '.stdout'
    return rooted(raw, relative)


def check_one(lane, source, stdout, args, *, source_sha, model_sha):
    if lane == 'cpc':
        checker = [HERE / 'typed-cpc.py', source, '--timeout', str(args.cpc_timeout),
                   '--max-proof-bytes', str(args.max_proof_bytes)]
        if args.eager_arrays:
            checker.append('--eager-arrays')
        limit = 2 * args.cpc_timeout + 10
    else:
        checker = [HERE / 'typed-check.py', 'sat' if lane == 'sat' else 'unsat', source,
                   '--timeout', str(args.clausal_timeout)]
        if lane == 'sat':
            checker.append(stdout)
            limit = args.clausal_timeout + 10
        else:
            limit = 3 * args.clausal_timeout + 10
    checker_sha, supervisor_sha, guard_sha, z3_sha = args.identities[lane]
    command = [sys.executable, HERE / 'typed-check-supervise.py', '--timeout', str(limit), '--max-output-bytes', '65536',
               '--', '/usr/bin/prlimit', f'--as={VM_BYTES}', '--core=0', '--', sys.executable, *checker]
    start = time.monotonic()
    with tempfile.TemporaryDirectory(prefix='typed-evidence-', dir=args.out.resolve().parent) as scratch:
        proc = subprocess.run(command, capture_output=True, text=True, errors='replace',
                              env={**os.environ, 'TMPDIR': scratch})
    wall = time.monotonic() - start
    try:
        result = bind_receipt(json.loads(proc.stdout), proc.returncode, lane, source_sha, model_sha,
                              checker_sha, supervisor_sha, guard_sha, z3_sha)
    except ValueError:
        result = {'status': 'evidence_inconclusive', 'reason': (
            'whole-checker wall timeout' if proc.returncode in {124, 137}
            else 'no valid checker receipt: ' + (proc.stderr or proc.stdout)[:300])}
    return {'checker_exit': proc.returncode, 'wall_s': wall, **result}


def bind_receipt(result, rc, lane, source_sha, model_sha, checker_sha, supervisor_sha, guard_sha, z3_sha):
    success = {'sat': 'source_sat_verified', 'clausal': 'clausal_unsat_verified',
               'cpc': 'source_cpc_unsat_verified'}[lane]
    if not isinstance(result, dict) or 'status' not in result:
        raise ValueError('invalid evidence receipt')
    if result['status'] == success:
        if (rc != 0 or result.get('source_sha256') != source_sha
                or result.get('model_sha256') != model_sha or result.get('checker_sha256') != checker_sha
                or result.get('supervisor_sha256') != supervisor_sha or result.get('source_guard_sha256') != guard_sha
                or result.get('z3_library_sha256') != z3_sha):
            return {'status': 'evidence_inconclusive', 'reason': 'unbound successful checker receipt'}
    elif rc == 0 or result['status'] not in {'rejected', 'cpc_inconclusive'}:
        return {'status': 'evidence_inconclusive', 'reason': 'unexpected checker verdict'}
    return result


def snapshot(path, expected, workspace, suffix):
    if not isinstance(expected, str) or not re.fullmatch('[a-f0-9]{64}', expected):
        raise ValueError(f'missing or invalid captured SHA-256: {path}')
    target = workspace / (expected + suffix)
    if target.exists():
        if digest(path) != expected:
            raise ValueError(f'SHA-256 mismatch: {path}')
        return target
    # Only the coordinator writes snapshots, before any checker can open them.
    try:
        if copy_and_hash(path, target) != expected:
            raise ValueError(f'SHA-256 mismatch: {path}')
    except BaseException:
        target.unlink(missing_ok=True)
        raise
    return target


def select_source(roots, relative, fingerprint, workspace):
    for root in roots:
        source = rooted(root, relative)
        if source.is_file():
            try:
                return snapshot(source, fingerprint, workspace, '.smt2')
            except ValueError:
                continue
    raise ValueError(f'no SHA-256-matching source in configured roots: {relative}')


def claimed_source(row, roots, raw, workspace):
    if row.get('private_snapshots') is True:
        name = row['sha256'] + '.smt2'
        command = row.get('command')
        if (not isinstance(command, list) or not command or not isinstance(command[-1], str)
                or Path(command[-1]).parts[-2:] != ('snapshots', name)):
            raise ValueError('timed command did not identify its private source snapshot')
        return snapshot(rooted(raw, Path('snapshots') / name), row['sha256'], workspace, '.smt2')
    return select_source(roots, row['path'], row['sha256'], workspace)


def case_receipts(args, pool, workspace):
    work, receipts = {}, []
    panels = {}
    for ledger, root, raw in args.panel:
        panels.setdefault((Path(ledger).resolve(), Path(raw).resolve()), []).append(Path(root).resolve())
    for (ledger, raw), roots in panels.items():
        for row in jsonl(ledger):
            if row['split'] not in args.split or (args.case and Path(row['path']).name not in args.case):
                continue
            fields = ('split', 'source', 'path', 'sha256', 'arm', 'solver_sha256', 'stdout_sha256', 'private_snapshots')
            case = {name: row[name] for name in fields if name in row}
            case.update(native_status=row['status'], ledger=str(ledger))
            lanes = ('sat',) if row['status'] == SAT else ('clausal', 'cpc') if row['status'] == UNSAT else ()
            if not lanes:
                receipts.append((case, 'not_decisive', None, False, None))
                continue
            lanes = [lane for lane in lanes if lane in args.lane]
            if not lanes:
                continue
            try:
                source = claimed_source(row, roots, raw, workspace)
                raw_stdout = witness_path(raw, row)
                stdout = snapshot(raw_stdout, row.get('stdout_sha256'), workspace, '.stdout')
                expected = b'sat' if row['status'] == SAT else b'unsat'
                with stdout.open('rb') as stream:
                    if stream.readline(128).strip() != expected:
                        raise ValueError(f'native stdout does not begin with expected status: {raw_stdout}')
                model_sha = row['stdout_sha256'] if row['status'] == SAT else None
            except (OSError, ValueError) as exc:
                for lane in lanes:
                    receipts.append((case, lane, None, False, {'status': 'evidence_input_error', 'reason': str(exc)}))
                continue
            for lane in lanes:
                key = (lane, row['sha256'], model_sha, args.cpc_timeout if lane == 'cpc' else args.clausal_timeout,
                       args.max_proof_bytes if lane == 'cpc' else None, VM_BYTES, *args.identities[lane])
                if lane == 'cpc' and args.eager_arrays:
                    key += ('arrays-eager-lemmas',)
                reused = key in work
                if not reused:
                    work[key] = pool.submit(check_one, lane, source, stdout, args, source_sha=row['sha256'],
                                            model_sha=model_sha)
                receipts.append((case, lane, key, reused, None))
    for case, lane, key, reused, outcome in receipts:
        if key is None:
            yield {**case, 'lane': lane, 'check': outcome or {'status': 'not_requested'}}
        else:
            yield {**case, 'lane': lane, 'cache_key': key, 'model_sha256': key[2],
                   'reused': reused, 'check': work[key].result()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--panel', nargs=3, action='append', required=True, metavar=('LEDGER', 'ROOT', 'RAW_DIR'),
                        help='repeat with the same LEDGER and RAW_DIR to provide more source roots')
    parser.add_argument('--split', action='append', help='one or more frozen cohort labels (default: discovery)')
    parser.add_argument('--case', action='append', help='optional exact SMT2 basename filter')
    parser.add_argument('--lane', choices=LANES, action='append', help='selected evidence lanes (default: all)')
    parser.add_argument('--out', type=Path, required=True, help='new evidence receipt JSONL')
    parser.add_argument('--jobs', type=int, choices=range(1, 9), default=1)
    parser.add_argument('--clausal-timeout', type=int, default=30)
    parser.add_argument('--cpc-timeout', type=int, default=10)
    parser.add_argument('--max-proof-bytes', type=int, default=16 << 20)
    parser.add_argument('--eager-arrays', action='store_true', help='diagnostic CPC generation with eager array lemmas')
    args = parser.parse_args()
    if min(args.cpc_timeout, args.clausal_timeout, args.max_proof_bytes) < 1:
        parser.error('timeouts and maximum proof bytes must be positive')
    args.lane = args.lane or LANES
    guard_sha = digest(HERE / 'typed-check.py')
    if FILES['z3'] is None:
        parser.error('z3-solver is required (study pin: 4.16.0.0)')
    runtime = {}
    FILES['identify_z3'](runtime)
    supervisor_sha, z3_sha = runtime['supervisor_sha256'], runtime['z3_library_sha256']
    args.identities = {
        'sat': (guard_sha, supervisor_sha, None, z3_sha),
        'clausal': (guard_sha, supervisor_sha, None, z3_sha),
        'cpc': (digest(HERE / 'typed-cpc.py'), supervisor_sha, guard_sha, z3_sha),
    }
    args.split = set(args.split or ('discovery',))
    count = 0
    with tempfile.TemporaryDirectory(prefix='typed-snapshots-', dir=args.out.resolve().parent) as directory:
        with args.out.open('x') as output, ThreadPoolExecutor(max_workers=args.jobs) as pool:
            for row in case_receipts(args, pool, Path(directory)):
                print(json.dumps(row, separators=(',', ':')), file=output, flush=True)
                count += 1
    if not count:
        parser.error('no matching evidence cases')
    print(f'{count} evidence receipts: {args.out}')


if __name__ == '__main__':
    main()
