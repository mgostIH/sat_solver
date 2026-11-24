#!/usr/bin/env python3
"""Check a dense-solver counting hint and produce original-CNF DRAT, or optional VeriPB evidence."""

import argparse
from contextlib import nullcontext
import json
import os
from pathlib import Path
import signal
import sys
from time import monotonic

from cnf_evidence import Budget, Miss, PROOF_WORK, input_path, read_cnf, staged_proof
from cnf_hint import arithmetic, clausal, read_hint, validate


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument('--hint', type=Path, help='certificate text, or - for stdin')
    source.add_argument('--discover', action='store_true', help='infer signed capacity slots in disjoint domain clauses')
    parser.add_argument('--host', help='on abstention exec this solver on the same input and fresh DRAT target')
    parser.add_argument('--pb', action='store_true', help='generate a VeriPB artifact instead; no solver verdict')
    parser.add_argument('input', type=Path)
    parser.add_argument('proof', type=Path)
    args = parser.parse_args()
    if args.pb and args.host:
        parser.error('a fallback DRAT cannot be written to a VeriPB destination')
    path, dest = input_path(args.input), Path.cwd() / args.proof
    if os.path.lexists(dest):
        parser.error('proof destination must be fresh')
    def cancel(signum, _frame):
        raise SystemExit(128 + signum)
    signal.signal(signal.SIGTERM, cancel)
    start = monotonic()
    try:
        nvars, clauses = read_cnf(path)
        if args.discover:
            from cnf_domains import discover
            hint = discover(clauses)
        else:
            with (nullcontext(sys.stdin.buffer) if str(args.hint) == '-' else args.hint.open('rb')) as f:
                hint = read_hint(f, nvars, len(clauses))
        w = validate(clauses, hint, flat=args.pb)
        checked = monotonic()
        modular = False
        emission = Budget(PROOF_WORK, 'hint-emission-cap')
        if not args.pb and not w.derived and not w.root_conflict:
            # Closed exact covers have both sides' equalities; use the short
            # conservation proof when available. Never trust the witness alone.
            from cnf_modular import emit as emit_modular
            try:
                with staged_proof(dest, '.mod3-') as out:
                    receipt = emit_modular(clauses, nvars, out, budget=emission)
                steps, size = receipt['steps'], receipt['bytes']
                modular = True
            except Miss:
                pass
        if not modular:
            with staged_proof(dest, '.hint-') as out:
                steps, size = arithmetic(w, clauses, out) if args.pb else clausal(w, clauses, nvars, out, emission)
    except (Miss, OSError) as why:
        print('c hint ' + json.dumps({'miss': str(why), 'seconds': monotonic() - start}))
        print('c hint-hit 0', flush=True)
        if args.host:
            if os.path.lexists(dest):
                parser.error('proof destination appeared before fallback')
            os.execvp(args.host, [args.host, str(path), str(dest)])
        if not args.pb:
            print('s UNKNOWN')
        return 2 if args.pb else 0
    stats = dict(rows=len(w.rows), holes=len({j for r in w.rows.values() for j in r}), units=len(w.false),
                 derived=len(w.derived), probes=w.probes, merged_cells=sum(len(a) > 1 for r in w.rows.values() for a in r.values()),
                 chains=len(w.chains),
                 modular=int(modular), prepare_seconds=checked-start, emit_seconds=monotonic()-checked, steps=steps, bytes=size)
    print('c hint ' + json.dumps(stats, sort_keys=True))
    print('c hint-hit 1')
    for field in ('rows', 'holes', 'derived', 'units', 'probes', 'merged_cells', 'modular', 'chains', 'steps', 'bytes'):
        print(f'c hint-{field} {stats[field]}')
    if args.pb:
        print('c arithmetic artifact generated; check with veripb --cnf INPUT PROOF')
        return 0
    print('s UNSATISFIABLE')
    return 20


if __name__ == '__main__':
    sys.exit(main())
