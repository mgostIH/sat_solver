# /// script
# requires-python = ">=3.11"
# dependencies = ["z3-solver==4.16.0.0"]
# ///
"""Build five disjoint GCD permutations and validate the emitted remainder-width equivalences."""

import argparse
import csv
import hashlib
import json
import os
from pathlib import Path
import random
import runpy
import subprocess
import sys

HERE = Path(__file__).resolve().parent
smt = runpy.run_path(str(HERE / 'typed-check.py'))
require = smt['require']


def copies(root, manifest, out):
    with manifest.open() as f:
        row = next(r for r in csv.DictReader(f, delimiter='\t')
                   if r['source'] == 'cbmc-svcomp14-gcd' and r['split'] == 'discovery')
    raw = (root / row['path']).read_bytes()
    require(hashlib.sha256(raw).hexdigest() == row['sha256'], 'GCD input pin mismatch')
    front, decls, defs, asserts, tail, names = [], [], [], [], [], set()
    for form in smt['forms'](raw.decode()):
        fields = smt['items'](form)
        head = fields[0]
        if head in {'set-info', 'set-logic'}:
            front.append(form)
        elif head in {'declare-fun', 'define-fun'} and fields[2] == '()' and not tail:
            name = smt['symbol'](fields[1])
            require(name not in names, 'duplicate symbol')
            names.add(name)
            (decls if head == 'declare-fun' else defs).append(form)
        elif head == 'assert' and not tail:
            asserts.append(form)
        else:
            tail.append(form)
    require(tail == ['(check-sat)', '(exit)'] and b'typed_perm_' not in raw, 'unexpected GCD envelope')
    with (out / 'copies.tsv').open('x') as file:
        print('split\tsource\tpath\tsha256', file=file)
        for seed in range(2511, 2516):
            rng = random.Random(seed)
            aliases = {n: f'typed_perm_{i}' for i, n in enumerate(rng.sample(sorted(names), len(names)))}
            def rename(match):
                token = match[0]
                key = token[1:-1] if token.startswith('|') else token
                return aliases.get(key, token)
            # Sort declarations before dependent definitions, but never permute definitions relative to one another.
            terms = rng.sample(decls, len(decls)) + defs + rng.sample(asserts, len(asserts))
            data = ('\n'.join(front + [smt['TOKEN'].sub(rename, term) for term in terms] + tail) + '\n').encode()
            name = f'gcd-1-s{seed}.smt2'
            (out / name).write_bytes(data)
            print('copies', row['source'], name, hashlib.sha256(data).hexdigest(), file=file, sep='\t')


def check_cases(solver, out):
    env = os.environ | {'TYPED_NARROW_SREM': '1', 'TYPED_WIDTH_AUDIT': '1'}
    results = []
    def emit(name, src, expected):
        path = out / f'{name}.smt2'
        path.write_text(src)
        proc = subprocess.run([solver, '--pp-only', path], env=env, check=True, capture_output=True, text=True)
        lines = [line.removeprefix('typed-width-equivalence ') for line in proc.stderr.splitlines()
                 if line.startswith('typed-width-equivalence ')]
        require(len(lines) == expected and f'typed-width applications={expected}' in proc.stderr.splitlines(), name)
        return lines
    for n, w in [(1, 2), (3, 8), (8, 32)]:
        front = f'(set-logic QF_BV)\n(declare-const _let0 (_ BitVec {n}))\n(declare-const y (_ BitVec {n}))\n'
        a, b = f'((_ sign_extend {w-n}) _let0)', f'((_ sign_extend {w-n}) y)'
        if n == 3:
            # This shared compound and the other free symbol named _let0 would collide in a naive let printer.
            b = f'((_ sign_extend {w-n}) (bvadd y (_ bv1 {n})))'
        rem = f'(bvsrem {a} {b})'
        emitted, = emit(f'emit-{n}-{w}', front + f'(assert (= {rem} (_ bv0 {w})))\n(check-sat)\n', 1)
        require('(let ' not in emitted and '_let0' in emitted, 'audit term captured a free symbol')
        # All 2^(2n) input pairs, including zero, extrema, opposite signs, and narrow MIN % -1.
        miter = out / f'miter-{n}-{w}.smt2'
        miter.write_text(front + f'(assert (not {emitted}))\n(check-sat)\n')
        verified = subprocess.run([sys.executable, HERE/'typed-check.py', 'unsat', miter, '--timeout', '60'],
                                  capture_output=True, text=True, check=True)
        receipt = json.loads(verified.stdout)
        require(receipt['status'] == 'clausal_unsat_verified', str(receipt))
        results.append(dict(n=n, w=w, miter=miter.read_text(), receipt=receipt))
        for kind in ('bvsdiv', 'bvurem'):
            emit(f'not-{kind}-{n}', front + f'(assert (= ({kind} {a} {b}) (_ bv0 {w})))\n(check-sat)\n', 0)
        emit(f'mixed-{n}', front + f'(assert (= (bvsrem {a} ((_ zero_extend {w-n}) y)) (_ bv0 {w})))\n(check-sat)\n', 0)
    (out / 'miters.json').write_text(json.dumps(results, indent=2) + '\n')
    print('Three emitted miters have canonical DRAT checks; nine negative applicability cases stayed inactive.')


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('solver', type=Path)
    ap.add_argument('manifest', type=Path)
    ap.add_argument('root', type=Path)
    ap.add_argument('out', type=Path)
    args = ap.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    copies(args.root, args.manifest, args.out)
    check_cases(args.solver.resolve(), args.out)


if __name__ == '__main__':
    main()
