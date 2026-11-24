"""One-input-at-a-time G3 proof duplicate measurement (Linux, no dependencies)."""
import csv
import ctypes
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import tempfile
import time


SOLVER = Path('/tmp/sat-hour-c87b8cb/solver')
BENCH = Path('/tmp/sat-hour-c87b8cb/bench')
SOLVER_SHA = 'de55954cf0247d20b5de21ae62e16367ea6fa873d2a61162a2245e6e383bc912'
SAMPLE_SHA = 'b39f7feb5db4ae676d910662868095104d9f8e7b8235971e907e5b7b6703f11a'
FPC = ('--focused-phase-cycle',)
SWEEP = ('--sweep', '--sweep-min-effort', '100000')
ARMS = {'fpc': FPC, 'sweep': SWEEP, 'fpc-sweep': FPC + SWEEP}
HEX = r'[0-9a-f]{64}'


def sha(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


def emit(kind, **fields):
    print(json.dumps(dict(kind=kind, **fields), separators=(',', ':')), flush=True)


def compare_bytes(first, second):
    with first.open('rb') as a, second.open('rb') as b:
        while True:
            left = a.read(1 << 20)
            right = b.read(1 << 20)
            if left != right:
                return False
            if not left:
                return True


@dataclass
class Process:
    code: int | None
    out: str
    err: str
    seconds: float
    limit: str | None


def subreaper():
    # bench starts drat-trim in a separate process group. On a hard deadline
    # make the orphaned checker our child, then kill and reap it as well.
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.prctl(36, 1, 0, 0, 0) != 0:  # Linux PR_SET_CHILD_SUBREAPER
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error))


def kill_process(pid, *, group=False):
    try:
        (os.killpg if group else os.kill)(pid, signal.SIGKILL)
    except ProcessLookupError:
        pass


def run(argv, *, deadline, own_limit, tmp):
    start = time.monotonic()
    remaining = deadline - start
    if remaining <= 0:
        return Process(None, '', '', 0.0, 'deadline_not_started')
    limit = min(own_limit, remaining)
    with subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          start_new_session=True, env={**os.environ, 'TMPDIR': str(tmp)}) as p:
        try:
            out, err = p.communicate(timeout=max(0.0, limit - (time.monotonic() - start)))
            hit_limit = None
        except subprocess.TimeoutExpired:
            hit_limit = 'deadline_killed' if remaining <= own_limit else 'external_timeout'
            kill_process(p.pid, group=True)
            p.wait()
            pid = os.getpid()
            children = Path(f'/proc/{pid}/task/{pid}/children')
            for child in children.read_text().split():
                kill_process(int(child))
            while True:
                try:
                    os.waitpid(-1, 0)
                except ChildProcessError:
                    break
            out, err = p.communicate()
        return Process(p.returncode, out.decode(errors='replace'), err.decode(errors='replace'),
                       time.monotonic() - start, hit_limit)


def checked_stream(drat, input_path, proof, receipt, *, deadline, tmp):
    p = run((BENCH, 'check-proof', '--timeout', '600', '--drat-trim', drat, input_path, proof),
            deadline=deadline, own_limit=605.0, tmp=tmp)
    lines = p.out.splitlines()

    def digest(prefix):
        values = [line.rsplit('sha256=', 1)[-1] for line in lines if line.startswith(prefix)]
        return values[0] if len(values) == 1 and re.fullmatch(HEX, values[0]) else None

    input_sha = digest(f'input: {input_path} sha256=')
    proof_sha = digest(f'proof: {proof} sha256=')
    canonical_sha = digest('canonical formula sha256=')
    info = {}
    for line in p.err.splitlines():
        if line.startswith('{'):
            try:
                info = json.loads(line)
            except json.JSONDecodeError:
                pass
    verdict_lines = [line for line in lines if line in ('verified', 'rejected', 'inconclusive')]
    receipt.update(check_exit=p.code, check_s=p.seconds, checker_s=info.get('wall_seconds'),
                   check_input_sha256=input_sha, check_proof_sha256=proof_sha,
                   canonical_sha256=canonical_sha, check_timeout=info.get('timeout'),
                   check_verdict_lines=verdict_lines, check_limit=p.limit,
                   bytes_submitted=(receipt['proof_bytes'] if p.code is not None else 0))
    if (not p.limit and p.code == 0 and verdict_lines == ['verified'] and info.get('verified') is True
            and input_sha == receipt['input_sha256'] and proof_sha == receipt['proof_sha256'] and canonical_sha):
        receipt['outcome'] = 'checked_verified'
        receipt['checked_bytes'] = receipt['proof_bytes']
    elif p.limit:
        receipt['outcome'] = p.limit
    elif p.code == 1 and verdict_lines == ['rejected']:
        receipt['outcome'] = 'check_rejected'
    elif p.code == 3 and verdict_lines == ['inconclusive']:
        receipt['outcome'] = 'check_inconclusive'
    else:
        receipt['outcome'] = 'invalid_check_receipt'
    if receipt['outcome'] != 'checked_verified':
        receipt.update(check_failure_stdout=p.out[-4000:], check_failure_stderr=p.err[-4000:])


