"""Bounded, strict DIMACS input and atomic proof publication for optional CNF certifiers."""

from contextlib import contextmanager
import os
from pathlib import Path
import re
import stat
import tempfile


@contextmanager
def staged_proof(destination, prefix):
    """Publish only a complete proof, never replace a file that appeared concurrently."""
    destination = destination.parent.resolve(strict=True) / destination.name
    with tempfile.NamedTemporaryFile(dir=destination.parent, prefix=prefix, delete=False) as out:
        staged = Path(out.name)
        try:
            yield out
            out.close()
            os.link(staged, destination)
        finally:
            staged.unlink(missing_ok=True)


def input_path(path):
    # Preserve symlink/.. traversal, and keep '-' as the host's stdin sentinel.
    return path if str(path) == '-' else Path.cwd() / path


INPUT_BYTES = 8 * 1024**2
CLAUSES = 250_000
VARIABLES = 200_000
ROWS = 4096
EDGES = 8192
SCAN_WORK = 2_000_000
PROOF_WORK = 2_000_000
PROOF_STEPS = 500_000
PROOF_BYTES = 16 * 1024**2
HEADER = re.compile(rb'p[ \t]+cnf[ \t\r]+(0|[1-9][0-9]{0,6})[ \t\r]+(0|[1-9][0-9]{0,6})[ \t\r]*')
LITERAL = re.compile(rb'(?:0|-?[1-9][0-9]{0,6})')


class Miss(Exception):
    pass


class Budget:
    def __init__(self, work, reason):
        self.remaining = work
        self.reason = reason

    def spend(self, units=1):
        self.remaining -= units
        if self.remaining < 0:
            raise Miss(self.reason)


def read_cnf(path):
    if str(path) == '-' or not path.is_file():
        raise Miss('input-cap')
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NONBLOCK), 'rb') as source:
        info = os.fstat(source.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_size > INPUT_BYTES:
            raise Miss('input-cap')
        data = source.read(INPUT_BYTES + 1)
    if len(data) > INPUT_BYTES:
        raise Miss('input-cap')
    header = None
    clauses = []
    pending = []
    for line in data.split(b'\n'):
        line = line.lstrip(b' \t\r')
        if not line or line.startswith(b'c'):
            continue
        if header is None:
            match = HEADER.fullmatch(line)
            if not match:
                raise Miss('strict-dimacs')
            header = tuple(map(int, match.groups()))
            if header[0] > VARIABLES or header[1] > CLAUSES:
                raise Miss('input-cap')
            continue
        if b'\v' in line or b'\f' in line:
            raise Miss('strict-dimacs')
        for token in line.split():
            if not LITERAL.fullmatch(token):
                raise Miss('strict-dimacs')
            lit = int(token)
            if not lit:
                clauses.append(tuple(pending))
                pending.clear()
                if len(clauses) > header[1]:
                    raise Miss('strict-dimacs')
            elif abs(lit) <= header[0]:
                pending.append(lit)
            else:
                raise Miss('strict-dimacs')
    if header is None or pending or len(clauses) != header[1]:
        raise Miss('strict-dimacs')
    return header[0], clauses


def clause_key(a, b):
    return (a, b) if a < b else (b, a)

