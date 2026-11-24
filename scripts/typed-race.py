# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Paired one-shot Bitwuzla trials. Queue --jobs >1; verify raw witnesses separately."""

import argparse
import csv
import hashlib
import json
import os
import re
import runpy
import stat
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


def snapshot(source, dest, mode):
    digest = hashlib.sha256()
    with os.fdopen(os.open(source, os.O_RDONLY | os.O_NONBLOCK), 'rb') as src:
        if not stat.S_ISREG(os.fstat(src.fileno()).st_mode):
            raise ValueError(f'not a regular file: {source}')
        with dest.open('xb') as copy:
            while chunk := src.read(1 << 20):
                copy.write(chunk)
                digest.update(chunk)
    dest.chmod(mode)
    return digest.hexdigest()


# The acquisition lexer handles quoted symbols, multi-line metadata and SMT-LIB comments.
tokens = runpy.run_path(str(Path(__file__).with_name('typed-program-fetch.py')))['tokens']


def check_contract(path):
    depth = 0
    checked = ended = False
    fields = []
    for token in tokens(path.read_bytes()):
        if token == b'(':
            if depth == 0:
                fields = []
            depth += 1
        elif token == b')':
            depth -= 1
            if depth == 0:
                head = fields[0] if fields else None
                if not checked and fields == [b'check-sat']:
                    checked = True
                elif not checked and head in {b'set-info', b'set-logic', b'declare-fun', b'declare-const', b'define-fun', b'assert'}:
                    pass
                elif checked and not ended and fields == [b'exit']:
                    ended = True
                else:
                    raise ValueError(f'not an ordinary one-shot benchmark: {path}: {head}')
        elif depth == 1:
            fields.append(token)
        elif depth <= 0:
            raise ValueError(f'unbalanced command: {path}')
        if depth < 0:
            raise ValueError(f'unbalanced command: {path}')
    if depth or not checked:
        raise ValueError(f'expected one check-sat: {path}')


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--solver', type=Path, required=True)
    ap.add_argument('--panel', nargs=2, action='append', required=True, metavar=('MANIFEST', 'ROOT'))
    ap.add_argument('--split', required=True)
    ap.add_argument('--candidate', type=Path, required=True, help='native binary containing the experimental pass')
    ap.add_argument('--feature', choices=['range', 'width'], required=True)
    ap.add_argument('--out', type=Path, required=True, help='new directory, never overwritten')
    ap.add_argument('--jobs', type=int, default=1, choices=range(1, 14))
    ap.add_argument('--z3', type=Path, help='also measure Z3 on the unmodified SMT-LIB')
    ap.add_argument('--cvc5', type=Path, help='also measure cvc5 on the unmodified SMT-LIB')
    ap.add_argument('--arms', nargs='+', choices=['native', 'range', 'width', 'off', 'twin', 'z3', 'cvc5'],
                    help='measure only selected arms when adding a missing reference')
    args = ap.parse_args()
    args.solver = args.solver.resolve(strict=True)
    args.candidate = args.candidate.resolve(strict=True)
    if args.z3:
        args.z3 = args.z3.resolve(strict=True)
    if args.cvc5:
        args.cvc5 = args.cvc5.resolve(strict=True)
    args.out = args.out.resolve()
    args.out.mkdir(mode=0o700, parents=True, exist_ok=False)
    snapshots = args.out / 'snapshots'
    snapshots.mkdir(mode=0o700)
    binaries, shas = {}, {}
    for i, p in enumerate(dict.fromkeys(p for p in (args.solver, args.candidate, args.z3, args.cvc5) if p)):
        binaries[p] = snapshots / f'solver-{i}'
        shas[p] = snapshot(p, binaries[p], 0o500)
    rows = []
    for manifest, root in args.panel:
        with open(manifest, newline='') as file:
            for row in csv.DictReader(file, delimiter='\t'):
                if row['split'] == args.split:
                    if not re.fullmatch(r'[a-f0-9]{64}', row['sha256']):
                        raise ValueError('invalid expected digest')
                    inputfile = snapshots / (row['sha256'] + '.smt2')
                    if snapshot(Path(root) / row['path'], inputfile, 0o400) != row['sha256']:
                        raise ValueError(f'input content differs: {row}')
                    start = time.monotonic()
                    check_contract(inputfile)
                    rows.append((inputfile, row, time.monotonic() - start))
    if not rows or len({r['sha256'] for _, r, _ in rows}) != len(rows):
        ap.error('empty split or duplicate input bytes across panel')
    # Rotate adjacent serial arms; compare the variant both with its same-binary control and original twins.
    arms = [('native', args.solver), (args.feature, args.candidate), ('twin', args.solver), ('off', args.candidate)]
    if args.z3:
        arms.append(('z3', args.z3))
    if args.cvc5:
        arms.append(('cvc5', args.cvc5))
    if args.arms:
        arms = [arm for arm in arms if arm[0] in args.arms]
        if len(arms) != len(set(args.arms)):
            ap.error('missing binary for requested arm')
    switches = {'range': 'TYPED_MEMORY_RANGES', 'width': 'TYPED_NARROW_SREM'}
    excluded = {'CADICAL_API_TRACE', 'BITWUZLA_SAT_TRACE', 'TYPED_WIDTH_AUDIT', *switches.values()}
    env = {k: v for k, v in os.environ.items() if k not in excluded}

    def trial(index_row):
        index, (inputfile, row, preflight) = index_row
        results = []
        raw = args.out / row['sha256']
        raw.mkdir()
        for position in range(len(arms)):
            name, binary = arms[(position + index) % len(arms)]
            cmd = [str(binaries[binary]), '--stats', '--print-model', '-t', '5000', str(inputfile)]
            if name == 'z3':
                cmd = [str(binaries[binary]), '-smt2', '-model', '-t:5000', str(inputfile)]
            elif name == 'cvc5':
                cmd = [str(binaries[binary]), '--produce-models', '--dump-models', str(inputfile)]
            # cvc5's own time limit may abort and invoke the desktop crash reporter.
            watchdog = ['timeout', '--signal=KILL', '5'] if name == 'cvc5' else ['timeout', '-k', '1', '6']
            cell_env = env | {switches[name]: '1'} if name == args.feature else env
            with (raw / f'{name}.stdout').open('wb') as stdout, (raw / f'{name}.stderr').open('wb') as stderr:
                start = time.monotonic()
                proc = subprocess.run([*watchdog, *cmd], stdout=stdout, stderr=stderr, env=cell_env)
                wall = time.monotonic() - start
            # A process answering after the deadline may still provide diagnostic counters.
            out = (raw / f'{name}.stdout').read_bytes()
            tokens = re.findall(rb'^(sat|unsat|unknown)\r?$', out, re.MULTILINE)
            token = tokens[0].decode() if len(tokens) == 1 else None
            if proc.returncode in {-9, 124, 137} or token == 'unknown' or (wall > 5 and proc.returncode == 0):
                status = 'timeout_or_unknown'
            elif proc.returncode != 0 or token is None:
                status = 'error'
            elif token == 'unsat':
                status = 'unsat_unchecked'
            else:
                status = 'sat_unchecked'
            stats = {}
            err = (raw / f'{name}.stderr').read_bytes()
            for key, value in re.findall(rb'^([\w:()\-]+::[\w:()\-]+): *(\d+(?:ms)?)\r?$', err + b'\n' + out, re.MULTILINE):
                stats[key.decode()] = value.decode()
            additions = re.findall(rb'^typed-memory reads=(\d+) implications=(\d+)$', err, re.MULTILINE)
            results.append({**row, 'arm': name, 'position': position, 'command': cmd, 'solver_sha256': shas[binary],
                            'watchdog': watchdog, 'binary_origin': str(binary), 'private_snapshots': True,
                            'stdout_sha256': hashlib.sha256(out).hexdigest(),
                            'preflight_s': preflight, 'scan_begin': err.count(b'typed-memory begin\n'),
                            'scan_end': len(additions),
                            'treatment_env': switches[name] if name == args.feature else None,
                            'width_applications': sum(map(int, re.findall(rb'^typed-width applications=(\d+)$', err, re.MULTILINE))),
                            'reads': sum(int(a) for a, _ in additions),
                            'implications': sum(int(b) for _, b in additions), 'wall_s': wall, 'exit': proc.returncode,
                            'token': token, 'status': status, 'stats': stats})
        return results

    with ThreadPoolExecutor(max_workers=args.jobs) as pool, (args.out / 'runs.jsonl').open('x') as file:
        for group in pool.map(trial, enumerate(rows)):
            for result in group:
                print(json.dumps(result, separators=(',', ':')), file=file, flush=True)
    print(f'{len(rows)} inputs, {len(rows) * len(arms)} cells: {args.out}')


if __name__ == '__main__':
    main()