def one_group(row, drat, hashes, deadline):
    input_path = Path(row['input'])
    expected_sha = row['input_sha256']
    start = time.monotonic()
    source_sha = None
    source_error = None
    if start < deadline:
        try:
            source_sha = sha(input_path)
        except OSError as err:
            source_error = str(err)
    emit('input', index=int(row['index']), input=str(input_path), expected_input_sha256=expected_sha,
         input_sha256=source_sha, input_hash_s=(time.monotonic() - start if start < deadline else 0),
         source_error=source_error)
    with tempfile.TemporaryDirectory(prefix='g3-proof-reuse-', dir='/tmp') as temp:
        tmp = Path(temp)
        prior = []
        for arm, flags in ARMS.items():
            receipt = dict(index=int(row['index']), arm=arm, input_sha256=source_sha, **hashes,
                           expected_ticks=int(row[f'{arm}_work_ticks']), original_wall_s=float(row[f'{arm}_wall_seconds']))
            if time.monotonic() >= deadline or source_sha != expected_sha:
                receipt['outcome'] = 'deadline_not_started' if time.monotonic() >= deadline else 'source_digest_mismatch'
                emit('arm', **receipt)
                continue
            proof = tmp / f'{arm}.drat'
            p = run((SOLVER, *flags, '--time-limit', '30', '--proof-format', 'binary', input_path, proof),
                    deadline=deadline, own_limit=31.0, tmp=tmp)
            lines = p.out.splitlines()
            statuses = [line for line in lines if line == 's' or line.startswith(('s ', 's\t'))]
            ticks = [line for line in lines if line.startswith('c work-ticks ')]
            tick_matches = len(ticks) == 1 and re.fullmatch(r'c work-ticks (\d+)', ticks[0])
            work_ticks = int(tick_matches[1]) if tick_matches else None
            receipt.update(solver_exit=p.code, statuses=statuses, work_ticks=work_ticks,
                           generation_s=p.seconds, generation_limit=p.limit)
            try:
                if proof.is_file():
                    start = time.monotonic()
                    receipt.update(proof_bytes=proof.stat().st_size, proof_sha256=sha(proof),
                                   proof_hash_s=time.monotonic() - start)
                if p.limit:
                    receipt['outcome'] = p.limit
                elif p.code != 20 or statuses != ['s UNSATISFIABLE'] or work_ticks != receipt['expected_ticks']:
                    receipt.update(outcome='generation_mismatch', generation_stderr=p.err[-4000:])
                elif 'proof_sha256' not in receipt:
                    receipt['outcome'] = 'missing_proof'
                else:
                    start = time.monotonic()
                    matched = []
                    for other, file in prior:
                        if (other['proof_bytes'] == receipt['proof_bytes']
                                and other['proof_sha256'] == receipt['proof_sha256']
                                and compare_bytes(file, proof)):
                            matched.append(other)
                    receipt.update(compare_s=time.monotonic() - start,
                                   identical_earlier_arms=[other['arm'] for other in matched])
                    checked = next((other for other in matched if other['outcome'] == 'checked_verified'), None)
                    if checked is not None:
                        receipt.update(outcome='identical_to_checked', checked_arm=checked['arm'],
                                       canonical_sha256=checked['canonical_sha256'],
                                       avoided_check_s_counterfactual=checked['check_s'],
                                       avoided_checker_s_counterfactual=checked['checker_s'])
                    else:
                        checked_stream(drat, input_path, proof, receipt, deadline=deadline, tmp=tmp)
                    prior.append((receipt, proof))
            except OSError as err:
                receipt.update(outcome='io_error', error=str(err))
            emit('arm', **receipt)


def main():
    sample, drat, deadline_epoch = Path(sys.argv[1]), Path(sys.argv[2]).resolve(), float(sys.argv[3])
    start = time.monotonic()
    deadline = start + min(25 * 60, deadline_epoch - time.time())
    assert os.sched_getaffinity(0) == {13}
    subreaper()
    assert sha(sample) == SAMPLE_SHA
    with sample.open() as f:
        sample_rows = list(csv.DictReader(f, delimiter='\t'))
    assert len(sample_rows) == 20 and [r['input_sha256'] for r in sample_rows] == sorted(r['input_sha256'] for r in sample_rows)
    hashes = dict(solver_sha256=sha(SOLVER), bench_sha256=sha(BENCH), drat_trim_sha256=sha(drat))
    assert hashes['solver_sha256'] == SOLVER_SHA
    emit('start', started_local=time.strftime('%Y-%m-%dT%H:%M:%S%z'), cpu=13, sample_sha256=SAMPLE_SHA,
         **hashes)
    for row in sample_rows:
        one_group(row, drat, hashes, deadline)
    emit('end', elapsed_s=time.monotonic() - start, ended_local=time.strftime('%Y-%m-%dT%H:%M:%S%z'))


if __name__ == '__main__':
    main()
