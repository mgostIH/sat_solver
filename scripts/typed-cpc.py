#!/usr/bin/env python3
"""Supplementary CPC check of the exact one-shot SMT-LIB input.

cvc5 1.4.2 and its CPC signatures: https://github.com/cvc5/cvc5/tree/cvc5-1.4.2/proofs/eo/cpc
Ethos 0.2.5: https://github.com/cvc5/ethos/releases/tag/ethos-0.2.5
"""

import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
import re
import subprocess
import tempfile


SPEC = importlib.util.spec_from_file_location('typed_check', Path(__file__).with_name('typed-check.py'))
check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check)

BUNDLE = Path('/dev/shm/typed-study/shared/cpc')
CVC5 = 'cvc5-Linux-x86_64-static/bin/cvc5'
SIGNATURE = 'cvc5-cvc5-1.4.2/proofs/eo/cpc'
PINS = {
    'cvc5': '6aecddf466552b83bb5883756c7955e0c9d5ddcc6d7f45b48c2f6e06a741b102',
    'ethos': 'f987a9414c0c1430947d1e29cf06ef12479f3697c16c5ff30505c14d3f2f7747',
    'signature_tree': 'fd563395a098d6b8cc5df06dc1b969a459c108f35f1ed7b5b30830835408276b',
}


def tools(bundle, private):
    cvc5, ethos = private / 'cvc5', private / 'ethos-checked-exit'
    for name, relative, target in [('cvc5', CVC5, cvc5), ('ethos', 'ethos-checked-exit', ethos)]:
        path = (bundle / relative).resolve(strict=True)
        check.require(check.copy_and_hash(path, target, executable=True) == PINS[name], f'unpinned {name}')
    signature = bundle / SIGNATURE
    signature_copy = private / 'signature'
    tree = hashlib.sha256()
    for path in sorted(signature.rglob('*.eo')):
        relative = path.relative_to(signature)
        target = signature_copy / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        tree.update(relative.as_posix().encode('ascii') + b'\0' + bytes.fromhex(check.copy_and_hash(path, target)))
    check.require(tree.hexdigest() == PINS['signature_tree'], 'unpinned CPC signature tree')
    return cvc5, ethos, signature_copy


def proof_body(raw_text, declarations, source_names):
    output = list(check.forms(raw_text))
    check.require(len(output) == 2 and output[0] == 'unsat' and output[1].startswith('('),
                  'expected cvc5 unsat and one CPC proof')
    local, repeated = set(), set()
    has_step = False
    depth = 0
    for form in check.forms(output[1][1:-1]):
        fields = check.items(form)
        check.require(len(fields) >= 2, 'truncated CPC command')
        op, raw_name = fields[:2]
        name = check.symbol(raw_name)
        if op in {'declare-fun', 'declare-const'}:
            check.require((op == 'declare-const' and len(fields) == 3)
                          or (op == 'declare-fun' and len(fields) == 4 and not check.items(fields[2])),
                          'unsupported CPC declaration')
            check.require(name in declarations and name not in repeated
                          and declarations[name].sort().eq(check.source_sort(fields[-1])),
                          f'CPC declaration does not match an original constant: {name!r}')
            repeated.add(name)
            continue  # Use the actual source declaration installed by (reference ...).
        check.require(op in {'define', 'assume', 'assume-push', 'step', 'step-pop'},
                      f'unsupported CPC command: {op[:80]}')
        prefix = '@t' if op == 'define' else '@p'
        check.require(re.fullmatch(prefix + r'[0-9]+', name) and name not in source_names and name not in local,
                      f'unsupported or redeclared CPC local name: {name!r}')
        local.add(name)
        if op == 'assume':
            check.require(depth == 0, 'ordinary CPC assumption inside a pushed scope')
        elif op == 'assume-push':
            depth += 1
        elif op == 'step-pop':
            check.require(depth > 0, 'CPC step-pop without an open scope')
            depth -= 1
        has_step |= op in {'step', 'step-pop'}
        yield form
    check.require(depth == 0, 'unclosed CPC assumption scope')
    check.require(has_step, 'CPC proof has no proof steps')


def directive(op, path):
    value = str(path)
    check.require(not re.search(r'["\\\x00-\x1f]', value), 'unsupported CPC file path')
    return f'({op} "{value}")\n'


