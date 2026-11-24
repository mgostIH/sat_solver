#!/usr/bin/env python3
"""Compare eager CNF with the same eager base plus source-implied ranges."""

import argparse
import csv
import hashlib
import json
import math
from pathlib import Path
import re
import resource
import runpy
import signal
import subprocess
import sys
import time

import z3


CHECKER = runpy.run_path(str(Path(__file__).with_name('typed-check.py')))
require = CHECKER['require']
sha256 = CHECKER['file_sha256']
parse_source = CHECKER['parse_source']
project_reads = CHECKER['project_array_reads']
nodes = CHECKER['nodes']
LIMIT_S = 60
OUTPUT_CAP = 128 * 1024 * 1024
HOST_SHA256 = 'b0ddf49250e990e00882bd1b1cf1e08924a92e9e4b3cf01b4c568f8c35d459fa'
SUPERVISOR = Path(__file__).with_name('typed-check-supervise.py').resolve()
COMMON = ('parse_source', 'project_reads', 'isolate_goal')
MATCHED_BASE = (*COMMON, 'derive_source_ranges', 'pack_shared_bits', 'compile_matched_base', 'extract_matched_base')
MATCHED_EXTRAS = ('compile_matched_extras', 'extract_range_clauses')
PURE = (*COMMON, 'compile_pure', 'extract_pure_clauses')
CASES = {'000046': 'csplit', '000331': 'factor', '004941': 'factor'}


def ranges(formula, bindings):
    """Match the native criterion: unconditional, equal-valued, contiguous BV cells."""
    cells, conflicting = {}, set()
    for term in formula:
        if not z3.is_eq(term):
            continue
        a, b = term.children()
        if not z3.is_select(a):
            a, b = b, a
        if not (z3.is_select(a) and z3.is_bv_value(b)):
            continue
        array, index = a.children()
        if not (z3.is_const(array) and array.decl().kind() == z3.Z3_OP_UNINTERPRETED
                and z3.is_bv_value(index) and index.size() <= 64):
            continue
        key, address = array.get_id(), index.as_long()
        pins = cells.setdefault(key, {})
        value = pins.setdefault(address, b)
        if not value.eq(b):
            conflicting.add(key)

    by_array = {}
    for key, pins in cells.items():
        if key in conflicting or len(pins) < 8:
            continue
        spans = []
        lo, hi, value = None, None, None
        for address, byte in sorted(pins.items()):
            if hi is not None and address == hi + 1 and value.eq(byte):
                hi = address
                continue
            if lo is not None and hi - lo >= 7:
                spans.append((lo, hi, value))
            lo, hi, value = address, address, byte
        if hi - lo >= 7:
            spans.append((lo, hi, value))
        if spans:
            if len(spans) > 8:
                spans = sorted(spans, key=lambda s: (s[0] - s[1], s[0]))[:8]
            by_array[key] = spans

    lemmas, used_reads, seen = [], 0, set()
    for read, read_value in bindings:
        if read_value.get_id() in seen:
            continue
        seen.add(read_value.get_id())
        array, index = read.children()
        spans = by_array.get(array.get_id())
        if spans is None or z3.is_bv_value(index):
            continue
        used_reads += 1
        index = z3.substitute(index, bindings)
        for lo, hi, value in spans:
            inside = z3.And(z3.ULE(z3.BitVecVal(lo, index.size()), index),
                            z3.ULE(index, z3.BitVecVal(hi, index.size())))
            lemmas.append(z3.Implies(inside, read_value == value))
            if len(lemmas) == 4096:
                break
        if len(lemmas) == 4096:
            break
    return lemmas, used_reads, sum(map(len, by_array.values()))


def precise(goal, *tactics):
    ctx = goal.ctx
    tactic = z3.TryFor(z3.Then(*tactics, ctx=ctx) if len(tactics) > 1 else z3.Tactic(tactics[0], ctx=ctx),
                       LIMIT_S * 1000)
    result = tactic(goal)
    require(len(result) == 1 and result[0].precision() == z3.Z3_GOAL_PRECISE,
            'expected one precise goal')
    return result[0]


