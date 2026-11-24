#!/usr/bin/env python3
"""Census direct reads from pinned BV arrays; never invoke an SMT solver."""

import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tarfile

ARCHIVE_SHA256 = 'e709bac5b6ec9d484f858134f927d0d025514b1b2dcbb8eca9c5dbc16eae0b17'
PREFIX = 'non-incremental/QF_ABV/'
INCLUDED = {'2018-Mann', '2019-Mann', '2019-Wolf-fmbench', 'btfnt', 'calc2', 'pipe', 'platania',
            'brummayerbiere', 'brummayerbiere2', 'bmc-arrays', '20230321-UltimateAutomizerSvcomp2023'}
ATOM = re.compile(rb'"(?:[^"]|"")*"|\|[^|]*\||;[^\r\n]*|[()]|[^\s();"|]+')


def in_scope(family, name):
    if family == '20230321-UltimateAutomizerSvcomp2023':
        return name.startswith(('cs_', 'tree-'))
    if family == '2019-Wolf-fmbench':
        return name != 'zipcpu-zipmmu-unrolled-mem.smt2'
    if family == 'bmc-arrays':
        return bool(re.fullmatch(r'bf\d+\.smt2|(?:bubbleSort|selectSort|simple_control_on_input)\.smt2', name))
    return family in INCLUDED


def forms(data):
    stack = []
    for m in ATOM.finditer(data):
        atom = m[0]
        if atom == b'(':
            stack.append([])
        elif atom == b')':
            if not stack:
                raise ValueError('unexpected closing parenthesis')
            expr = stack.pop()
            if stack:
                stack[-1].append(expr)
            else:
                yield expr
        elif not atom.startswith(b';'):
            if not stack:
                raise ValueError('atom outside command')
            stack[-1].append(atom)
    if stack:
        raise ValueError('unclosed expression')


def is_form(expr, name, length=None):
    return (isinstance(expr, list) and bool(expr) and expr[0] == name
            and (length is None or len(expr) == length))


def symbol(atom):
    if not isinstance(atom, bytes):
        return None
    return atom[1:-1] if atom.startswith(b'|') else atom


def bv_sort(expr):
    if (is_form(expr, b'_', 3) and expr[1] == b'BitVec'
            and isinstance(expr[2], bytes) and expr[2].isdigit()):
        return int(expr[2])
    return 0


def literal(expr):
    if isinstance(expr, bytes) and expr.startswith(b'#b') and re.fullmatch(rb'[01]+', expr[2:]):
        return len(expr) - 2, int(expr[2:], 2)
    if isinstance(expr, bytes) and expr.startswith(b'#x') and re.fullmatch(rb'[0-9a-fA-F]+', expr[2:]):
        return 4 * (len(expr) - 2), int(expr[2:], 16)
    if (is_form(expr, b'_', 3) and isinstance(expr[1], bytes) and expr[1].startswith(b'bv')
            and expr[1][2:].isdigit() and isinstance(expr[2], bytes) and expr[2].isdigit()):
        width, value = int(expr[2]), int(expr[1][2:])
        if width:
            return width, value if value.bit_length() <= width else value % (1 << width)
    return None


def binding(name, scope):
    while scope is not None:
        names, parent = scope
        if name in names:
            return names[name], parent
        scope = parent
    return None


def reachable(expr, scope=None):
    """Yield reachable assertion terms, expanding let DAG edges once per walk."""
    pending = [(expr, scope)]
    expanded = set()
    while pending:
        expr, scope = pending.pop()
        if isinstance(expr, bytes):
            bound = binding(symbol(expr), scope)
            if bound is None:
                yield expr, scope
            else:
                # Repeated byte atoms may share identity across binding sites.
                key = (id(bound[0]), id(bound[1]))
                if key not in expanded:
                    expanded.add(key)
                    pending.append(bound)
        elif is_form(expr, b'let', 3):
            names = {symbol(item[0]): item[1] for item in expr[1]}
            pending.append((expr[2], (names, scope)))
        elif is_form(expr, b'!'):
            pending.append((expr[1], scope))
        elif isinstance(expr, list) and expr and expr[0] not in (b'forall', b'exists', b'lambda'):
            yield expr, scope
            pending.extend((arg, scope) for arg in expr[1:])


def conjuncts(expr):
    pending = [expr]
    while pending:
        expr = pending.pop()
        if is_form(expr, b'and'):
            pending.extend(expr[1:])
        elif is_form(expr, b'!'):
            pending.append(expr[1])
        else:
            yield expr


def array_base(expr, scope):
    while isinstance(expr, bytes):
        name = symbol(expr)
        bound = binding(name, scope)
        if bound is None:
            return name
        expr, scope = bound
    return None


def longest_run(pins):
    longest = run = 0
    previous_index, previous_value = -2, None
    for index, value in sorted(pins.items()):
        run = run + 1 if index == previous_index + 1 and value == previous_value else 1
        longest = max(longest, run)
        previous_index, previous_value = index, value
    return longest


