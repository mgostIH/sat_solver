#!/usr/bin/env python3
"""Check standalone SMT evidence; requires z3-solver (study pin: 4.16.0.0)."""

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import resource
import shutil
import stat
import subprocess
import sys
import tempfile
import time

try:
    import z3
except ImportError:
    z3 = None


SUPERVISOR = Path(__file__).resolve().with_name('typed-check-supervise.py')
TOOL_DIR = Path('/tmp/algebra-prize')
TOOL_SHA256 = {
    'kissat': '53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c',
    'sat-bench': '04c42e3fe7cf237b56d342881a03abe69f0a65b01421776418255ae73a46fefc',
    'drat-trim': 'b85e025e00784cce12619c02c003191ec0586c782fca9c302e2fe50fb9cd2ac4',
}
TOKEN = re.compile(r'\s+|;[^\n]*|\(|\)|\|[^|\\]*\||"(?:[^"]|"")*"|[^\s();|"]+')
SYMBOL = re.compile(r'[a-zA-Z~!@$%^&*_+=<>.?/\-][a-zA-Z0-9~!@$%^&*_+=<>.?/\-]*')


class Rejected(ValueError):
    pass


class MissingModelValues(Rejected):
    def __init__(self, names):
        self.count = len(names)
        super().__init__(f'missing model value: {min(names)!r}')


def require(condition, message):
    if not condition:
        raise Rejected(message)


def forms(text):
    """Split a level of SMT-LIB forms, not the terms inside those forms."""
    depth = end = start = 0
    for match in TOKEN.finditer(text):
        require(match.start() == end, 'invalid SMT-LIB token')
        end = match.end()
        head = text[match.start()]
        if head.isspace() or head == ';':
            continue
        if depth == 0:
            start = match.start()
        if head == '(':
            depth += 1
        elif head == ')':
            depth -= 1
            require(depth >= 0, 'unmatched closing parenthesis')
        if depth == 0:
            yield text[start:end]
    require(depth == 0 and end == len(text), 'incomplete SMT-LIB form')


def items(form):
    require(form.startswith('('), 'expected a parenthesized form')
    return list(forms(form[1:-1]))


def symbol(token):
    if token.startswith('|'):
        return token[1:-1]
    require(SYMBOL.fullmatch(token), 'invalid symbol name')
    return token


def source_sort(form):
    if form == 'Bool':
        return z3.BoolSort()
    args = items(form)
    if len(args) == 3 and args[:2] == ['_', 'BitVec']:
        require(re.fullmatch(r'[1-9][0-9]*', args[2]), 'invalid bit-vector width')
        width = int(args[2])
        require(width <= 2**31 - 1, 'bit-vector width out of range')
        return z3.BitVecSort(width)
    if len(args) == 3 and args[0] == 'Array':
        index, value = map(source_sort, args[1:])
        require(z3.is_bv_sort(index) and z3.is_bv_sort(value), 'expected a BV-to-BV array')
        return z3.ArraySort(index, value)
    raise Rejected('unsupported declaration sort')


def nodes(roots):
    """Visit a Z3 DAG once (the roots keep IDs live)."""
    stack, seen = list(roots), set()
    while stack:
        term = stack.pop()
        node = term.get_id()
        if node not in seen:
            seen.add(node)
            yield term
            stack.extend(term.children())


def read_source(path):
    return parse_source(read_bytes(path))


