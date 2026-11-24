# /// script
# requires-python = ">=3.11"
# dependencies = ["z3-solver==4.16.0.0"]
# ///
"""Emit identical Lean goals for three frozen CBMC VCs, compare proofs with/without the checked width lemma."""

import argparse
import csv
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

import z3


def lean_type(term):
    if z3.is_bool(term):
        return 'Bool'
    if z3.is_bv(term):
        return f'BitVec {term.size()}'
    raise ValueError(f'unsupported sort: {term.sort()}')


def emit(assertions):
    names, params, lets = {}, [], []
    matches = 0
    def visit(n):
        nonlocal matches
        key = n.get_id()
        if key in names:
            return names[key]
        kind = n.decl().kind()
        typ = lean_type(n)
        if kind == z3.Z3_OP_UNINTERPRETED and n.num_args() == 0:
            name = f'v{len(params)}'
            params.append((name, typ))
            names[key] = name
            return name
        if kind == z3.Z3_OP_BSREM:
            a, b = n.children()
            if not (n.size() == 32 and a.decl().kind() == b.decl().kind() == z3.Z3_OP_SIGN_EXT
                    and a.arg(0).size() == b.arg(0).size() == 8):
                raise ValueError('unexpected signed remainder shape')
            rhs = f'remOp {visit(a.arg(0))} {visit(b.arg(0))}'
            matches += 1
        else:
            c = [visit(child) for child in n.children()]
            if z3.is_bv_value(n): rhs = f'BitVec.ofNat {n.size()} {n.as_long()}'
            elif z3.is_true(n): rhs = 'true'
            elif z3.is_false(n): rhs = 'false'
            elif kind == z3.Z3_OP_EQ: rhs = f'{c[0]} == {c[1]}'
            elif kind == z3.Z3_OP_NOT: rhs = f'!{c[0]}'
            elif kind == z3.Z3_OP_AND: rhs = ' && '.join(c)
            elif kind == z3.Z3_OP_OR: rhs = ' || '.join(c)
            elif kind == z3.Z3_OP_IMPLIES: rhs = f'!{c[0]} || {c[1]}'
            elif kind == z3.Z3_OP_ITE: rhs = f'bif {c[0]} then {c[1]} else {c[2]}'
            elif kind == z3.Z3_OP_SIGN_EXT: rhs = f'{c[0]}.signExtend {n.size()}'
            elif kind == z3.Z3_OP_EXTRACT:
                hi, lo = n.decl().params()
                rhs = f'{c[0]}.extractLsb\' {lo} {hi-lo+1}'
            elif kind == z3.Z3_OP_BNEG: rhs = f'-{c[0]}'
            elif kind == z3.Z3_OP_SLT: rhs = f'{c[0]}.slt {c[1]}'
            elif kind == z3.Z3_OP_SGT: rhs = f'{c[1]}.slt {c[0]}'
            elif kind == z3.Z3_OP_SGEQ: rhs = f'{c[1]}.sle {c[0]}'
            else: raise ValueError(f'unsupported source operation: {n.decl()}')
        name = f't{len(lets)}'
        lets.append(f'  let {name} : {typ} := {rhs}')
        names[key] = name
        return name
    roots = [visit(term) for term in assertions]
    args = ' '.join(f'({v} : {sort})' for v, sort in params)
    call = ' '.join(v for v, _ in params)
    goal = '\n'.join([f'def query (remOp : BitVec 8 → BitVec 8 → BitVec 32) {args} : Bool :=', *lets,
                      '  ' + ' && '.join(roots), '', f'theorem obligation {args} : query wideRem {call} = false := by'])
    return goal, matches


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('lean', type=Path)
    ap.add_argument('manifest', type=Path)
    ap.add_argument('root', type=Path)
    ap.add_argument('out', type=Path)
    args = ap.parse_args()
    lean = args.lean.resolve(strict=True)
    args.out.mkdir(parents=True, exist_ok=False)
    common = Path(__file__).resolve().parents[1] / 'docs/experiments/TypedRewrites.lean'
    prefix = 'import Std.Tactic.BVDecide\n' + common.read_text() + '''
namespace TypedGoal
set_option maxRecDepth 8000
set_option maxHeartbeats 4000000
def wideRem (x y : BitVec 8) : BitVec 32 := (x.signExtend 32).srem (y.signExtend 32)
def narrowRem (x y : BitVec 8) : BitVec 32 := (x.srem y).signExtend 32
theorem wide_eq_narrow : wideRem = narrowRem := by
  funext x y
  exact TypedStudy.signExtend_srem (by decide : 8 ≤ 32) x y
'''
    with args.manifest.open() as file:
        cases = [r for r in csv.DictReader(file, delimiter='\t') if r['split'] == 'discovery' and r['source'] == 'cbmc-svcomp14-gcd']
    if len(cases) != 3:
        raise ValueError('expected three frozen GCD inputs')
    with (args.out / 'records.jsonl').open('x') as records:
        for j, row in enumerate(cases):
            start = time.monotonic()
            raw = (args.root / row['path']).read_bytes()
            if hashlib.sha256(raw).hexdigest() != row['sha256']:
                raise ValueError('changed SMT source')
            roots = z3.parse_smt2_string(raw.decode())
            statement, matches = emit(roots)
            gen = time.monotonic() - start
            for mode in (('wide', 'narrow') if j % 2 == 0 else ('narrow', 'wide')):
                proof = ('  rw [wide_eq_narrow]\n  unfold query narrowRem\n' if mode == 'narrow' else '  unfold query wideRem\n')
                code = prefix + statement + '\n' + proof + '  bv_decide (config := {timeout := 10})\n#print axioms obligation\nend TypedGoal\n'
                name = f'Goal{j+1}{mode}'
                path = args.out / (name + '.lean')
                path.write_text(code)
                start = time.monotonic()
                proc = subprocess.run(['timeout', '--signal=KILL', '45', lean, '-j1', path.name], cwd=args.out,
                                      capture_output=True, env=os.environ | {'TMPDIR': str(args.out.resolve())})
                wall = time.monotonic() - start
                text = (proc.stdout + proc.stderr).decode(errors='replace')
                (args.out / (name + '.log')).write_text(text)
                ok = proc.returncode == 0 and 'TypedGoal.obligation' in text and 'sorryAx' not in text
                record = dict(path=row['path'], sha256=row['sha256'], lean=lean.name, mode=mode, assertions=len(roots),
                              matches=matches, statement_sha256=hashlib.sha256(statement.encode()).hexdigest(),
                              lean_file_sha256=hashlib.sha256(code.encode()).hexdigest(), generator_s=gen,
                              wall_s=wall, exit=proc.returncode, proved=ok, output=text[:4000])
                print(json.dumps(record), file=records, flush=True)
                print(name, round(wall,3), ok, text[:300], flush=True)


if __name__ == '__main__':
    main()
