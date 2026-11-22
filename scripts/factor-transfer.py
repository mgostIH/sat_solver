#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# ///
"""Run the SBVA transfer experiment; all generated data stays under /tmp/factor."""
import collections
import concurrent.futures as futures
import csv
import json
import lzma
import os
from pathlib import Path
import random
import re
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
TMP = Path('/tmp/factor/experiment')
TMP.mkdir(parents=True, exist_ok=True)
OURS = '/tmp/ab-bins/main-ede338a'
SBVA = str(ROOT / 'tools/bin/sbva')
CADICAL = str(ROOT / 'tools/bin/cadical')
KISSAT = str(ROOT / 'tools/bin/kissat')


def invoke(cmd, timeout, stdout, stderr):
    start = time.monotonic()
    try:
        with open(stdout, 'w') as out, open(stderr, 'w') as err:
            p = subprocess.run(cmd, stdout=out, stderr=err, timeout=max(0.01, timeout))
        return p.returncode, time.monotonic() - start
    except subprocess.TimeoutExpired:
        return None, time.monotonic() - start


def counts(path):
    v = c = lit = 0
    with open(path) as f:
        for line in f:
            if line.startswith('p '):
                v = int(line.split()[2])
            elif line and line[0] not in 'cp%':
                nums = line.split()
                c += nums.count('0')
                lit += len(nums) - nums.count('0')
    return [v, c, lit]


def check_model(cnf, output, rename_vars=0):
    model = {}
    with open(output) as f:
        for line in f:
            if line.startswith('v '):
                for s in line.split()[1:]:
                    x = int(s)
                    if x:
                        if abs(x) in model and model[abs(x)] != (x > 0):
                            return False
                        model[abs(x)] = x > 0
    if rename_vars:
        perm = list(range(1, rename_vars + 1))
        random.Random(20261122).shuffle(perm)
        model = {i: model[p] for i, p in enumerate(perm, 1) if p in model}
    satisfied = False
    with open(cnf) as f:
        for line in f:
            if not line.strip() or line[0] in 'cp%':
                continue
            for s in line.split():
                x = int(s)
                if x == 0:
                    if not satisfied:
                        return False
                    satisfied = False
                elif model.get(abs(x)) == (x > 0):
                    satisfied = True
    return True


def prepare(item):
    h, cohort, family, result, source = item
    d = TMP / (cohort + '-' + h)
    d.mkdir(exist_ok=True)
    original = d / 'original.cnf'
    if cohort == 'rename':
        parent = TMP / ('lost-' + h) / 'original.cnf'
        # The benchmark DIMACS files use one clause per line; explicitly rebuild
        # clauses from tokens so line wrapping cannot alter the permutation.
        cs, clause, n = [], [], 0
        with open(parent) as f:
            for line in f:
                if line.startswith('p '): n = int(line.split()[2])
                elif line and line[0] not in 'cp%':
                    for t in line.split():
                        x = int(t)
                        if x: clause.append(x)
                        else: cs.append(clause); clause = []
        rng = random.Random(20261122)
        perm = list(range(n + 1)); tail = perm[1:]; rng.shuffle(tail); perm[1:] = tail
        rng.shuffle(cs)
        with open(original, 'w') as f:
            f.write(f'p cnf {n} {len(cs)}\n')
            for cl in cs:
                f.write(' '.join(str(perm[abs(x)] if x > 0 else -perm[abs(x)]) for x in cl) + ' 0\n')
    else:
        with lzma.open(source, 'rb') as inp, open(original, 'wb') as out:
            import shutil
            shutil.copyfileobj(inp, out)
    before = counts(original)
    code, elapsed = invoke([SBVA, '-i', str(original), '-o', str(d/'sbva.cnf'), '-t', '10'], 20, d/'prep.log', d/'prep.err')
    after = counts(d/'sbva.cnf') if code == 0 and (d/'sbva.cnf').exists() else None
    record = dict(hash=h, cohort=cohort, family=family, expected=result, before=before, after=after, prep_code=code, prep_seconds=elapsed)
    (d/'prep.json').write_text(json.dumps(record))
    return record


