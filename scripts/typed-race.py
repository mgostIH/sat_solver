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
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


def digest(path):
    with path.open('rb') as file:
        return hashlib.file_digest(file, 'sha256').hexdigest()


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
    ap.add_argument('--range-solver', type=Path, required=True, help='same build with the experimental pass')
    ap.add_argument('--out', type=Path, required=True, help='new directory, never overwritten')
    ap.add_argument('--jobs', type=int, default=1, choices=range(1, 14))
    ap.add_argument('--z3', type=Path, help='also measure Z3 on the unmodified SMT-LIB')
    ap.add_argument('--cvc5', type=Path, help='also measure cvc5 on the unmodified SMT-LIB')
    args = ap.parse_args()
    args.solver = args.solver.resolve(strict=True)
    args.range_solver = args.range_solver.resolve(strict=True)
    if args.z3:
        args.z3 = args.z3.resolve(strict=True)
    if args.cvc5:
        args.cvc5 = args.cvc5.resolve(strict=True)
    shas = {p: digest(p) for p in (args.solver, args.range_solver, args.z3, args.cvc5) if p}
    rows = []
    for manifest, root in args.panel:
        with open(manifest, newline='') as file:
            for row in csv.DictReader(file, delimiter='\t'):
                if row['split'] == args.split:
                    if digest(Path(root) / row['path']) != row['sha256']:
                        raise ValueError(f'input content differs: {row}')
                    start = time.monotonic()
                    check_contract(Path(root) / row['path'])
                    rows.append((root, row, time.monotonic() - start))
    if not rows or len({r['sha256'] for _, r, _ in rows}) != len(rows):
        ap.error('empty split or duplicate input bytes across panel')
    args.out.mkdir(parents=True, exist_ok=False)
    # Rotate adjacent serial arms; compare the variant both with its same-binary control and original twins.
    arms = [('native', args.solver), ('range', args.range_solver), ('twin', args.solver), ('off', args.range_solver)]
    if args.z3:
        arms.append(('z3', args.z3))
    if args.cvc5:
        arms.append(('cvc5', args.cvc5))
    env = {k: v for k, v in os.environ.items() if k not in {'CADICAL_API_TRACE', 'BITWUZLA_SAT_TRACE', 'TYPED_MEMORY_RANGES'}}

    def trial(index_row):
        index, (root, row, preflight) = index_row
        results = []
        raw = args.out / row['sha256']
        raw.mkdir()
        for position in range(len(arms)):
            name, binary = arms[(position + index) % len(arms)]
            cmd = [str(binary), '--stats', '--print-model', '-t', '5000', str(Path(root) / row['path'])]
            if name == 'z3':
                cmd = [str(binary), '-smt2', '-model', '-t:5000', str(Path(root) / row['path'])]
            elif name == 'cvc5':
                cmd = [str(binary), '--produce-models', '--dump-models', '--tlimit-per=5000', str(Path(root) / row['path'])]
            cell_env = env | {'TYPED_MEMORY_RANGES': '1'} if name == 'range' else env
            with (raw / f'{name}.stdout').open('wb') as stdout, (raw / f'{name}.stderr').open('wb') as stderr:
                start = time.monotonic()
                proc = subprocess.run(['timeout', '-k', '1', '6', *cmd], stdout=stdout, stderr=stderr, env=cell_env)
                wall = time.monotonic() - start
            # A process answering after the deadline may still provide diagnostic counters.
            out = (raw / f'{name}.stdout').read_bytes()
            tokens = re.findall(rb'^(sat|unsat|unknown)\r?$', out, re.MULTILINE)
            token = tokens[0].decode() if len(tokens) == 1 else None
            if proc.returncode in {124, 137} or token == 'unknown' or (wall > 5 and proc.returncode == 0):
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
                            'stdout_sha256': hashlib.sha256(out).hexdigest(),
                            'preflight_s': preflight, 'scan_begin': err.count(b'typed-memory begin\n'),
                            'scan_end': len(additions),
                            'range_env': name == 'range', 'reads': sum(int(a) for a, _ in additions),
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
