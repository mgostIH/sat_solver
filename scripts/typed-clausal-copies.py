#!/usr/bin/env python3
"""Apply the same seeded DIMACS variable bijection to three csplit control arms."""

import argparse
import hashlib
import io
import json
import math
from pathlib import Path
import random
import runpy


CONTROL = runpy.run_path(str(Path(__file__).with_name('typed-clausal.py')))
require = CONTROL['require']
ARMS = ('matched_pure', 'guard_off', 'guard_on')


def read(contents):
    stream = io.BytesIO(contents)
    header = next(line for line in stream if not line.startswith(b'c'))
    p, cnf, variables, count = header.split()
    require((p, cnf) == (b'p', b'cnf'), 'non-DIMACS header')
    clauses = []
    for line in stream:
        fields = tuple(map(int, line.split()))
        require(fields and fields[-1] == 0 and all(0 < abs(x) <= int(variables) for x in fields[:-1]),
                'invalid DIMACS clause')
        clauses.append(fields[:-1])
    require(len(clauses) == int(count), 'DIMACS clause count mismatch')
    return int(variables), clauses


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('frozen', type=Path, help='original csplit anchored and guarded arm directories')
    ap.add_argument('scratch', type=Path, help='new directory for transformed CNFs, proofs and logs')
    ap.add_argument('--backend', default='kissat', choices=('kissat', 'sat-solver'))
    ap.add_argument('--timeout', type=float, default=CONTROL['LIMIT_S'])
    ap.add_argument('--exact', type=Path, help='require each renamed CNF to equal a previously frozen file')
    args = ap.parse_args()
    if not math.isfinite(args.timeout) or not 0 < args.timeout <= CONTROL['LIMIT_S']:
        ap.error('invalid stage timeout')
    args.scratch.mkdir(parents=True)
    tools = CONTROL['pinned_tools'](args.backend, args.scratch / 'bin')
    paths = [args.frozen / name / 'input.cnf' for name in ARMS]
    expected = ('0a713e1b99258514438562763826c70cbf164da7ef26e9e3bc2903de493b10d5',
                'b87803df3b05eeff31f5c5823cf15be7fc918b12febdcd7d3680739ca3ff3619',
                '4758e2d7192922a481c99fb2980f2c24a4dc1656c67ebb3f5291f937ac01cc85')
    snapshots = []
    for path in paths:
        with CONTROL['CHECKER']['regular_file'](path) as stream:
            snapshots.append(stream.read())
    require(tuple(hashlib.sha256(data).hexdigest() for data in snapshots) == expected, 'matched source CNF hash mismatch')
    (base_vars, base), (all_vars, off), (on_vars, on) = map(read, snapshots)
    require(off and on and off[:len(base)] == base and off[:-1] == on[:-1] and all_vars == on_vars,
            'mismatched anchored base or guarded clauses')
    require(len(on[-1]) == 1 and base_vars < on[-1][0] <= all_vars and off[-1] == (-on[-1][0],),
            'guarded pair does not differ by its fresh selector unit')
    failures = 0
    for seed in range(2411, 2416):
        rng = random.Random(seed)
        # Separate ranges preserve dense numbering in the pure arm. Rename only;
        # the clause order and polarity stay fixed, preserving the matched design.
        base_perm = rng.sample(range(1, base_vars + 1), base_vars)
        more_perm = rng.sample(range(base_vars + 1, all_vars + 1), all_vars - base_vars)
        perm = [0, *base_perm, *more_perm]

        def rename(clauses):
            return [tuple(perm[x] if x > 0 else -perm[-x] for x in clause) for clause in clauses]

        common = rename(off[:-1])
        unit = perm[on[-1][0]]
        for name, count, parts in zip(ARMS, (base_vars, all_vars, all_vars),
                                      ((common[:len(base)],), (common, [(-unit,)]), (common, [(unit,)])),
                                      strict=True):
            dst = args.scratch / str(seed) / name
            dst.mkdir(parents=True)
            target = dst / 'input.cnf'
            out = {'case': '000046', 'seed': seed, 'arm': name, 'seconds': {}}
            try:
                CONTROL['phase'](out, 'write', lambda: CONTROL['write_dimacs'](target, count, *parts))
                frozen = None if args.exact is None else args.exact / str(seed) / name / 'input.cnf'
                CONTROL['solver'](tools, target, count, out, None, backend=args.backend, timeout=args.timeout, frozen=frozen)
            except (ValueError, TimeoutError) as error:
                out['error'] = str(error)
            failures += not out.get('evidence_complete')
            CONTROL['totals'](out, {}, ())
            print(json.dumps(out, sort_keys=True), flush=True)
    return int(failures > 0)


if __name__ == '__main__':
    raise SystemExit(main())
