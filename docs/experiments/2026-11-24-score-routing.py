"""Score the two captured routing runs. Verify retained pure UNSAT proofs after timing.

uv run THIS.py DATA_DIR DEV_RACE_TSV SAT_BENCH DRAT_TRIM RECEIPTS_OUT
"""
from collections import Counter, defaultdict
import csv
import hashlib
import json
from pathlib import Path
import statistics
import subprocess
import sys
import tarfile


root, manifest, bench, trim, output = map(Path, sys.argv[1:])
with manifest.open() as f:
    meta = {r['hash']: r for r in csv.DictReader(f, delimiter='\t')}
reference = {}
with tarfile.open(Path(__file__).with_name('2026-11-24-G3-race.tar.xz')) as g3:
    for seed in (1008, 1009):
        for line in g3.extractfile(f'gate-G3-race-s{seed}.jsonl'):
            old = json.loads(line)
            key = seed, Path(old['instance']['path']).stem
            sha = old['instance']['sha256']
            assert reference.setdefault(key, sha) == sha
assert len(meta) == 292
solved = {'sat_verified', 'unsat_unchecked', 'unsat_proof_verified'}
allowed = solved | {'timeout', 'unknown'}
all_rows = []
nets = Counter()
order_ok = True
twins_ok = True
with output.open('x') as receipts:
    for seed in (1008, 1009):
        pairs = defaultdict(dict)
        with (root / f'route-{seed}.jsonl').open() as f:
            for line in f:
                r = json.loads(line)
                h = Path(r['instance']['path']).stem
                name = r['solver']['name']
                assert r['tag'] == f'route-screen-{seed}' and r['instance']['sha256'] == reference[seed, h]
                assert r['instance']['path'] == f'/tmp/sat-bench-scr/s{seed}/{h}.cnf'
                if name in ('base', 'twin'):
                    assert r['solver']['sha256'] == 'b0ddf49250e990e00882bd1b1cf1e08924a92e9e4b3cf01b4c568f8c35d459fa'
                    assert r['solver']['command'] == '/tmp/algebra-prize/sat-solver {input}'
                assert h in meta and name not in pairs[h] and r['timeout_seconds'] == 5 and r['jobs'] == 13
                assert r['verdict'] in allowed, (seed, h, name, r['verdict'], r['error'])
                if r['verdict'] in solved:
                    assert r['claimed_status'].lower() == meta[h]['result']
                p = r['solver_stats'] or {}
                if name == 'route' and r['verdict'] in solved:
                    assert p.get('probe_answer') in (0, 1) and p['probe_route'] in (0, 1, 2)
                    if p['probe_answer'] and r['claimed_status'] == 'UNSAT':
                        assert p['probe_route'] == 1 and r['proof_path']
                        cnf, proof = map(Path, (r['instance']['path'], r['proof_path']))
                        assert hashlib.sha256(cnf.read_bytes()).hexdigest() == r['instance']['sha256']
                        cmd = [str(bench), 'check-proof', '--drat-trim', str(trim), '--timeout', '120', str(cnf), str(proof)]
                        check = subprocess.run(cmd, capture_output=True, text=True)
                        details = [json.loads(s) for s in (check.stdout + '\n' + check.stderr).splitlines() if s.startswith('{')]
                        assert check.returncode == 0 and len(details) == 1 and details[0]['verified'], (cmd, check.stderr)
                        print(json.dumps(dict(seed=seed, hash=h, input_sha256=r['instance']['sha256'],
                                              proof_sha256=hashlib.sha256(proof.read_bytes()).hexdigest(),
                                              checker=details[0])), file=receipts, flush=True)
                        r['verdict'] = 'unsat_proof_verified'
                pairs[h][name] = r
        assert set(pairs) == meta.keys()
        flips = Counter()
        family_flips = Counter()
        discord = []
        for h, d in pairs.items():
            assert set(d) == {'base', 'route', 'twin'} and len({r['instance']['sha256'] for r in d.values()}) == 1
            is_solved = {a: r['verdict'] in solved for a, r in d.items()}
            if is_solved['base'] != is_solved['twin']:
                completed = d['base'] if is_solved['base'] else d['twin']
                discord.append((h, completed['wall_seconds']))
            for arm in ('base', 'twin'):
                delta = int(is_solved['route']) - int(is_solved[arm])
                if delta:
                    actual = (d['route']['solver_stats'] or {}).get('probe_answer')
                    flips[(arm, 'gain' if delta == 1 else 'loss', actual)] += 1
                    family_flips[(arm, meta[h]['family'])] += delta
                nets[seed, arm] += delta
            all_rows.extend(d.values())
        twins_ok &= len(discord) <= 2 and all(3.0 <= wall for _, wall in discord)
        order_ok &= all(nets[seed, arm] > 0 for arm in ('base', 'twin'))
        print('order', seed, 'delta vs base/twin', nets[seed, 'base'], nets[seed, 'twin'],
              'twin discordant', discord, 'flips', sorted(flips.items(), key=str))
        print('family deltas vs base', sorted((k[1], v) for k, v in family_flips.items() if k[0] == 'base' and v))

scores = {}
for a in ('base', 'twin', 'route'):
    arm = [r for r in all_rows if r['solver']['name'] == a]
    print('arm', a, 'verdicts', dict(Counter(r['verdict'] for r in arm)))
    for status in ('sat', 'unsat', 'all'):
        group = [r for r in arm if status == 'all' or meta[Path(r['instance']['path']).stem]['result'] == status]
        score = statistics.mean(r['wall_seconds'] if r['verdict'] in solved else 10 for r in group)
        print(status, sum(r['verdict'] in solved for r in group), len(group), round(score, 5))
        if status == 'all':
            scores[a] = score
    if a == 'route':
        print('direct verified answers', dict(Counter((r['solver_stats']['probe_route'], r['verdict']) for r in arm
              if r['solver_stats'].get('probe_answer') == 1 and r['verdict'] in solved)))
        print('recorded routing seconds before exec or answer (excluding interpreter startup)',
              round(sum(r['solver_stats'].get('probe_ms') or 0 for r in arm) / 1000, 3))
pooled = {arm: nets[1008, arm] + nets[1009, arm] for arm in ('base', 'twin')}
par_ok = all(scores['route'] <= 0.97 * scores[a] for a in pooled)
print('gate', dict(twins=twins_ok, positive_on_both=order_ok, pooled_gains=pooled, par2_3pct=par_ok,
                   passed=twins_ok and order_ok and min(pooled.values()) >= 6 and par_ok))
