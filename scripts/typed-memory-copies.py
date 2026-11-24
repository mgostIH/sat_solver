# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Permute the frozen, single-check KLEE premise rows (not independent programs)."""

import argparse
import csv
import hashlib
import random
import runpy
from pathlib import Path

smt = runpy.run_path(str(Path(__file__).with_name('typed-check.py')))


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('manifest', type=Path)
    ap.add_argument('root', type=Path)
    ap.add_argument('out', type=Path, help='new directory for copies and manifest')
    args = ap.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    with args.manifest.open() as file:
        rows = list(csv.DictReader(file, delimiter='\t'))
    with (args.out / 'manifest.tsv').open('x') as manifest:
        print('split\tsource\tpath\tsha256', file=manifest)
        for group in ('klee-coreutils-csplit', 'klee-coreutils-factor'):
            row = next(r for r in rows if r['source'] == group and r['split'] == 'discovery')
            raw = (args.root / row['path']).read_bytes()
            assert hashlib.sha256(raw).hexdigest() == row['sha256']
            commands = [(smt['items'](f), f) for f in smt['forms'](raw.decode())]
            # These sources have only independent sort-literal declarations and pure assertions.
            front, decls, assertions, tail = [], [], [], []
            names = []
            for fields, form in commands:
                head = fields[0]
                if head in {'set-info', 'set-logic'} and not decls and not assertions:
                    front.append(form)
                elif head == 'declare-fun' and fields[2] == '()' and not assertions and not tail:
                    name = fields[1]
                    assert smt['SYMBOL'].fullmatch(name) and name not in names
                    names.append(name)
                    decls.append(form)
                elif head == 'assert' and not tail:
                    assertions.append(form)
                elif head in {'check-sat', 'exit'}:
                    tail.append(head)
                else:
                    raise ValueError(f'unsupported command for permutation: {head}')
            assert tail == ['check-sat', 'exit']
            for seed in range(2411, 2416):
                rng = random.Random(seed)
                def reorder(seq):
                    return rng.sample(seq, len(seq))
                aliases = {name: f'typed_perm_{i}' for i, name in enumerate(reorder(names))}
                assert b'typed_perm_' not in raw
                def rename(form):
                    return smt['TOKEN'].sub(lambda m: aliases.get(m[0], m[0]), form)
                parts = front + list(map(rename, reorder(decls))) + list(map(rename, reorder(assertions)))
                data = ('\n'.join(parts + [f'({h})' for h in tail]) + '\n').encode()
                path = Path(f'{Path(row["path"]).stem}-s{seed}.smt2')
                (args.out / path).write_bytes(data)
                print('copies', group, path, hashlib.sha256(data).hexdigest(), sep='\t', file=manifest)


if __name__ == '__main__':
    main()