def parse_source(data):
    logic = None
    assertions = 0
    checked = model_query = exited = False
    declarations, names, program = {}, set(), []
    for form in forms(data.decode('utf-8')):
        fields = items(form)
        require(fields and not exited, 'empty command or command after exit')
        op, *args = fields
        if op == 'check-sat' and not args and not checked:
            checked = True
        elif op == 'get-model' and not args and checked and not model_query:
            model_query = True
        elif op == 'exit' and not args and checked:
            exited = True
        elif op == 'set-logic' and len(args) == 1 and not checked and not program and logic is None:
            logic = args[0]
            require(logic in {'QF_BV', 'QF_ABV', 'QF_AUFBV'}, 'unsupported source logic')
            program.append(form)
        elif op == 'set-info' and len(args) == 2 and args[0].startswith(':') and not checked:
            continue  # Metadata does not contribute assertions.
        elif (op == 'set-option' and len(args) == 2 and not checked
              and ((args[0] in {':produce-models', ':produce-unsat-cores', ':produce-proofs'}
                    and args[1] in {'true', 'false'})
                   or (args == [':print-success', 'false']))):
            continue  # Only options that do not change formula semantics or add output.
        elif not checked and ((op == 'declare-fun' and len(args) == 3)
                              or (op == 'declare-const' and len(args) == 2)
                              or (op == 'define-fun' and len(args) == 4)):
            name = symbol(args[0])
            require(name not in names, f'duplicate source declaration: {name!r}')
            names.add(name)
            if op == 'define-fun':
                sorts = [source_sort(args[2])]
                for parameter in items(args[1]):
                    binding = items(parameter)
                    require(len(binding) == 2, 'invalid macro parameter')
                    sorts.append(source_sort(binding[1]))
            else:
                require(op == 'declare-const' or not items(args[1]), 'non-nullary source declaration')
                sorts = [source_sort(args[-1])]
                declarations[name] = z3.Const(name, sorts[0])
            require(logic != 'QF_BV' or all(sort.kind() != z3.Z3_ARRAY_SORT for sort in sorts),
                    'array declaration in QF_BV')
            program.append(form)
        elif op == 'assert' and len(args) == 1 and not checked:
            assertions += 1
            program.append(form)
        else:
            raise Rejected(f'unsupported, malformed or out-of-order command: {op[:80]}')
    require(checked, 'expected one standalone check-sat')
    formula = z3.parse_smt2_string('\n'.join(program))
    require(len(formula) == assertions, 'Z3 did not parse every original assertion')
    constants = {term.get_id() for term in declarations.values()}
    boolean = {z3.Z3_OP_TRUE, z3.Z3_OP_FALSE, z3.Z3_OP_EQ, z3.Z3_OP_DISTINCT, z3.Z3_OP_ITE,
               z3.Z3_OP_AND, z3.Z3_OP_OR, z3.Z3_OP_IFF, z3.Z3_OP_XOR, z3.Z3_OP_NOT, z3.Z3_OP_IMPLIES}
    array = {z3.Z3_OP_SELECT, z3.Z3_OP_STORE, z3.Z3_OP_CONST_ARRAY}
    has_arrays = False
    for term in nodes(formula):
        require(z3.is_app(term), 'quantifiers and bound variables are unsupported')
        kind, sort = term.decl().kind(), term.sort()
        if z3.is_array(term):
            index, value = sort.domain(), sort.range()
            require(logic != 'QF_BV' and z3.is_bv_sort(index) and z3.is_bv_sort(value)
                    and sort.eq(z3.ArraySort(index, value)), 'expected a BV-to-BV array expression')
            has_arrays = True
        else:
            require(z3.is_bool(term) or z3.is_bv(term), 'expression outside Bool/BV/array fragment')
        if kind == z3.Z3_OP_UNINTERPRETED:
            require(term.get_id() in constants, 'expression uses an undeclared constant or a function')
        else:
            require(kind in boolean or kind in array or z3.Z3_OP_BNUM <= kind <= z3.Z3_OP_BSMOD_I,
                    'unsupported SMT expression operator')
    return formula, declarations, has_arrays


def model_value(term):
    while z3.is_store(term):
        term, index, value = term.children()
        require(z3.is_bv_value(index) and z3.is_bv_value(value), 'nonliteral array store')
    if z3.is_array(term):
        require(z3.is_const_array(term) and z3.is_bv_value(term.arg(0)), 'array is not default plus stores')
    else:
        require(z3.is_bv_value(term) or z3.is_true(term) or z3.is_false(term), 'nonliteral model value')


def parse_model(data, declarations):
    output = list(forms(data.decode('utf-8')))
    require(len(output) == 2 and output[0] == 'sat', 'expected exactly one sat status and model list')
    bindings, value_assertions = [], []
    seen = set()
    for definition in items(output[1]):
        entry = items(definition)
        require(len(entry) == 5 and entry[0] == 'define-fun' and not items(entry[2]),
                'expected a nullary model definition')
        name = symbol(entry[1])
        require(name in declarations and name not in seen, f'extra or duplicate model value: {name!r}')
        seen.add(name)
        const = declarations[name]
        sort = const.sort()
        require(sort.eq(source_sort(entry[3])), f'wrong model sort for {name!r}')
        if z3.is_array(const):
            zero = z3.K(sort.domain(), z3.BitVecVal(0, sort.range().size()))
        elif z3.is_bv(const):
            zero = z3.BitVecVal(0, sort.size())
        else:
            zero = z3.BoolVal(False)
        # Parse all RHSs in an empty environment, with no source or sibling model symbols.
        # The equality wrapper reads out the parsed term without interpreting the equality.
        value_assertions.append(f'(assert (= {entry[4]} {zero.sexpr()}))')
        bindings.append(const)
    missing = declarations.keys() - seen
    if missing:
        raise MissingModelValues(missing)
    parsed = z3.parse_smt2_string('\n'.join(value_assertions))
    require(len(parsed) == len(bindings), 'Z3 did not parse every model value')
    values = []
    for const, wrapper in zip(bindings, parsed):
        require(z3.is_eq(wrapper), 'cannot read model value')
        value = wrapper.arg(0)
        require(const.sort().eq(value.sort()), f'wrong model value sort for {const.decl().name()!r}')
        model_value(value)
        values.append((const, value))
    return values


