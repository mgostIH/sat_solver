#!/usr/bin/env python3
"""Reproduce the preregistered, serial perfect-matching PB comparison."""

import argparse
import hashlib
import json
from pathlib import Path
import random
import re
import resource
import runpy
import subprocess
import time


HERE = Path(__file__).resolve().parent
ORIGINALS = ('116bae11', '50d081a4', 'c879ee8f', 'e8c79a0e')
RENAME_SEEDS = (6101, 6102, 6103, 6104, 6105)
COUNTERS = ('deterministic time', 'propagations', 'resolve steps', 'decisions', 'conflicts',
            'input clauses', 'input cardinalities', 'input general constraints')


def sha(path):
    with path.open('rb') as source:
        return hashlib.file_digest(source, 'sha256').hexdigest()


def measure(command, cap, log):
    cpu = resource.getrusage(resource.RUSAGE_CHILDREN)
    start = time.monotonic()
    timed_out = False
    with log.open('w') as out:
        with subprocess.Popen(command, stdout=out, stderr=subprocess.STDOUT) as proc:
            try:
                proc.wait(cap)
            except subprocess.TimeoutExpired:
                timed_out = True
                proc.terminate()
                try:
                    proc.wait(2)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
    wall = time.monotonic() - start
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    return ({'exit': proc.returncode, 'cap': cap, 'timeout': timed_out, 'wall_s': round(wall, 6),
             'user_s': round(after.ru_utime - cpu.ru_utime, 6),
             'system_s': round(after.ru_stime - cpu.ru_stime, 6)}, log.read_text())


def solve(solver, path, prefix, proof=None):
    command = [solver, '--verbosity=1']
    if proof is not None:
        command.append(f'--proof-log={proof}')
    command.append(path)
    info, text = measure(command, 20, prefix.with_suffix('.log'))
    statuses = re.findall(r'^s (.*)$', text, re.M)
    info['solver_status'] = statuses
    if info['timeout']:
        info['outcome'] = 'timeout'
    elif info['exit'] == 0 and statuses == ['UNSATISFIABLE']:
        info['outcome'] = 'unsat_unchecked'
    elif info['exit'] == 0 and statuses == ['SATISFIABLE']:
        info['outcome'] = 'sat_unchecked'
    else:
        info['outcome'] = 'solver_failure'
    info.update({k.replace(' ', '_'): int(m[1]) if (m := re.search(r'^c ' + k + r' (\d+)\b', text, re.M)) else None
                 for k in COUNTERS})
    if info['outcome'] in ('solver_failure', 'sat_unchecked'):
        info['log_tail'] = text[-1000:]
    return info


def replay_proof(cnf, base, scratch, solver, verifier, cert):
    label = base['case']
    grouped = scratch / f'{label}-grouped.opb'
    proof_input = scratch / f'{label}-proof-input.opb'
    header, nl, body = grouped.read_bytes().partition(b'\n')
    # The pinned solver's proof logger requires two extra header fields.
    # The coefficient/RHS rows and their order do not change.
    proof_input.write_bytes(header + b' #equal= 0 intsize= 32' + nl + body)
    nvars, clauses = cert['read_cnf'](cnf)
    start = time.monotonic()
    cert['check_opb'](nvars, clauses, proof_input)
    info = dict(**base, input_sha256=sha(proof_input), grouped_input_sha256=sha(grouped),
                equivalence_s=round(time.monotonic() - start, 6))
    proof = scratch / f'{label}-logged.pbp'
    replay = solve(solver, proof_input, scratch / f'{label}-replay', proof)
    print(json.dumps(dict(**info, kind='proof_replay', **replay)), flush=True)
    if replay['outcome'] == 'unsat_unchecked' and proof.is_file():
        check, output = measure([verifier, '--stats', proof_input, proof], 30, scratch / f'{label}-verify.log')
        verified = check['exit'] == 0 and not check['timeout'] and 's VERIFIED UNSATISFIABLE' in output.splitlines()
        print(json.dumps(dict(**info, kind='pb_check', proof_sha256=sha(proof),
                              proof_bytes=proof.stat().st_size, output=output, verified=verified, **check)), flush=True)