def goal(assertions, ctx):
    result = z3.Goal(ctx=ctx)
    result.add(*assertions)
    return result


def isolate(projected):
    # Match typed-check.py's tactic-safe alpha-renaming and fresh Z3 context.
    constants = [term for term in nodes([projected])
                 if z3.is_const(term) and term.decl().kind() == z3.Z3_OP_UNINTERPRETED]
    renaming = [(term, z3.Const(f'typed_evidence_atom_{i}', term.sort())) for i, term in enumerate(constants)]
    return z3.substitute(projected, renaming).translate(z3.Context()), renaming


class Dimacs:
    """First-occurrence numbering with the same clause order/bytes as typed-check.py."""

    def __init__(self):
        self.ids = {}
        self.atoms = []

    def clauses(self, subgoal):
        # A live Goal owns all ASTs. Interned pointer identity is stable while that
        # Goal lives, so no per-occurrence ExprRef or C-level refcount is necessary.
        ctx = subgoal.ctx.ref()
        get_arg = z3.Z3_get_app_arg
        arity = z3.Z3_get_app_num_args
        ids, atoms = self.ids, self.atoms
        kinds, signed = {}, {}

        def kind(app):
            addr = app.value
            if addr not in kinds:
                require(z3.Z3_get_ast_kind(ctx, app) == z3.Z3_APP_AST, 'expected propositional application')
                kinds[addr] = z3.Z3_get_decl_kind(ctx, z3.Z3_get_app_decl(ctx, app))
            return kinds[addr]

        def literal(term):
            addr = term.value
            if addr in signed:
                return signed[addr]
            neg = kind(term) == z3.Z3_OP_NOT
            atom = get_arg(ctx, term, 0) if neg else term
            key = atom.value
            number = ids.get(key)
            if number is None:
                require(kind(atom) == z3.Z3_OP_UNINTERPRETED and arity(ctx, atom) == 0
                        and z3.Z3_get_sort_kind(ctx, z3.Z3_get_sort(ctx, atom)) == z3.Z3_BOOL_SORT,
                        'lowering left a non-propositional literal')
                number = ids[key] = len(ids) + 1
                atoms.append(atom)
            signed[addr] = -number if neg else number
            return signed[addr]

        for i in range(len(subgoal)):
            clause = z3.Z3_goal_formula(ctx, subgoal.goal, i)
            op = kind(clause)
            if op == z3.Z3_OP_TRUE:
                continue
            if op == z3.Z3_OP_FALSE:
                yield ()
            elif op == z3.Z3_OP_OR:
                yield tuple(literal(get_arg(ctx, clause, j)) for j in range(arity(ctx, clause)))
            else:
                yield (literal(clause),)


def write_dimacs(path, variables, *parts):
    count = sum(map(len, parts))
    header = f'p cnf {variables} {count}\n'
    with path.open('w', encoding='ascii') as out:
        out.write('c' + ' ' * (64 - len(header) - 2) + '\n' + header)
        for part in parts:
            out.writelines(' '.join(map(str, (*clause, 0))) + '\n' for clause in part)
    return count


def phase(result, key, call):
    started = time.perf_counter()
    try:
        return call()
    finally:
        result['seconds'][key] = time.perf_counter() - started


def process(args, cwd, timeout, *, cap_files=False):
    # Set the ignored signal after the Python watchdog's subprocess exec,
    # so a full proof file causes EFBIG rather than SIGXFSZ.
    child = (['/usr/bin/env', '--ignore-signal=XFSZ', '--', '/usr/bin/prlimit',
              f'--fsize={OUTPUT_CAP}:{OUTPUT_CAP}', '--', *args] if cap_files else args)
    command = [sys.executable, SUPERVISOR, '--timeout', str(timeout),
               '--max-output-bytes', str(OUTPUT_CAP), '--', *child]
    with (cwd / (args[0].name + '.stdout')).open('wb') as out, (cwd / (args[0].name + '.stderr')).open('wb') as err:
        def no_core():
            resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
        return subprocess.run(command, stdout=out, stderr=err, preexec_fn=no_core).returncode