def solve(job):
    r, arm = job
    d = TMP / (r['cohort'] + '-' + r['hash'])
    pre = arm.endswith('-sbva')
    if pre and r['after'] is None: return dict(**r, arm=arm, status='PREP_FAILED')
    cnf = d / ('sbva.cnf' if pre else 'original.cnf')
    budget = 60 - (r['prep_seconds'] if pre else 0)
    if budget <= 0: return dict(**r, arm=arm, status='TIMEOUT')
    cmds = {'ours-original': [OURS, '-q', '--seed', '0'], 'ours-sbva': [OURS, '-q', '--seed', '0'],
            'cadical-original': [CADICAL], 'cadical-sbva': [CADICAL],
            'cadical-nofactor': [CADICAL, '--factor=false'], 'kissat-original': [KISSAT]}
    out, err = d/(arm+'.out'), d/(arm+'.err')
    code, elapsed = invoke(cmds[arm] + [str(cnf)], budget, out, err)
    text = out.read_text(errors='replace')
    m = re.search(r'^s (UNSATISFIABLE|SATISFIABLE)', text, re.M)
    status = {'SATISFIABLE': 'SAT', 'UNSATISFIABLE': 'UNSAT'}.get(m.group(1), 'ERROR') if m else ('TIMEOUT' if code is None else 'ERROR')
    source = TMP / ('lost-' + r['hash']) / 'original.cnf' if r['cohort'] == 'rename' else d/'original.cnf'
    valid = check_model(source, out, r['before'][0] if r['cohort'] == 'rename' else 0) if status == 'SAT' else None
    ticks = re.search(r'^c work-ticks (\d+)', text, re.M)
    return dict(**r, arm=arm, code=code, seconds=elapsed + (r['prep_seconds'] if pre else 0), status=status, model_valid=valid, ticks=int(ticks.group(1)) if ticks else None)


def main():
    rows = list(csv.DictReader(open(ROOT/'benchmarks/sets/dev-race.tsv'), delimiter='\t'))
    byhash = {x['hash']: x for x in rows}
    lost = {p.name.split('.')[0]: p for p in Path('/tmp/lost81').glob('*.cnf.xz')}
    print('lost', len(lost), flush=True)
    times = {}
    with open(ROOT/'runs/progress-dev-race.jsonl') as f:
        for line in f:
            r = json.loads(line)
            h = Path(r['instance']['path']).name.split('.')[0]
            if r['solver']['name'] == 'now' and r['verdict'] in ('sat_verified', 'unsat_unchecked') and r['wall_seconds'] <= 20:
                times[h] = r['wall_seconds']
    fams = collections.defaultdict(list)
    for row in rows:
        h = row['hash']
        if h in times and h not in lost: fams[row['family']].append(h)
    for f in fams: fams[f].sort()
    selected = []
    while len(selected) < 40:
        added = False
        for family in sorted(fams):
            if fams[family] and len(selected) < 40:
                selected.append(fams[family].pop(0)); added = True
        if not added: raise RuntimeError('not enough controls')
    items = [(h, 'lost', byhash[h]['family'], byhash[h]['result'].upper(), str(p)) for h,p in sorted(lost.items())]
    items += [(h, 'control', byhash[h]['family'], byhash[h]['result'].upper(), str(ROOT/'benchmarks/gbd/dev-race'/f'{h}.cnf.xz')) for h in selected]
    (TMP/'cohorts.json').write_text(json.dumps(items, indent=2))
    with futures.ThreadPoolExecutor(max_workers=10) as pool:
        prepared = list(pool.map(prepare, items))
        renames = []
        seen = set()
        for item in items:
            if item[1] == 'lost' and item[2] not in seen and len(renames) < 5:
                renames.append((item[0], 'rename', item[2], item[3], item[4])); seen.add(item[2])
        prepared += list(pool.map(prepare, renames))
        arms = ['ours-original', 'ours-sbva', 'cadical-original', 'cadical-sbva', 'cadical-nofactor', 'kissat-original']
        with open(TMP/'results.jsonl', 'w') as f:
            for result in pool.map(solve, [(r, arm) for r in prepared for arm in arms]):
                f.write(json.dumps(result)+'\n'); f.flush()
                print(result['cohort'], result['hash'], result['arm'], result['status'], flush=True)

def statistics(r):
    d = TMP / (r['cohort'] + '-' + r['hash'])
    result = dict(hash=r['hash'], cohort=r['cohort'])
    for arm in ('ours-original', 'ours-sbva'):
        cnf = d / ('sbva.cnf' if arm.endswith('-sbva') else 'original.cnf')
        out = d / (arm + '.stats')
        code, elapsed = invoke([OURS, '--seed', '0', str(cnf)], 60, out, d/(arm+'.stats.err'))
        text = out.read_text(errors='replace')
        c = re.search(r'^c conflicts\s+(\d+)', text, re.M)
        t = re.search(r'^c work-ticks (\d+)', text, re.M)
        result[arm] = dict(code=code, seconds=elapsed, conflicts=int(c.group(1)) if c else None, ticks=int(t.group(1)) if t else None)
    return result


