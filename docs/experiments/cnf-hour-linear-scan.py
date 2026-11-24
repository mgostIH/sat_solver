"""Price the bounded one-hot census on exact input bytes, without reporting a solver verdict."""

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import sys
from time import monotonic

scripts = Path(__file__).resolve().parents[2] / 'scripts'
sys.path.insert(0, str(scripts))
from cnf_linear import find
from cnf_evidence import Budget, Miss, read_cnf
from cnf_modular import component


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('out', type=Path)
    parser.add_argument('inputs', type=Path, nargs='+')
    args = parser.parse_args()
    with args.out.open('x') as out:
        for path in sorted(args.inputs):
            rec = {'path': str(path), 'size': path.stat().st_size}
            start = monotonic()
            try:
                _, clauses = read_cnf(path)
                rec['sha256'] = hashlib.sha256(path.read_bytes()).hexdigest()
                rec['load_s'] = monotonic() - start
                support, stats = find(clauses, Budget(2_000_000, 'linear-work-cap'))
                rec.update(stats, outcome='dependency')
                count = Counter(abs(x) for row, _ in support for x in row)
                rec['max_incidence'] = max(count.values())
                try:
                    component(clauses, Budget(2_000_000, 'scan-work-cap'))
                    rec['graph_only'] = True
                except Miss as why:
                    rec['graph_reason'] = str(why)
                    rec['graph_only'] = None if 'cap' in str(why) else False
            except Miss as why:
                rec['outcome'] = str(why)
            rec['elapsed_s'] = monotonic() - start
            print(json.dumps(rec), file=out, flush=True)


if __name__ == '__main__':
    main()