def limited(seconds, call):
    def expired(signum, frame):
        raise TimeoutError(f'{seconds}s stage limit')
    old = signal.signal(signal.SIGALRM, expired)
    signal.setitimer(signal.ITIMER_REAL, seconds)
    try:
        return call()
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        signal.signal(signal.SIGALRM, old)


def sat_assignment(lines, cnf, variables):
    vals = {}
    for line in lines:
        if line.startswith('v '):
            for lit in map(int, line[2:].split()):
                if lit == 0:
                    continue
                key = abs(lit)
                require(1 <= key <= variables and key not in vals, 'invalid or duplicate model literal')
                vals[key] = lit > 0
    require(len(vals) == variables, 'incomplete CNF model')
    with cnf.open(encoding='ascii') as stream:
        for row in stream:
            if row.startswith(('c', 'p')):
                continue
            items = tuple(map(int, row.split()))
            require(items and items[-1] == 0 and all(items[:-1]), 'invalid emitted clause')
            require(any(vals[abs(item)] == (item > 0) for item in items[:-1]), 'CNF clause false in model')
    return vals


def check_source(formula, declarations, bindings, model, renaming, packed=None, *, timeout):
    def decode(term, name):
        isolated = name.translate(model.ctx)
        encoded = isolated if packed is None else packed.get(isolated.get_id(), isolated)
        return model.eval(encoded, model_completion=True).translate(term.ctx)

    values = {term.get_id(): decode(term, name) for term, name in renaming}

    def value(term):
        assigned = values.get(term.get_id())
        if assigned is not None:
            return assigned
        return z3.BoolVal(False) if z3.is_bool(term) else z3.BitVecVal(0, term.size())

    scalars = [(term, value(term)) for term in declarations.values() if not z3.is_array(term)]
    read_values = [(projected, value(projected)) for _, projected in bindings]
    cells = {}
    scalar_and_read_values = scalars + read_values
    for (read, _), (_, byte) in zip(bindings, read_values, strict=True):
        array, index = read.children()
        if not z3.is_bv_value(index):
            index = z3.simplify(z3.substitute(z3.substitute(index, bindings), scalar_and_read_values))
        require(z3.is_bv_value(index) and z3.is_bv_value(byte), 'non-ground projected read')
        group = cells.setdefault(array.get_id(), {})
        require(group.setdefault(index.as_long(), byte).eq(byte), 'CNF model violates read functionality')
    arrays = []
    for array in declarations.values():
        if not z3.is_array(array):
            continue
        sort = array.sort()
        val = z3.K(sort.domain(), z3.BitVecVal(0, sort.range().size()))
        for address, byte in sorted(cells.get(array.get_id(), {}).items()):
            val = z3.Store(val, z3.BitVecVal(address, sort.domain().size()), byte)
        arrays.append((array, val))
    CHECKER['evaluate'](formula, scalars + arrays, max(1, math.floor(timeout) - 1))