def evaluate(formula, values, timeout):
    unresolved = []
    for index, assertion in enumerate(formula, 1):
        reduced = z3.simplify(z3.substitute(assertion, values), blast_select_store=True)
        require(not z3.is_false(reduced), f'original assertion {index} evaluates to false')
        if not z3.is_true(reduced):
            unresolved.append(reduced)
    if unresolved:
        # Every source symbol was substituted by a ground value. The solver checks
        # validity of ground assertions, not existence of a completion of the model.
        solver = z3.Solver()
        solver.set(timeout=timeout * 1000)
        solver.add(z3.Not(z3.And(*unresolved)))
        outcome = solver.check()
        require(outcome == z3.unsat, 'ground assertions not all established: ' +
                (solver.reason_unknown() if outcome == z3.unknown else str(outcome)))


def project_array_reads(formula, *, bindings=False):
    """Exact existential projection for arrays only observed through finitely many reads."""
    formula = [z3.simplify(term, blast_select_store=True, expand_select_ite=True) for term in formula]
    reads, replacements, selects, occupied = {}, [], [], set()
    for term in nodes(formula):
        if z3.is_select(term):
            selects.append(term)
        elif z3.is_const(term) and term.decl().kind() == z3.Z3_OP_UNINTERPRETED:
            occupied.add(term.get_id())
    next_symbol = 0
    for term in selects:
        array, index = term.children()
        require(array.decl().kind() == z3.Z3_OP_UNINTERPRETED and z3.is_const(array),
                'read remains on an unsupported array expression')
        group = reads.setdefault(array.get_id(), {})
        key = index.get_id()
        if key not in group:
            # Integer Z3 API symbols are disjoint from all SMT-LIB names,
            # including quoted names such as |k!0| and unused declarations.
            while True:
                value = z3.Const(next_symbol, term.sort())
                next_symbol += 1
                if value.get_id() not in occupied:
                    break
            group[key] = (index, value)
        replacements.append((term, group[key][1]))
    constraints = []
    for group in reads.values():
        concrete, symbolic = [], []
        for index, value in group.values():
            if z3.is_bv_value(index):
                concrete.append((index, value))
            else:
                symbolic.append((index, value))
        count = len(symbolic)
        require(len(constraints) + count * len(concrete) + count * (count - 1) // 2 <= 100_000,
                'too many array read-consistency constraints')
        for i, (index, value) in enumerate(symbolic):
            for other_index, other_value in concrete:
                constraints.append(z3.Implies(index == other_index, value == other_value))
            for j in range(i):
                other_index, other_value = symbolic[j]
                constraints.append(z3.Implies(index == other_index, value == other_value))
    # Every finite, functional set of observed index/value pairs extends to a total
    # array. Substitution covers indices and consistency clauses, including nested reads.
    projected = z3.substitute(z3.And(*(formula + constraints)), replacements)
    require(all(z3.is_bv(term) or z3.is_bool(term) for term in nodes([projected])),
            'residual array expression (array equality is not lowered)')
    result = projected, len(constraints)
    return (*result, replacements) if bindings else result


