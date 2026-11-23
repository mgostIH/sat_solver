#!/usr/bin/env -S uv run
# /// script
# requires-python = ">=3.11"
# ///
"""Run RoundingSat on a CNF/OPB translation, or PReLearn then Kissat."""
import importlib.util
import json
from hard_common import canonicalize, input_key, scratch
from pathlib import Path
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parent.parent
arm, name = sys.argv[1:]
source = Path(name).resolve()
start = time.monotonic()
with scratch() as tmp:
    canonical = tmp / 'input.cnf'
    canonicalize(source, canonical)
    if arm == 'crypto':
        proc = subprocess.run([str(ROOT/'tools/bin/cryptominisat5'), '--verb', '0',
                               '--autodisablegauss', '0', str(canonical)])
        sys.exit(proc.returncode)
    if arm == 'cadical-factor':
        proc = subprocess.run([str(ROOT/'tools/bin/cadical'), '-q', '--modelalllits=true',
                               '--factor=true', str(canonical)])
        sys.exit(proc.returncode)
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
        for line in proc.stdout.decode(errors='replace').splitlines():
            if line == 's SATISFIABLE':
                status = 10
            elif line == 's UNSATISFIABLE':
                status = 20
            if line.startswith('v '):
                lits = []
                for token in line[2:].split():
                    if token.startswith('-x'):
                        lits.append('-' + token[2:])
                    elif token.startswith('x'):
                        lits.append(token[1:])
                    else:
                        raise ValueError(f'unexpected model token {token}')
                print('v', *lits, '0')
            else:
                print(line)
        sys.exit(status if proc.returncode == 0 and status is not None else proc.returncode)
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
    # PR additions preserve satisfiability, but need not preserve a particular model.
    # The harness rejects a SAT model that does not satisfy the original input.
    reduced = tmp/'combined.cnf'
    with reduced.open('w') as out:
        for line in canonical.open():
            if line.startswith('p cnf '):
                count = sum(1 for x in learned.open() if x.strip() and not x.startswith('c'))
                fields = line.split()
                out.write(f'p cnf {fields[2]} {int(fields[3])+count}\n')
            else:
                out.write(line)
        with learned.open() as f:
            for line in f:
                if line.strip() and not line.startswith('c'):
                    out.write(line)
    proc = subprocess.run([str(ROOT/'tools/bin/kissat'), '-q', str(reduced)])
    sys.exit(proc.returncode)
