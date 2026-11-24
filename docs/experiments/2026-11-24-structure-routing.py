"""Live cost screen only. Usage: uv run THIS.py HOST KISSAT PGPBS_SRC INPUT PROOF."""
import os
import sys
import time
from pathlib import Path


def main(host, kissat, src, cnf, proof):
    start = time.perf_counter()
    route = 0
    with cnf.open() as f:
        for line in f:
            fields = line.split()
            if fields[:2] == ['p', 'cnf']:
                n, m = map(int, fields[2:])
                break
        else:
            raise ValueError('missing header')
    if n <= 20000 and m <= 50000:
        import contextlib
        import io
        import runpy
        root = Path(__file__).parent
        pure = runpy.run_path(str(root / '2026-11-24-algebra-probe.py'))
        _, clauses = pure['read_cnf'](cnf)
        covered = sum(len(ids) for _, _, ids in pure['equations'](clauses))
        output = io.StringIO()
        rc = 0
        with contextlib.redirect_stdout(output):
            if covered and covered == m:
                route = 1
                rc = pure['main'](src, cnf, proof)
            elif covered and 2 * covered >= m:
                route = 2
                noisy = runpy.run_path(str(root / '2026-11-24-noisy-parity.py'))
                rc = noisy['main']('informed', kissat, cnf)
        if rc in (10, 20):
            print('c probe_route', route)
            print('c probe_answer', 1)
            print('c probe_ms', round((time.perf_counter() - start) * 1000, 3))
            print(output.getvalue(), end='')
            return rc
    print('c probe_route', route)
    print('c probe_answer', 0)
    print('c probe_ms', round((time.perf_counter() - start) * 1000, 3), flush=True)
    os.execv(host, [host, str(cnf)])


if __name__ == '__main__':
    host, kissat, src, cnf, proof = sys.argv[1:]
    sys.exit(main(host, kissat, Path(src), Path(cnf), Path(proof)))