def verify(args, result, work):
    with check.timed(result, 'parse_source'):
        source = work / 'source.smt2'
        data = check.read_bytes(args.source)
        check.require(re.search(rb'\r(?!\n)', data) is None, 'bare CR is unsupported in an Ethos reference')
        source.write_bytes(data)  # Bind producer and checker to the same byte-exact snapshot.
        result['source_sha256'] = hashlib.sha256(data).hexdigest()
        formula, declarations, _ = check.parse_source(data)
        result['assertions'] = len(formula)
        source_names = declarations.keys() | {
            check.symbol(fields[1]) for form in check.forms(data.decode('utf-8'))
            if (fields := check.items(form))[0] == 'define-fun'
        }
    with check.timed(result, 'pin_tools'):
        cvc5, ethos, signature = tools(args.bundle.resolve(), work)
        result['tool_sha256'] = PINS
    raw = args.raw_proof
    if raw is None:
        options = ['--dump-proofs', '--proof-format-mode=cpc', '--proof-granularity=dsl-rewrite']
        if args.eager_arrays:
            options.append('--arrays-eager-lemmas')
        result['cvc5_options'] = options
        with check.timed(result, 'cvc5_proof'):
            rc, raw, err = check.run([cvc5, *options, source], work, args.timeout, max_bytes=args.max_proof_bytes)
            check.require(rc == 0, f'cvc5 exit {rc}: {err.read_bytes()[:300].decode(errors="replace").strip()}')
    with check.timed(result, 'bind_proof'):
        with check.regular_file(raw.resolve(strict=True)) as stream:
            proof = stream.read(args.max_proof_bytes + 1)
        check.require(len(proof) <= args.max_proof_bytes, 'raw CPC proof exceeds size cap')
        result['raw_proof_bytes'] = len(proof)
        result['raw_proof_sha256'] = hashlib.sha256(proof).hexdigest()
        bound = work / 'bound.proof'
        with bound.open('w', encoding='utf-8') as output:
            output.write(directive('include', signature / 'Cpc.eo'))
            output.write(directive('include', signature / 'expert/CpcExpert.eo'))
            # Deliberately not --reference: it failed the wrong-input negative control.
            output.write(directive('reference', source))
            for command in proof_body(proof.decode('utf-8'), declarations, source_names):
                output.write(command + '\n')
    with check.timed(result, 'ethos_check'):
        rc, out, err = check.run([ethos, '--require-proof-of-false', bound], work, args.timeout,
                                 max_bytes=1 << 20)
        verdict = out.read_bytes()
        check.require(rc == 0 and verdict == b'correct\n',
                      f'Ethos exit {rc}, stdout {verdict[:60]!r}: '
                      f'{err.read_bytes()[:300].decode(errors="replace").strip()}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path)
    parser.add_argument('--timeout', type=int, default=10, help='wall seconds each for cvc5 and Ethos')
    parser.add_argument('--max-proof-bytes', type=int, default=16 << 20, help='maximum raw cvc5 proof bytes')
    producer = parser.add_mutually_exclusive_group()
    producer.add_argument('--raw-proof', type=Path, help='check previously generated raw cvc5 stdout instead')
    producer.add_argument('--eager-arrays', action='store_true',
                          help='diagnostic only: pass --arrays-eager-lemmas to cvc5')
    parser.add_argument('--bundle', type=Path, default=BUNDLE, help='directory with pinned cvc5/Ethos/signatures')
    args = parser.parse_args()
    if not 1 <= args.timeout <= 2_147_483 or not 1 <= args.max_proof_bytes <= 256 << 20:
        parser.error('timeout or proof-size limit out of range')
    result = {'status': 'cpc_inconclusive', 'timings_s': {}, 'cpu_s': {}}
    result['checker_sha256'] = check.file_sha256(Path(__file__))
    result['source_guard_sha256'] = check.file_sha256(Path(check.__file__))
    if check.z3 is None:
        result['reason'] = 'z3-solver is required for the standalone input guard'
    else:
        try:
            with check.timed(result, 'identify_z3'):
                check.identify_z3(result)
            with tempfile.TemporaryDirectory(prefix='typed-cpc-') as directory:
                verify(args, result, Path(directory))
            result['status'] = 'source_cpc_unsat_verified'
        except (OSError, ValueError, RecursionError, subprocess.SubprocessError, check.z3.Z3Exception) as exc:
            result['reason'] = str(exc)[:500]
    print(json.dumps(result))
    return int(result['status'] != 'source_cpc_unsat_verified')


if __name__ == '__main__':
    raise SystemExit(main())
