#!/usr/bin/env -S uv run
# /// script
# requires-python = ">=3.11"
# ///
"""Run RoundingSat on a CNF/OPB translation, or PReLearn then Kissat."""
import importlib.util
import json
from hard_common import canonicalize, input_key, scratch, validate_sat
from pathlib import Path
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parent.parent
arm, name = sys.argv[1:]
source = Path(name).resolve()
start = time.monotonic()

def report(proc, cnf, text=None, code=None):
    text = proc.stdout.decode(errors='replace') if text is None else text
    code = proc.returncode if code is None else code
    if code == 10:
        if original_vars == 0 and not any(line.split()[:1] == ['v'] for line in text.splitlines()):
            text = text.rstrip('\n') + '\nv 0\n'
        try:
            validate_sat(cnf, text)
        except ValueError as error:
            print(f'c invalid SAT witness: {error}', file=sys.stderr)
            sys.exit(1)
    if code == 20:
        print('c unsat_unchecked')
    print(text, end='' if text.endswith('\n') else '\n')
    sys.exit(code)


with scratch() as tmp:
    canonical = tmp / 'input.cnf'
    original_vars, _ = canonicalize(source, canonical)
    if arm == 'crypto':
        proc = subprocess.run([str(ROOT/'tools/bin/cryptominisat5'), '--verb', '0',
                               '--autodisablegauss', '0', str(canonical)], stdout=subprocess.PIPE)
        report(proc, canonical)
    if arm == 'cadical-factor':
        proc = subprocess.run([str(ROOT/'tools/bin/cadical'), '-q', '--modelalllits=true',
                               '--factor=true', str(canonical)], stdout=subprocess.PIPE)
        report(proc, canonical)
    if arm in ('pb-cnf', 'pb-opb'):
        target = canonical
        if arm == 'pb-opb':
            target = tmp / 'input.opb'
            spec = importlib.util.spec_from_file_location('hard_structure', ROOT / 'scripts/hard-structure.py')
            module = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(module)
            data = module.scan(canonical)
            module.opb(canonical, target, data)
        proc = subprocess.run([str(ROOT/'tools/bin/roundingsat'), '--print-sol=1', '--verbosity=0', str(target)], stdout=subprocess.PIPE)
        status = None
        converted = []
        for line in proc.stdout.decode(errors='replace').splitlines():
            if line == 's SATISFIABLE':
                status = 10
            elif line == 's UNSATISFIABLE':
                status = 20
            if line.split()[:1] == ['v']:
                lits = []
                for token in line[2:].split():
                    if token.startswith('-x'):
                        lits.append('-' + token[2:])
                    elif token.startswith('x'):
                        lits.append(token[1:])
                    elif token == '0':
                        continue
                    else:
                        raise ValueError(f'unexpected model token {token}')
                converted.append('v ' + ' '.join(lits) + ' 0')
            else:
                converted.append(line)
        code = status if proc.returncode == 0 and status is not None else proc.returncode
        report(proc, canonical, '\n'.join(converted) + '\n', code)
    if arm != 'prelearn':
        raise ValueError(arm)
    try:
        p = subprocess.run([str(ROOT/'tools/bin/prelearn'), '--pre_iterations=1', str(canonical)], cwd=tmp,
                           stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=30)
    except subprocess.TimeoutExpired:
        print('c PR preprocessing timed out')
        sys.exit(1)
    learned = tmp / 'pr_clauses.cnf'
    telemetry = Path('/tmp/hard-reason')
    telemetry.mkdir(exist_ok=True)
    (telemetry / (input_key(source) + '.pr.json')).write_text(json.dumps({'input': str(source), 'seconds': time.monotonic()-start,
        'exit': p.returncode, 'log': p.stdout.decode(errors='replace'),
        'clauses': sum(1 for x in learned.open() if x.strip() and not x.startswith('c')) if learned.exists() else None}))
    if p.returncode not in (0, 10, 20) or not learned.exists():
        print('c PR preprocessing failed')
        sys.exit(1)
    # PR claims have no checked proof; they are explicitly marked unchecked.
    # Discard upstream's empty-clause artifact, which is not a valid PR addition.
    clauses = []
    with learned.open() as f:
        for line in f:
            words = line.split()
            if not words or words[0] == 'c':
                continue
            try:
                literals = [int(word) for word in words]
            except ValueError:
                sys.exit('invalid PR clause')
            if not literals or literals[-1] != 0 or 0 in literals[:-1]:
                sys.exit('invalid PR clause terminator')
            if not literals[:-1]:
                continue
            if any(abs(lit) > original_vars for lit in literals[:-1]):
                sys.exit('PR clause references an unknown variable')
            clauses.append(' '.join(map(str, literals)) + '\n')
    reduced = tmp/'combined.cnf'
    with reduced.open('w') as out:
        for line in canonical.open():
            if line.startswith('p cnf '):
                count = len(clauses)
                fields = line.split()
                out.write(f'p cnf {fields[2]} {int(fields[3])+count}\n')
            else:
                out.write(line)
        out.writelines(clauses)
    proc = subprocess.run([str(ROOT/'tools/bin/kissat'), '-q', str(reduced)], stdout=subprocess.PIPE)
    report(proc, canonical)