def solver(tools, cnf, variables, arm, checks, *, backend='kissat', timeout=LIMIT_S, frozen=None):
    output = cnf.parent
    proof = output / 'proof.drat'
    arm.update(backend=backend, evidence_complete=False)

    def bind_input():
        digest = sha256(cnf)
        if frozen is not None:
            require(digest == sha256(frozen), 'frozen CNF SHA-256 mismatch')
        arm['cnf_sha256'] = digest

    phase(arm, 'input_hash', bind_input)
    args = [tools[backend], '-q', cnf, proof] if backend == 'kissat' else [tools[backend], cnf, proof]
    rc = phase(arm, 'solve', lambda: process(args, output, timeout, cap_files=True))
    arm['returncode'] = rc

    def decode_result():
        raw = (output / (backend + '.stdout')).read_bytes()
        arm['stdout_sha256'] = hashlib.sha256(raw).hexdigest()
        lines = raw.decode('ascii').splitlines()
        if backend == 'sat-solver':
            wanted = {'conflicts', 'decisions', 'propagations', 'work-ticks'}
            arm['counters'] = {fields[1]: int(fields[2]) for line in lines
                               if len(fields := line.split()) == 3 and fields[0] == 'c' and fields[1] in wanted}
        if proof.is_file():
            arm['proof_bytes'] = proof.stat().st_size
        return lines, [s for s in lines if s.startswith('s ')]

    if rc == 126:
        arm['status'] = 'solver_output_limit'
        return
    lines, statuses = phase(arm, 'decode_result', decode_result)
    if arm.get('proof_bytes', 0) >= OUTPUT_CAP:
        arm['status'] = 'proof_file_limit'
        return
    if rc == 124:
        arm['status'] = 'solve_timeout'
        return
    if rc == 10 and statuses == ['s SATISFIABLE']:
        def cnf_check():
            vals = sat_assignment(lines, cnf, variables)
            require(sha256(cnf) == arm['cnf_sha256'], 'CNF changed during model check')
            return vals

        vals = phase(arm, 'cnf_check', lambda: limited(timeout, cnf_check))
        arm['status'] = 'cnf_sat_verified'
        if checks is not None:
            try:
                phase(arm, 'source_check', lambda: limited(timeout, lambda: checks(vals, timeout)))
                arm['status'] = 'source_sat_verified'
            except (ValueError, TimeoutError, z3.Z3Exception) as error:
                arm['source_check_error'] = str(error)
                return
    elif rc == 20 and statuses == ['s UNSATISFIABLE']:
        arm['status'] = 'unsat_unchecked'

        def proof_check():
            require(proof.is_file(), 'proof missing')
            arm['proof_sha256'] = sha256(proof)
            cmd = [tools['sat-bench'], 'check-proof', '--drat-trim', tools['drat-trim'], '--timeout',
                   str(max(1, math.ceil(timeout))), cnf, proof]
            code = process(cmd, output, timeout)
            if code == 124:
                return 'unsat_proof_inconclusive'
            if code == 126:
                return 'proof_checker_output_limit'
            log = (output / 'sat-bench.stdout').read_text(encoding='utf-8').splitlines()
            require(code == 0 and 'verified' in log, 'canonical proof check did not verify')
            for key, prefix in [('cnf_sha256', 'input:'), ('proof_sha256', 'proof:'),
                                ('canonical_cnf_sha256', 'canonical formula')]:
                matches = [line.rsplit('sha256=', 1)[-1] for line in log if line.startswith(prefix)]
                require(len(matches) == 1 and re.fullmatch('[0-9a-f]{64}', matches[0]), 'missing proof receipt hash')
                if key in arm:
                    require(arm[key] == matches[0], f'canonical proof check used different {key}')
                else:
                    arm[key] = matches[0]
            require(sha256(cnf) == arm['cnf_sha256'] and sha256(proof) == arm['proof_sha256'],
                    'verified files changed during canonical proof check')
            return 'clausal_unsat_verified'

        arm['status'] = phase(arm, 'proof_check', proof_check)
        if arm['status'] != 'clausal_unsat_verified':
            return
    else:
        raise ValueError(f'unexpected {backend} exit/status {rc}: {statuses}')
    arm['evidence_complete'] = True


def totals(arm, source_timers, keys):
    arm['source_prep_seconds'] = {k: source_timers[k] for k in keys}
    arm['end_to_end_s'] = sum(arm['source_prep_seconds'].values()) + sum(arm['seconds'].values())


def pinned_tools(backend, private):
    tools = CHECKER['locate_tools'](CHECKER['TOOL_DIR'], private)
    if backend == 'sat-solver':
        host = (CHECKER['TOOL_DIR'] / 'sat-solver').resolve(strict=True)
        target = private / 'sat-solver'
        require(CHECKER['copy_and_hash'](host, target, executable=True) == HOST_SHA256, 'wrong Rust sat-solver SHA-256')
        tools['sat-solver'] = target
    return tools


def cnf_model(goal_layer, mapping, vals):
    model = z3.Model(ctx=goal_layer.ctx)
    for i, atom in enumerate(mapping.atoms, 1):
        # Raw atoms are owned by the precise goal passed to the DIMACS emitter.
        const = z3.BoolRef(atom, goal_layer.ctx)
        if i in vals:
            model.update_value(const, z3.BoolVal(vals[i], ctx=goal_layer.ctx))
    return model


