"""Shared canonical CNF input and timeout-safe scratch management."""
import contextlib
import fcntl
import hashlib
import os
from pathlib import Path
import shutil
import signal
import tempfile

ROOT = Path('/tmp/hard-scratch')


def input_key(path):
    return hashlib.sha256(str(path).encode()).hexdigest()


def canonicalize(source, target):
    """Write one clause per line, retaining all literals and relaxed header bounds."""
    variables = count = 0
    declared = None
    pending = []
    with open(source) as inp, open(target, 'w+') as out:
        out.write(' ' * 100 + '\n')
        for line in inp:
            line = line.strip()
            if not line or line.startswith('c'):
                continue
            if line.split()[0] == 'p':
                fields = line.split()
                if declared is not None or len(fields) != 4 or fields[:2] != ['p', 'cnf']:
                    raise ValueError('invalid CNF header')
                declared = int(fields[2])
                continue
            if line.startswith('%'):
                break
            if declared is None:
                raise ValueError('CNF header missing')
            for word in line.split():
                lit = int(word)
                if lit:
                    variables = max(variables, abs(lit))
                    pending.append(str(lit))
                else:
                    out.write(' '.join(pending) + (' ' if pending else '') + '0\n')
                    pending.clear()
                    count += 1
        if pending:
            out.write(' '.join(pending) + ' 0\n')
            count += 1
        if declared is None:
            raise ValueError('CNF header missing')
        variables = max(variables, declared)
        header = f'p cnf {variables} {count}'
        if len(header) > 100:
            raise ValueError('CNF header too long')
        out.seek(0)
        out.write(header.ljust(100))
    return [variables, count]


def validate_sat(cnf, text):
    """Validate a competition-format witness against every original clause."""
    assignments = {}
    witness = False
    for line in text.splitlines():
        words = line.split()
        if not words or words[0] != 'v':
            continue
        witness = True
        for word in words[1:]:
            lit = int(word)
            if lit:
                variable, value = abs(lit), lit > 0
                if variable in assignments and assignments[variable] != value:
                    raise ValueError('contradictory witness literals')
                assignments[variable] = value
    if not witness:
        raise ValueError('SAT answer has no witness')
    with open(cnf) as f:
        for line in f:
            words = line.split()
            if not words or words[0] in ('c', 'p'):
                continue
            literals = [int(x) for x in words if x != '0']
            if not any(assignments.get(abs(x)) == (x > 0) for x in literals):
                raise ValueError('witness does not satisfy original CNF')


def sweep():
    ROOT.mkdir(exist_ok=True)
    for d in ROOT.iterdir():
        if not d.is_dir():
            continue
        try:
            with (d / '.lock').open('a') as lock:
                try:
                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    continue
                shutil.rmtree(d)
        except FileNotFoundError:
            continue


@contextlib.contextmanager
def scratch():
    ROOT.mkdir(exist_ok=True)
    with (ROOT / '.registry').open('a') as registry:
        fcntl.flock(registry, fcntl.LOCK_EX)
        sweep()
        path = Path(tempfile.mkdtemp(prefix='job-', dir=ROOT))
        lock = (path / '.lock').open('w')
        fcntl.flock(lock, fcntl.LOCK_EX)
    with lock:
        old = signal.getsignal(signal.SIGTERM)
        def terminate(signum, frame):
            raise SystemExit(128 + signum)
        signal.signal(signal.SIGTERM, terminate)
        try:
            yield path
        finally:
            signal.signal(signal.SIGTERM, old)
            shutil.rmtree(path, ignore_errors=True)