def proof(r):
    d = TMP / (r['cohort'] + '-' + r['hash'])
    reduced, pp, sp = d/'proof.cnf', d/'prep.drat', d/'solve.drat'
    record = dict(hash=r['hash'], cohort=r['cohort'])
    try:
        code, elapsed = invoke([SBVA, '-i', str(d/'original.cnf'), '-o', str(reduced), '-p', str(pp), '-t', '10'], 20, d/'proof-prep.out', d/'proof-prep.err')
        record.update(prep_code=code, prep_seconds=elapsed)
        if code != 0: return record
        code, elapsed = invoke([OURS, '-q', '--seed', '0', '--proof-format', 'text', str(reduced), str(sp)], 60, d/'proof-solve.out', d/'proof-solve.err')
        record.update(solve_code=code, solve_seconds=elapsed)
        if code != 20: return record
        with open(pp, 'ab') as out, open(sp, 'rb') as inp:
            import shutil
            shutil.copyfileobj(inp, out)
        code, elapsed = invoke([str(ROOT/'tools/bin/drat-trim'), str(d/'original.cnf'), str(pp), '-t', '3000'], 3100, d/'proof-check.out', d/'proof-check.err')
        text = (d/'proof-check.out').read_text(errors='replace')
        record.update(check_code=code, check_seconds=elapsed, verified=bool(re.search(r'^s VERIFIED\s*$', text, re.M)), checker_status=re.findall(r'^s .*', text, re.M))
        return record
    finally:
        for path in (reduced, pp, sp):
            path.unlink(missing_ok=True)


def validate(r):
    d = TMP / (r['cohort'] + '-' + r['hash'])
    source = TMP / ('lost-' + r['hash']) / 'original.cnf' if r['cohort'] == 'rename' else d/'original.cnf'
    witness = d/(r['arm']+'.out')
    n = r['before'][0]
    rename = r['cohort'] == 'rename'
    if check_model(source, witness, n if rename else 0):
        return dict(hash=r['hash'], cohort=r['cohort'], arm=r['arm'], valid=True, completion=False)
    # Some CaDiCaL configurations print partial witnesses (extension
    # variables are omitted). Complete the projected assignment against the
    # original, and validate the resulting full witness and all fixed units.
    model = {}
    with open(witness) as f:
        for line in f:
            if line.startswith('v '):
                for word in line.split()[1:]:
                    x = int(word)
                    if x: model[abs(x)] = x > 0
    if rename:
        perm = list(range(1, n + 1))
        random.Random(20261122).shuffle(perm)
        model = {i: model[p] for i, p in enumerate(perm, 1) if p in model}
    model = {v: b for v, b in model.items() if v <= n}
    augmented = d/(r['arm']+'.completion.cnf')
    complete = d/(r['arm']+'.completion.out')
    with open(source) as inp, open(augmented, 'w') as out:
        for line in inp:
            if line.startswith('p '):
                fields = line.split()
                out.write(f'p cnf {fields[2]} {int(fields[3]) + len(model)}\n')
            else:
                out.write(line)
        for v, value in model.items():
            out.write(f'{v if value else -v} 0\n')
    code, elapsed = invoke([CADICAL, '--modelalllits=true', str(augmented)], 60, complete, d/(r['arm']+'.completion.err'))
    valid = code == 10 and check_model(augmented, complete)
    augmented.unlink(missing_ok=True)
    return dict(hash=r['hash'], cohort=r['cohort'], arm=r['arm'], valid=valid, completion=True, completion_code=code, completion_seconds=elapsed)


def postprocess():
    records = [json.loads(x) for x in open(TMP/'results.jsonl')]
    with futures.ThreadPoolExecutor(max_workers=10) as pool, open(TMP/'validation.jsonl', 'w') as out:
        for result in pool.map(validate, (r for r in records if r['status'] == 'SAT')):
            out.write(json.dumps(result)+'\n'); out.flush()
    groups = collections.defaultdict(dict)
    for r in records: groups[(r['cohort'], r['hash'])][r['arm']] = r
    both = [g['ours-sbva'] for g in groups.values() if 'ours-original' in g and 'ours-sbva' in g and g['ours-original']['status'] in ('SAT', 'UNSAT') and g['ours-sbva']['status'] == g['ours-original']['status']]
    unsat = sorted((g['ours-sbva'] for g in groups.values() if 'ours-sbva' in g and g['ours-sbva']['status'] == 'UNSAT'), key=lambda r: r['seconds'])
    with futures.ThreadPoolExecutor(max_workers=10) as pool, open(TMP/'statistics.jsonl', 'w') as out:
        for r in pool.map(statistics, both):
            out.write(json.dumps(r)+'\n'); out.flush()
    # Reuse explicit earlier proof replays, then check the easiest remaining
    # candidates if fewer than ten distinct composed proofs were verified.
    cached = []
    for name in ('early-proofs.jsonl', 'additional-proofs.jsonl'):
        if (TMP/name).exists():
            cached.extend(json.loads(x) for x in open(TMP/name))
    seen = {(r['cohort'], r['hash']) for r in cached}
    with open(TMP/'proofs.jsonl', 'w') as out:
        for r in cached:
            out.write(json.dumps(r)+'\n')
        if sum(bool(r.get('verified')) for r in cached) < 10:
            with futures.ThreadPoolExecutor(max_workers=4) as pool:
                for r in pool.map(proof, [r for r in unsat if (r['cohort'], r['hash']) not in seen][:20]):
                    out.write(json.dumps(r)+'\n'); out.flush()


