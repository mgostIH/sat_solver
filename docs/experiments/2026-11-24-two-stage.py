"""Replay G3 wall rows; single worker, fresh second stage, no solver invocations."""
import csv
import hashlib
import json
from pathlib import Path
import sys

manifest = {r['hash']: r for r in csv.DictReader(open(sys.argv[1]), delimiter='\t')}
cells = []
for name in sys.argv[2:]:
    block = {}
    with open(name) as rows:
        for line in rows:
            r = json.loads(line)
            arm = r['solver']['name']
            if arm not in ('base', 'fpc-sweep'):
                continue
            h = Path(r['instance']['path']).stem
            assert r['timeout_seconds'] == 20 and (arm,h) not in block
            assert r['verdict'] in ('sat_verified','unsat_unchecked','timeout','unknown')
            block[arm,h] = (r['instance']['sha256'],r['wall_seconds'] if r['verdict'] in ('sat_verified','unsat_unchecked') else float('inf'))
    assert len(block) == 2*len(manifest)
    for h,meta in manifest.items():
        (sa,a),(sb,b) = block['base',h],block['fpc-sweep',h]
        assert sa == sb
        fold = int.from_bytes(hashlib.sha256(meta['family'].encode()).digest(),'big') % 5
        cells.append((fold,meta['result'].upper(),a,b))

def price(rows, reverse, budget):
    cost = 0.; solved = 0
    for _,_,a,b in rows:
        if reverse: a,b = b,a
        if a <= budget: cost += a
        elif b <= 20 - budget: cost += budget + b
        else: cost += 40; continue
        solved += 1
    return cost,solved

def select(rows):
    return min(((cost,-solved,t,rev) for rev in (False,True) for j in range(101)
                for t in [j/10] for cost,solved in [price(rows,rev,t)]))

summary = []
for fold in range(5):
    train = [r for r in cells if r[0] != fold]; test = [r for r in cells if r[0] == fold]
    _,_,t,rev = select(train)
    for status in ('SAT','UNSAT','all'):
        subset = [r for r in test if status=='all' or r[1]==status]
        row = dict(fold=fold,status=status,n=len(subset),first='fpc-sweep' if rev else 'base',t=t)
        for label,(order,budget) in [('cv',(rev,t)),('base',(True,0)),('both',(False,0))]:
            cost,n = price(subset,order,budget); row[label+'_cost']=cost; row[label+'_solved']=n
        summary.append(row);print(json.dumps(row,separators=(',',':')))
_,_,t,rev=select(cells)
print(json.dumps(dict(full_fit_first='fpc-sweep' if rev else 'base',t=t)))
