#!/usr/bin/env python3
"""Fetch pinned SMT-LIB 2025 program families and reproduce the frozen panel."""

import argparse
import fnmatch
import hashlib
from pathlib import Path
import re
import subprocess
import tempfile

RELEASE = 'https://zenodo.org/records/16740866/files'
ARCHIVES = {
    'QF_ABV': ('klee-selected-smt2', 'e709bac5b6ec9d484f858134f927d0d025514b1b2dcbb8eca9c5dbc16eae0b17'),
    'QF_BV': ('bmc-bv-svcomp14', 'c6b7010feac048f5ef6c455f7454de519cd07d7c4642da6a41465f92e3a8b560'),
}
DEFAULT_ROOT = Path('/dev/shm/typed-study/program')
DEFAULT_MANIFEST = Path(__file__).resolve().parents[1] / 'docs/experiments/typed-program-manifest.tsv'
HEADER = 'split\tsource\tpath\tsha256\n'
BLOCKS = (
    ('discovery', 'klee-coreutils-csplit', 'QF_ABV', 'cu-no-caches/_csplit-query-*.smt2', 6),
    ('discovery', 'klee-coreutils-factor', 'QF_ABV', 'cu-no-caches/_factor-query-*.smt2', 6),
    ('transfer', 'klee-coreutils-expr', 'QF_ABV', 'cu-large-qids/_expr-query-*.smt2', 1),
    ('transfer', 'klee-coreutils-test', 'QF_ABV', 'cu-*/_lbracket-query-*.smt2', 6),
    ('discovery', 'cbmc-svcomp14-byte-add', 'QF_BV', 'byte_add_[12]_true.c.17.smt2', 2),
    ('discovery', 'cbmc-svcomp14-gcd', 'QF_BV', 'gcd_[123]_true.c.17.smt2', 3),
    ('discovery', 'cbmc-svcomp14-sum02', 'QF_BV', 'sum02_true.c.17.smt2', 1),
    ('transfer', 'cbmc-svcomp14-bit-hacks', 'QF_BV',
     ('interleave_bits_true.c.17.smt2', 'modulus_true.c.17.smt2', 'parity_true.c.17.smt2'), 3),
    ('transfer', 'cbmc-svcomp14-num-conversion', 'QF_BV', 'num_conversion_2_true.c.17.smt2', 1),
    ('transfer', 'cbmc-svcomp14-soft-float', 'QF_BV', 'soft_float_[12345]_true.c.cil.c.17.smt2', 3),
)

# SMT-LIB strings escape a quotation mark by doubling it; quoted symbols and
# comments are indivisible, so their contents cannot look like a command.
TOKEN = re.compile(rb'"(?:[^"]|"")*"|\|[^|]*\||;[^\r\n]*|[()]|[^\s();"|]+')


def sha256(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def tokens(data):
    for match in TOKEN.finditer(data):
        token = match[0]
        if not token.startswith(b';'):
            yield token


def single_check(data, logic):
    depth = 0
    commands = []
    for token in tokens(data):
        if token == b'(':
            if depth == 0:
                commands.append([])
            depth += 1
        elif token == b')':
            depth -= 1
            if depth < 0:
                return False
        elif depth == 1:
            commands[-1].append(token)
    disallowed = {b'push', b'pop', b'reset', b'reset-assertions', b'check-sat-assuming'}
    return (depth == 0 and commands.count([b'check-sat']) == 1
            and [b'set-logic', logic.encode()] in commands
            and not disallowed.intersection(c[0] for c in commands if c))


def acquire(archives, logic):
    archive = archives / f'{logic}.tar.zst'
    _, digest = ARCHIVES[logic]
    if not archive.exists():
        with tempfile.NamedTemporaryFile(prefix=f'{logic}.', dir=archives) as temporary:
            subprocess.run(['curl', '-fLsS', '--retry', '3', '-o', temporary.name,
                            f'{RELEASE}/{archive.name}?download=1'], check=True)
            if sha256(Path(temporary.name)) != digest:
                raise SystemExit(f'Archive checksum mismatch: {archive.name}')
            # Keep the downloaded file only after validating it.
            archive.hardlink_to(temporary.name)
    elif sha256(archive) != digest:
        raise SystemExit(f'Archive checksum mismatch: {archive}')
    return archive


def sample(root, logic, archive):
    family = ARCHIVES[logic][0]
    directory = Path('non-incremental') / logic / family
    blocks = [(split, source, (patterns,) if isinstance(patterns, str) else patterns, budget)
              for split, source, block_logic, patterns, budget in BLOCKS if block_logic == logic]
    members = [f'{directory}/{pattern}' for _, _, patterns, _ in blocks for pattern in patterns]
    with tempfile.TemporaryDirectory(prefix=f'{logic}-', dir=root) as temporary:
        scratch = Path(temporary)
        subprocess.run(['tar', '-xf', archive, '-C', scratch, '--wildcards', *members], check=True)
        files = list((scratch / directory).rglob('*.smt2'))
        for split, source, patterns, budget in blocks:
            paths = sorted((path for path in files if any(fnmatch.fnmatchcase(
                path.relative_to(scratch / directory).as_posix(), pattern) for pattern in patterns)),
                key=lambda path: (path.stat().st_size, path.relative_to(scratch).as_posix()))
            if len(paths) < budget:
                raise SystemExit(f'{source}: expected at least {budget} candidates, got {len(paths)}')
            # Midpoint rank in each equal-width rank stratum, smallest first.
            for i in range(budget):
                path = paths[(2 * i + 1) * len(paths) // (2 * budget)]
                relative = path.relative_to(scratch)
                data = path.read_bytes()
                if not single_check(data, logic):
                    raise SystemExit(f'Not a standalone {logic} input: {relative}')
                dest = root / relative
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_bytes(data)
                yield split, source, relative.as_posix(), hashlib.sha256(data).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, default=DEFAULT_ROOT)
    parser.add_argument('--archives', type=Path, help='cache directory (defaults to ROOT/archives)')
    parser.add_argument('--manifest', type=Path, default=DEFAULT_MANIFEST)
    parser.add_argument('--freeze', action='store_true', help='print a new manifest instead of verifying it')
    args = parser.parse_args()
    root = args.root.resolve()
    archives = args.archives.resolve() if args.archives else root / 'archives'
    root.mkdir(parents=True, exist_ok=True)
    archives.mkdir(parents=True, exist_ok=True)
    rows = []
    for logic in ARCHIVES:
        rows.extend(sample(root, logic, acquire(archives, logic)))
    if len({row[3] for row in rows}) != len(rows):
        raise SystemExit('Duplicate selected SMT-LIB file')
    manifest = HEADER + ''.join('\t'.join(row) + '\n' for row in sorted(rows))
    if args.freeze:
        print(manifest, end='')
    elif args.manifest.read_text() != manifest:
        raise SystemExit(f'Inputs differ from frozen manifest: {args.manifest}')
    else:
        print(f'{len(rows)} inputs match {args.manifest}')


if __name__ == '__main__':
    main()