def inspect(data):
    declared = set()
    sorts = {}
    pins = defaultdict(dict)
    conflict = set()
    stores = set()
    reads = Counter()
    checks = 0
    for expr in forms(data):
        name_sort = None
        if is_form(expr, b'declare-const', 3):
            name_sort = expr[1:]
        elif is_form(expr, b'declare-fun', 4) and expr[2] == []:
            name_sort = expr[1], expr[3]
        if name_sort:
            name, sort = name_sort
            name = symbol(name)
            if name is None:
                raise ValueError('malformed declaration')
            declared.add(name)
            if is_form(sort, b'Array', 3):
                iw, vw = bv_sort(sort[1]), bv_sort(sort[2])
                if iw and vw:
                    sorts[name] = iw, vw
        elif is_form(expr, b'assert', 2) and not checks:
            for term in conjuncts(expr[1]):
                if not is_form(term, b'=', 3):
                    continue
                for a, b in ((term[1], term[2]), (term[2], term[1])):
                    if not is_form(a, b'select', 3) or symbol(a[1]) not in sorts:
                        continue
                    index, value = literal(a[2]), literal(b)
                    name = symbol(a[1])
                    if index and value and (index[0], value[0]) == sorts[name]:
                        old = pins[name].setdefault(index[1], value[1])
                        if old != value[1]:
                            conflict.add(name)
                    break
            for term, scope in reachable(expr[1]):
                if is_form(term, b'store', 4):
                    stores.add(array_base(term[1], scope))
                if is_form(term, b'select', 3):
                    name = symbol(term[1])
                    if (name in sorts and binding(name, scope) is None and literal(term[2]) is None
                            and any(symbol(t) in declared for t, _ in reachable(term[2], scope))):
                        reads[name] += 1
        elif is_form(expr, b'check-sat', 1):
            checks += 1
        elif expr and expr[0] in (b'check-sat-assuming', b'push', b'pop', b'reset', b'reset-assertions'):
            raise ValueError('not a standalone check-sat')
    if checks != 1:
        raise ValueError('not a standalone check-sat')
    runs = {arr: longest_run(cells) for arr, cells in pins.items() if arr not in conflict}
    return {arr.decode(errors='replace'): {'longest_run': run, 'cells': len(pins[arr]),
                                            'index_width': sorts[arr][0], 'value_width': sorts[arr][1],
                                            'read_sites': reads[arr], 'store_free': arr not in stores}
            for arr, run in sorted(runs.items()) if run >= 8}, bool(reads)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('archive', type=Path)
    args = parser.parse_args()
    with args.archive.open('rb') as source:
        digest = hashlib.file_digest(source, 'sha256').hexdigest()
    if digest != ARCHIVE_SHA256:
        raise SystemExit(f'Archive checksum mismatch: {args.archive}')
    counts = defaultdict(Counter)
    hits = []
    excluded = []
    with subprocess.Popen(['zstd', '-dc', '--', str(args.archive)], stdout=subprocess.PIPE) as decoder:
        with tarfile.open(fileobj=decoder.stdout, mode='r|', bufsize=1 << 20) as archive:
            for member in archive:
                if not (member.isfile() and member.name.startswith(PREFIX) and member.name.endswith('.smt2')):
                    continue
                family = member.name[len(PREFIX):].split('/', 1)[0]
                n = counts[family]
                n['archive_rows'] += 1
                if not in_scope(family, Path(member.name).name):
                    n['excluded'] += 1
                    continue
                n['in_scope'] += 1
                data = archive.extractfile(member).read()
                if b'Array' not in data or data.count(b'select') < 9:
                    n['prefilter_negative'] += 1
                    continue
                n['parsed'] += 1
                try:
                    runs, has_read = inspect(data)
                except ValueError as error:
                    n['parse_error'] += 1
                    excluded.append({'path': member.name, 'error': str(error)})
                    continue
                n['rows_with_run'] += bool(runs)
                n['rows_with_symbolic_read'] += has_read
                exposed = {arr: info for arr, info in runs.items() if info['read_sites']}
                if exposed:
                    n['exposed_rows'] += 1
                    n['strict_rows'] += any(info['store_free'] for info in exposed.values())
                    hits.append({'family': family, 'path': member.name, 'bytes': len(data),
                                 'sha256': hashlib.sha256(data).hexdigest(), 'arrays': exposed})
        decoder.stdout.close()
        if decoder.wait():
            raise SystemExit('zstd decompression failed')
    hits.sort(key=lambda h: (h['family'], h['bytes'], h['path']))
    representatives = {}
    for hit in hits:
        if any(info['store_free'] for info in hit['arrays'].values()):
            representatives.setdefault(hit['family'], hit['path'])
    print(json.dumps({'archive_sha256': digest, 'families': dict(sorted(counts.items())), 'matches': hits,
                      'strict_representatives': representatives, 'parse_errors': excluded}, indent=2))


if __name__ == '__main__':
    main()