def emit_cnf(formula, has_arrays, path, timeout):
    expression, links = project_array_reads(formula) if has_arrays else (z3.And(*formula), 0)
    constants = [term for term in nodes([expression])
                 if z3.is_const(term) and term.decl().kind() == z3.Z3_OP_UNINTERPRETED]
    # Simplify/bit-blast/Tseitin allocate tactic-local symbols. Isolate the goal
    # in a fresh context and alpha-rename every used symbol out of their !N namespace.
    renaming = [(term, z3.Const(f'typed_evidence_atom_{i}', term.sort())) for i, term in enumerate(constants)]
    context = z3.Context()
    goal = z3.Goal(ctx=context)
    goal.add(z3.substitute(expression, renaming).translate(context))
    tactic = z3.TryFor(z3.Then('simplify', 'bit-blast', 'tseitin-cnf', ctx=context), timeout * 1000)
    result = tactic(goal)
    require(len(result) == 1 and result[0].precision() == z3.Z3_GOAL_PRECISE,
            'CNF lowering did not yield one precise subgoal')
    variables, clauses = {}, 0
    with path.open('w', encoding='ascii') as output:
        reserved = 64
        output.write(' ' * reserved)
        for clause in result[0]:
            if z3.is_true(clause):
                continue
            terms = () if z3.is_false(clause) else clause.children() if z3.is_or(clause) else (clause,)
            for term in terms:
                negative = z3.is_not(term)
                atom = term.arg(0) if negative else term
                require(z3.is_bool(atom) and z3.is_const(atom) and atom.decl().kind() == z3.Z3_OP_UNINTERPRETED,
                        'CNF lowering left a non-propositional literal')
                number = variables.setdefault(atom.get_id(), len(variables) + 1)
                output.write(f'{-number if negative else number} ')
            output.write('0\n')
            clauses += 1
        header = f'p cnf {len(variables)} {clauses}\n'
        output.seek(0)
        output.write('c' + ' ' * (reserved - len(header) - 2) + '\n' + header)
    return {'cnf_variables': len(variables), 'cnf_clauses': clauses, 'array_read_links': links}


def process_cpu():
    return sum(usage.ru_utime + usage.ru_stime for usage in
               (resource.getrusage(resource.RUSAGE_SELF), resource.getrusage(resource.RUSAGE_CHILDREN)))


@contextmanager
def timed(result, step):
    result['stage'] = step
    start, cpu = time.monotonic(), process_cpu()
    try:
        yield
    finally:
        result['timings_s'][step] = time.monotonic() - start
        result['cpu_s'][step] = process_cpu() - cpu


@contextmanager
def regular_file(path):
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW), 'rb') as stream:
        require(stat.S_ISREG(os.fstat(stream.fileno()).st_mode), f'not a regular file: {path}')
        yield stream


def read_bytes(path):
    with regular_file(path.resolve(strict=True)) as stream:
        return stream.read()


def copy_and_hash(source, target, *, executable=False):
    fingerprint = hashlib.sha256()
    with regular_file(source) as original, target.open('xb') as snapshot:
        while chunk := original.read(1 << 20):
            fingerprint.update(chunk)
            snapshot.write(chunk)
    target.chmod(0o500 if executable else 0o400)
    return fingerprint.hexdigest()


def file_sha256(path):
    with regular_file(path) as binary:
        return hashlib.file_digest(binary, 'sha256').hexdigest()


def identify_z3(result):
    result['z3_version'] = z3.get_version_string()
    libraries = {Path(fields[5]) for line in Path('/proc/self/maps').read_text().splitlines()
                 if len(fields := line.split(maxsplit=5)) == 6 and fields[5].endswith('/libz3.so')}
    require(len(libraries) == 1, 'cannot identify exactly one loaded libz3.so')
    result['z3_library_sha256'] = file_sha256(libraries.pop())
    result['supervisor_sha256'] = file_sha256(SUPERVISOR)


def locate_tools(directory, private):
    private.mkdir()
    tools = {}
    for name, sha in TOOL_SHA256.items():
        path = (directory / name).resolve(strict=True)
        target = private / name
        require(copy_and_hash(path, target, executable=True) == sha, f'unpinned {name}: {path}')
        tools[name] = target
    return tools


def run(command, directory, timeout, *, max_bytes=None):
    name = command[0].name
    stdout, stderr = (directory / f'{name}.{stream}' for stream in ('stdout', 'stderr'))
    capped = [sys.executable, SUPERVISOR, '--timeout', str(timeout)]
    if max_bytes is not None:
        capped += ['--max-output-bytes', str(max_bytes)]
    capped += ['--', *command]
    with stdout.open('wb') as out, stderr.open('wb') as err:
        rc = subprocess.run(capped, stdout=out, stderr=err).returncode
    require(rc not in {124, 137, -9}, f'{name} timed out or was killed')
    require(rc != 126, f'{name} exceeded its output limit')
    return rc, stdout, stderr