def run_case(source, seed, scratch, solver, verifier, cert, historical):
    nvars, clauses = cert['read_cnf'](source)
    label = source.stem if seed is None else f'{source.stem}-r{seed}'
    cnf = source
    if seed is not None:
        cnf = scratch / f'{label}.cnf'
        deck = list(range(1, nvars + 1))
        random.Random(seed).shuffle(deck)
        clauses = [tuple(deck[x - 1] if x > 0 else -deck[-x - 1] for x in c) for c in clauses]
        with cnf.open('w') as out:
            out.write(f'p cnf {nvars} {len(clauses)}\n')
            for c in clauses:
                out.write(' '.join(map(str, (*c, 0))) + '\n')
    clausal = scratch / f'{label}-clausal.opb'
    grouped = scratch / f'{label}-grouped.opb'
    start = time.monotonic()
    with clausal.open('w') as out:
        cert['write_clausal_opb'](nvars, clauses, out)
    features = historical['scan'](cnf)
    historical['opb'](cnf, grouped, features)
    translate_s = round(time.monotonic() - start, 6)
    start = time.monotonic()
    cert['check_opb'](nvars, clauses, clausal)
    cert['check_opb'](nvars, clauses, grouped)
    equivalence_s = round(time.monotonic() - start, 6)
    base = dict(case=label, rename_seed=seed, original=source.stem, cnf_sha256=sha(cnf))
    print(json.dumps(dict(**base, kind='translation', cliques=features['cliques'],
                          translate_s=translate_s, equivalence_s=equivalence_s)), flush=True)

    # Use a fixed rotation to avoid always running one format first on each input.
    arms = [('cnf', cnf), ('clausal', clausal), ('grouped', grouped)]
    offset = (seed if seed is not None else ORIGINALS.index(source.stem)) % len(arms)
    for arm, path in arms[offset:] + arms[:offset]:
        prefix = scratch / f'{label}-{arm}'
        result = solve(solver, path, prefix)
        print(json.dumps(dict(**base, kind='solve', arm=arm, input_sha256=sha(path), **result)), flush=True)
        if arm == 'grouped' and result['outcome'] == 'unsat_unchecked':
            replay_proof(cnf, base, scratch, solver, verifier, cert)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ('input_dir', 'scratch', 'roundingsat', 'veripb'):
        p.add_argument(name, type=Path)
    p.add_argument('--proof-only', type=Path, metavar='MATRIX_LOG',
                   help='replay logged solves and check proofs using existing matrix inputs')
    args = p.parse_args()
    if args.proof_only is None:
        args.scratch.mkdir(parents=True, exist_ok=False)
    cert = runpy.run_path(str(HERE / '2026-11-24-count-certificate.py'))
    if args.proof_only is not None:
        for line in args.proof_only.read_text().splitlines():
            if not line.startswith('{'):
                continue
            row = json.loads(line)
            if row['kind'] != 'solve' or row['arm'] != 'grouped' or row['outcome'] != 'unsat_unchecked':
                continue
            base = {k: row[k] for k in ('case', 'rename_seed', 'original', 'cnf_sha256')}
            cnf = (args.input_dir if row['rename_seed'] is None else args.scratch) / f'{row["case"]}.cnf'
            grouped = args.scratch / f'{row["case"]}-grouped.opb'
            if sha(cnf) != row['cnf_sha256'] or sha(grouped) != row['input_sha256']:
                raise ValueError(f'stale matrix inputs for {row["case"]}')
            replay_proof(cnf, base, args.scratch, args.roundingsat, args.veripb, cert)
        return
    previous = runpy.run_path(str(HERE.parent.parent / 'scripts/hard-structure.py'))
    for original in ORIGINALS:
        run_case(args.input_dir / f'{original}.cnf', None, args.scratch,
                 args.roundingsat, args.veripb, cert, previous)
    for seed in RENAME_SEEDS:
        for original in ORIGINALS[:2]:
            run_case(args.input_dir / f'{original}.cnf', seed, args.scratch,
                     args.roundingsat, args.veripb, cert, previous)


if __name__ == '__main__':
    main()
