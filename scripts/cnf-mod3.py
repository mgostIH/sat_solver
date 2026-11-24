#!/usr/bin/env python3
"""Refute an original, bipartite exact-cover component by conservation modulo 3."""

import argparse
import json
import os
from pathlib import Path
import signal
import sys
from time import monotonic

from cnf_evidence import Miss, input_path, read_cnf, staged_proof
from cnf_modular import emit

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--host', help='exec this solver on the unmodified input when the prepass abstains')
    parser.add_argument('--linear', action='store_true', help='find arbitrary signed one-hot dependencies by GF(3) elimination')
    parser.add_argument('input', type=Path)
    parser.add_argument('proof', type=Path)
    args = parser.parse_args()
    args.input = input_path(args.input)
    args.proof = Path.cwd() / args.proof
    if os.path.lexists(args.proof):
        parser.error('proof destination must be fresh')
    def cancel(signum, _frame):
        raise SystemExit(128 + signum)
    signal.signal(signal.SIGTERM, cancel)
    start = monotonic()
    try:
        nvars, clauses = read_cnf(args.input)
        with staged_proof(args.proof, '.mod3-') as stream:
            info = emit(clauses, nvars, stream, linear=args.linear)
    except (Miss, OSError) as why:
        print('c mod3 ' + json.dumps({'miss': str(why), 'seconds': monotonic() - start}), flush=True)
        print('c mod3-hit 0', flush=True)
        if args.host:
            if os.path.lexists(args.proof):
                parser.error('proof destination appeared before fallback')
            os.execvp(args.host, [args.host, str(args.input), str(args.proof)])
        print('s UNKNOWN')
        return 0
    print('c mod3 ' + json.dumps(info | {'seconds': monotonic() - start}))
    print('c mod3-hit 1')
    for key in ('steps', 'deletions', 'bytes', 'nodes', 'vertices', 'edges'):
        print(f'c mod3-{key} {info[key]}')
    print('s UNSATISFIABLE')
    return 20


if __name__ == '__main__':
    sys.exit(main())