def clausal_comparison(result, formula, declarations, projected, renaming, bindings, run_arm):
    lemmas, reads, spans = phase(result, 'derive_source_ranges', lambda: limited(LIMIT_S, lambda: ranges(formula, bindings)))
    result.update(range_lemmas=len(lemmas), range_reads=reads, range_spans=spans)
    if not lemmas:
        result['match'] = 'no_source_range_lemmas'
        return

    def prepare_pair():
        improved = z3.And(*lemmas)
        renamed_ids = {term.get_id() for term, _ in renaming}
        for node in nodes([improved]):
            require(z3.is_bool(node) or z3.is_bv(node), 'source lemma left an unbound read')
            if z3.is_const(node) and node.decl().kind() == z3.Z3_OP_UNINTERPRETED:
                require(node.get_id() in renamed_ids, 'source lemma introduced an unbound value')
        ctx = projected.ctx
        improved = z3.substitute(improved, renaming).translate(ctx)
        pairs = []
        one, zero = z3.BitVecVal(1, 1, ctx=ctx), z3.BitVecVal(0, 1, ctx=ctx)
        next_id = 0
        for node in nodes([improved]):
            if not (z3.is_bv(node) and z3.is_const(node) and node.decl().kind() == z3.Z3_OP_UNINTERPRETED):
                continue
            bits = []
            for _ in range(node.size()):
                b = z3.Bool(f'typed_range_bit_{next_id}', ctx=ctx)
                next_id += 1
                bits.append(z3.If(b, one, zero))
            # A bijection: no extra constraints or dropped base variables. Only
            # BV variables actually used by range implications need shared bits.
            pack = bits[0] if len(bits) == 1 else z3.Concat(*bits)
            pairs.append((node, pack))
        packed_base = z3.substitute(projected, pairs)
        packed_extra = z3.substitute(improved, pairs)
        require(not any(z3.is_bv(n) and z3.is_const(n) and n.decl().kind() == z3.Z3_OP_UNINTERPRETED
                        for n in nodes([packed_extra])), 'extra goal contains an independently bit-blasted variable')
        selector = z3.Bool('typed_range_enabled', ctx=ctx)
        return packed_base, z3.Implies(selector, packed_extra), selector, {a.get_id(): b for a, b in pairs}, next_id

    base_expr, extra_expr, selector, packed, named_bits = phase(
        result, 'pack_shared_bits', lambda: limited(LIMIT_S, prepare_pair))
    result['shared_bv_bits'] = named_bits

    def lower(expr):
        return precise(goal([expr], expr.ctx), 'simplify', 'bit-blast', 'tseitin-cnf')

    base_goal = phase(result, 'compile_matched_base', lambda: lower(base_expr))
    range_goal = phase(result, 'compile_matched_extras', lambda: lower(extra_expr))
    number = Dimacs()
    clauses = phase(result, 'extract_matched_base', lambda: limited(LIMIT_S, lambda: list(number.clauses(base_goal))))
    base_vars = len(number.ids)
    extras = phase(result, 'extract_range_clauses', lambda: limited(LIMIT_S, lambda: list(number.clauses(range_goal))))
    selector_id = number.ids.get(selector.as_ast().value)
    require(extras and selector_id is not None and selector_id > base_vars, 'missing or non-fresh range selector')
    result.update(match='identical_ordered_anchored_base', range_cnf_clauses=len(extras), selector_var=selector_id)

    def check(vals, guarded, timeout):
        m = base_goal.convert_model(cnf_model(base_goal, number, vals))
        if guarded:
            m = range_goal.convert_model(m)
        check_source(formula, declarations, bindings, m, renaming, packed, timeout=timeout)

    def run(name, variables, parts, guarded):
        def check_assignment(vals, timeout):
            check(vals, guarded, timeout)
        prep = (*MATCHED_BASE, *MATCHED_EXTRAS) if guarded else MATCHED_BASE
        run_arm(name, variables, parts, check_assignment, prep)

    run('matched_pure', base_vars, (clauses,), False)
    run('guard_off', len(number.ids), (clauses, extras, [(-selector_id,)]), True)
    run('guard_on', len(number.ids), (clauses, extras, [(selector_id,)]), True)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('case', choices=CASES)
    ap.add_argument('manifest', type=Path)
    ap.add_argument('root', type=Path)
    ap.add_argument('scratch', type=Path)
    mode = ap.add_mutually_exclusive_group()
    mode.add_argument('--matched-only', action='store_true', help='omit the unmodified eager arm')
    mode.add_argument('--pure-only', action='store_true', help='omit the matched selector arms')
    ap.add_argument('--backend', choices=('kissat', 'sat-solver'), default='kissat')
    ap.add_argument('--timeout', type=float, default=LIMIT_S, help='seconds for each external/validation stage')
    ap.add_argument('--exact', type=Path, help='require every emitted CNF to equal the file in this frozen directory')
    args = ap.parse_args()
    if not math.isfinite(args.timeout) or not 0 < args.timeout <= LIMIT_S:
        ap.error('invalid stage timeout')
    kind = CASES[args.case]
    with args.manifest.open(newline='', encoding='utf-8') as stream:
        rows = [row for row in csv.DictReader(stream, delimiter='\t')
                if row['split'] == 'discovery' and row['source'] == 'klee-coreutils-' + kind]
    row = rows[-1] if args.case == '004941' else rows[0]
    source = args.root / row['path']
    require(source.name.endswith(f'-{args.case}.smt2'), 'wrong frozen path')
    args.scratch.mkdir(parents=True)
    tools = pinned_tools(args.backend, args.scratch / 'bin')
    result = {'case': args.case, **row, 'seconds': {}, 'arms': {}, 'z3': z3.get_version_string()}

    def run_arm(name, variables, parts, check, prep):
        arm_dir = args.scratch / name
        arm_dir.mkdir()
        target = arm_dir / 'input.cnf'
        arm = result['arms'][name] = {'seconds': {}, 'variables': variables, 'clauses': sum(map(len, parts))}
        try:
            phase(arm, 'write', lambda: limited(LIMIT_S, lambda: write_dimacs(target, variables, *parts)))
            frozen = None if args.exact is None else args.exact / name / 'input.cnf'
            solver(tools, target, variables, arm, check, backend=args.backend, timeout=args.timeout, frozen=frozen)
        except (ValueError, TimeoutError, z3.Z3Exception) as error:
            arm['error'] = str(error)
        finally:
            totals(arm, result['seconds'], prep)

    def snapshot_source():
        with CHECKER['regular_file'](source) as stream:
            contents = stream.read()
        require(hashlib.sha256(contents).hexdigest() == row['sha256'], 'wrong frozen source SHA-256')
        return parse_source(contents)

    try:
        formula, declarations, has_arrays = phase(result, 'parse_source', lambda: limited(LIMIT_S, snapshot_source))
        require(has_arrays, 'selected KLEE case lacks arrays')
        projected, links, bindings = phase(result, 'project_reads', lambda: limited(LIMIT_S, lambda: project_reads(formula, bindings=True)))
        result['array_read_links'] = links
        projected, renaming = phase(result, 'isolate_goal', lambda: limited(LIMIT_S, lambda: isolate(projected)))
        if not args.matched_only:
            prefix = phase(result, 'compile_pure',
                           lambda: precise(goal([projected], projected.ctx), 'simplify', 'bit-blast', 'tseitin-cnf'))
            number = Dimacs()
            clauses = phase(result, 'extract_pure_clauses', lambda: limited(LIMIT_S, lambda: list(number.clauses(prefix))))
            run_arm('pure', len(number.ids), (clauses,),
                    lambda vals, timeout: check_source(formula, declarations, bindings,
                                                       prefix.convert_model(cnf_model(prefix, number, vals)),
                                                       renaming, timeout=timeout), PURE)
        if not args.pure_only:
            clausal_comparison(result, formula, declarations, projected, renaming, bindings, run_arm)
    except (ValueError, TimeoutError, z3.Z3Exception) as error:
        result['error'] = str(error)
    print(json.dumps(result, sort_keys=True), flush=True)
    return int('error' in result or not result['arms'] or not all(arm.get('evidence_complete') for arm in result['arms'].values()))


if __name__ == '__main__':
    raise SystemExit(main())