def replay(args, result, formula, has_arrays, directory):
    cnf, proof = directory / 'input.cnf', directory / 'proof.drat'
    with timed(result, 'pin_tools'):
        tools = locate_tools(args.tool_dir, directory / 'bin')
        result['tool_sha256'] = TOOL_SHA256
    with timed(result, 'lower_to_cnf'):
        result.update(emit_cnf(formula, has_arrays, cnf, args.timeout))
        result['cnf_sha256'] = file_sha256(cnf)
    with timed(result, 'kissat'):
        rc, stdout, _ = run([tools['kissat'], '-q', '-n', cnf, proof], directory, args.timeout)
        require(rc == 20 and 's UNSATISFIABLE' in stdout.read_text().splitlines() and proof.is_file(),
                f'Kissat did not produce an UNSAT proof (exit {rc})')
        result['proof_sha256'] = file_sha256(proof)
    with timed(result, 'proof_check'):
        rc, stdout, _ = run([tools['sat-bench'], 'check-proof', '--drat-trim', tools['drat-trim'],
                             '--timeout', str(args.timeout), cnf, proof], directory, args.timeout + 2)
        lines = stdout.read_text().splitlines()
        require(rc == 0 and 'verified' in lines, f'canonical proof check did not verify (exit {rc})')
        for label, field in [('input:', 'cnf_sha256'), ('proof:', 'proof_sha256'),
                             ('canonical formula', 'canonical_cnf_sha256')]:
            hashes = [line.rsplit('sha256=', 1)[-1] for line in lines if line.startswith(label)]
            require(len(hashes) == 1 and re.fullmatch('[a-f0-9]{64}', hashes[0]),
                    f'canonical proof check omitted {field}')
            if field in result:
                require(result[field] == hashes[0], f'canonical proof check used different {field}')
            else:
                result[field] = hashes[0]
        require(file_sha256(cnf) == result['cnf_sha256'] and file_sha256(proof) == result['proof_sha256'],
                'verified files changed during canonical proof check')


def main():
    parser = argparse.ArgumentParser(description=__doc__, epilog=(
        'Exactly one check-sat; no assumptions, incrementality, or other queries except optional '
        'get-model. Bool/BV/BV-to-BV-array constants and nonrecursive macros only. SAT requires '
        'each declared value from raw solver stdout (sat plus an SMT-LIB model list). UNSAT accepts pure BV and '
        'arrays reducible to finite reads; it verifies only the resulting clauses, not the SMT '
        'translation. SAT checks SMT assertions, not any frontend/compiler/program translation. '
        'Use an external wall limit for the complete checker.'))
    subs = parser.add_subparsers(dest='mode', required=True)
    for mode in ('sat', 'unsat'):
        sub = subs.add_parser(mode)
        sub.add_argument('source', type=Path)
        sub.add_argument('--timeout', type=int, default=30, help='seconds per bounded stage (default: 30)')
        if mode == 'sat':
            sub.add_argument('model', type=Path, help='raw solver stdout: sat plus the model list')
        else:
            sub.add_argument('--tool-dir', type=Path, default=TOOL_DIR, help='directory with the pinned binaries')
            sub.add_argument('--artifacts', type=Path, help='new directory in which to retain CNF, DRAT, and logs')
    args = parser.parse_args()
    if not 1 <= args.timeout <= 2_147_483:
        parser.error('--timeout must be between 1 and 2147483 seconds')
    result = {'status': 'rejected', 'mode': args.mode, 'timings_s': {}, 'cpu_s': {}}
    if z3 is None:
        result['reason'] = 'z3-solver is required (study pin: 4.16.0.0)'
        print(json.dumps(result))
        return 1
    result['checker_sha256'] = file_sha256(Path(__file__))
    try:
        with timed(result, 'identify_z3'):
            identify_z3(result)
        with timed(result, 'parse_source'):
            data = read_bytes(args.source)
            result['source_sha256'] = hashlib.sha256(data).hexdigest()
            formula, declarations, has_arrays = parse_source(data)
            result['assertions'] = len(formula)
        if args.mode == 'sat':
            with timed(result, 'parse_model'):
                data = read_bytes(args.model)
                result['model_sha256'] = hashlib.sha256(data).hexdigest()
                values = parse_model(data, declarations)
                result['model_values'] = len(values)
            with timed(result, 'evaluate'):
                evaluate(formula, values, args.timeout)
            result['status'] = 'source_sat_verified'
        else:
            with tempfile.TemporaryDirectory(prefix='typed-check-') as directory:
                replay(args, result, formula, has_arrays, Path(directory))
                if args.artifacts is not None:
                    with timed(result, 'export_verified_artifacts'):
                        shutil.copytree(directory, args.artifacts, ignore=shutil.ignore_patterns('bin'))
                        result['artifacts'] = str(args.artifacts)
            result['status'] = 'clausal_unsat_verified'
    except MissingModelValues as exc:
        result.update(reason=str(exc)[:500], failure_kind='model_incomplete', missing_model_values=exc.count)
    except (OSError, ValueError, RecursionError, z3.Z3Exception) as exc:
        result['reason'] = str(exc)[:500]
    print(json.dumps(result))
    return int(result['status'] == 'rejected')


if __name__ == '__main__':
    raise SystemExit(main())