def report():
    import statistics as stats
    records = [json.loads(x) for x in open(TMP/'results.jsonl')]
    arms = ['ours-original', 'ours-sbva', 'cadical-original', 'cadical-sbva', 'cadical-nofactor', 'kissat-original']
    solved = ('SAT', 'UNSAT')
    groups = collections.defaultdict(dict)
    for r in records:
        groups[(r['cohort'], r['hash'])][r['arm']] = r
    print('| cohort | N | ' + ' | '.join(arms) + ' |')
    print('|---|---:|' + '---:|' * len(arms))
    for cohort in ('lost', 'control', 'rename'):
        gs = [g for (c, _), g in groups.items() if c == cohort]
        print('|', cohort, '|', len(gs), '|', ' | '.join(str(sum(g.get(a, {}).get('status') in solved for g in gs)) for a in arms), '|')
    for cohort in ('lost', 'control', 'rename'):
        print('\n|', cohort, 'family | N | ' + ' | '.join(arms) + ' |')
        print('|---|---:|' + '---:|' * len(arms))
        families = sorted({g['ours-original']['family'] for (c, _), g in groups.items() if c == cohort})
        for family in families:
            gs = [g for (c, _), g in groups.items() if c == cohort and g['ours-original']['family'] == family]
            entries = []
            for a in arms:
                counts_ = collections.Counter(g.get(a, {}).get('status') for g in gs)
                entries.append(f"{counts_['SAT']}/{counts_['UNSAT']}")
            print('|', family, '|', len(gs), '|', ' | '.join(entries), '|')
    for cohort in ('lost', 'control', 'rename'):
        gs = [g for (c, _), g in groups.items() if c == cohort]
        prep = [g['ours-original']['prep_seconds'] for g in gs]
        pairs = [(g['ours-original'], g['ours-sbva']) for g in gs if g.get('ours-original', {}).get('status') in solved and g.get('ours-sbva', {}).get('status') in solved]
        wins = [g['ours-original']['hash'] for g in gs if g.get('ours-original', {}).get('status') not in solved and g.get('ours-sbva', {}).get('status') in solved]
        losses = [g['ours-original']['hash'] for g in gs if g.get('ours-original', {}).get('status') in solved and g.get('ours-sbva', {}).get('status') not in solved]
        transformations = [g['ours-original'] for g in gs if g['ours-original']['after']]
        print('\n', cohort, 'median preprocessing seconds:', stats.median(prep), 'successful:', len(transformations), 'wins:', wins, 'losses:', losses)
        for i, name in enumerate(('variables', 'clauses', 'literals')):
            print(name, 'median before/after:', stats.median(r['before'][i] for r in transformations), stats.median(r['after'][i] for r in transformations), 'sum before/after:', sum(r['before'][i] for r in transformations), sum(r['after'][i] for r in transformations))
        ratios = [b['ticks']/a['ticks'] for a, b in pairs if a.get('ticks') and b.get('ticks')]
        print('both solved:', len(pairs), 'tick ratio median:', stats.median(ratios) if ratios else None)
    for filename in ('validation.jsonl', 'proofs.jsonl'):
        p = TMP/filename
        if p.exists():
            data = [json.loads(x) for x in open(p)]
            print(filename, len(data), collections.Counter(str(x.get('valid', x.get('verified'))) for x in data))
    p = TMP/'statistics.jsonl'
    if p.exists():
        data = [json.loads(x) for x in open(p)]
        for cohort in ('lost', 'control', 'rename'):
            ratios = [x['ours-sbva']['conflicts']/x['ours-original']['conflicts'] for x in data if x['cohort'] == cohort and x['ours-original']['conflicts'] and x['ours-sbva']['conflicts'] is not None]
            print(cohort, 'conflict replay ratios n/median:', len(ratios), stats.median(ratios) if ratios else None)
        print('\n| cohort | hash | ticks original | ticks SBVA | conflicts original | conflicts SBVA |')
        print('|---|---|---:|---:|---:|---:|')
        for x in data:
            g = groups[(x['cohort'], x['hash'])]
            print('|', x['cohort'], '|', x['hash'], '|', g['ours-original'].get('ticks'), '|', g['ours-sbva'].get('ticks'), '|', x['ours-original']['conflicts'], '|', x['ours-sbva']['conflicts'], '|')


if __name__ == '__main__':
    import sys
    {'--post': postprocess, '--report': report}.get(sys.argv[1] if len(sys.argv) > 1 else '', main)()
