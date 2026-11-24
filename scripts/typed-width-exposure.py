#!/usr/bin/env python3
"""Census direct equal-width signed-extension operands on source SMT remainder DAGs."""

import argparse
from collections import Counter, defaultdict
import csv
import hashlib
import json
from pathlib import Path
import re
import resource
import subprocess
import sys
import tarfile
import tempfile

ARCHIVE_SHA = 'c6b7010feac048f5ef6c455f7454de519cd07d7c4642da6a41465f92e3a8b560'
PREFIX = 'non-incremental/QF_BV/'
LIMIT_BYTES = 256 << 20
PARSER_WALL = 10


def parse_widths(path):
    import z3

    if z3.get_version_string() != '4.16.0':
        raise ValueError('expected Z3 4.16.0')
    roots = z3.parse_smt2_file(str(path))
    seen = set()
    shapes = Counter()
    todo = list(roots)
    while todo:
        expr = todo.pop()
        node_id = expr.get_id()
        if node_id in seen:
            continue
        seen.add(node_id)
        if not z3.is_app(expr):
            if z3.is_quantifier(expr):
                raise ValueError('quantifier or lambda in QF_BV input')
            continue
        args = expr.children()
        todo.extend(args)
        if expr.decl().kind() != z3.Z3_OP_BSREM or len(args) != 2:
            continue
        x, y = args
        if any(not z3.is_app(a) or a.decl().kind() != z3.Z3_OP_SIGN_EXT or a.num_args() != 1
               for a in args):
            continue
        n, w = x.arg(0).size(), expr.size()
        if 0 < n < w and y.arg(0).size() == n and x.size() == w and y.size() == w:
            shapes[f'{n}->{w}'] += 1
    return {'dag_nodes': len(seen), 'shapes': dict(sorted(shapes.items()))}


def worker(path):
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    resource.setrlimit(resource.RLIMIT_AS, (3 << 30, 3 << 30))
    resource.setrlimit(resource.RLIMIT_CPU, (8, 9))
    try:
        print(json.dumps(parse_widths(path)))
    except Exception as error:
        print(json.dumps({'parse_error': str(error)[:2048]}))


def exclusions(manifests):
    names = set()
    digests = set()
    for manifest in manifests:
        with manifest.open(newline='') as stream:
            for row in csv.DictReader(stream, delimiter='\t'):
                p = row['path']
                digests.add(row['sha256'])
                if p.startswith(PREFIX):
                    names.add(p)
                elif not p.startswith('non-incremental/'):
                    names.add(PREFIX + p)
    return names, digests


def inspect_worker(path):
    try:
        proc = subprocess.run([sys.executable, __file__, '--worker', str(path)],
                              capture_output=True, timeout=PARSER_WALL)
    except subprocess.TimeoutExpired:
        return 'timeout', {}
    if proc.returncode:
        return 'worker_error', {'exit': proc.returncode, 'error': proc.stderr[:2048].decode(errors='replace')}
    try:
        data = json.loads(proc.stdout)
    except ValueError:
        return 'worker_error', {'error': proc.stdout[:2048].decode(errors='replace')}
    if 'parse_error' in data:
        return 'parse_error', data
    return ('positive' if data['shapes'] else 'parsed_negative'), data


def scope_map(path):
    with path.open(newline='') as stream:
        return {row['family']: (row['lineage'], re.compile(row['member_regex']))
                for row in csv.DictReader(stream, delimiter='\t')}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('archive', type=Path)
    parser.add_argument('scope', type=Path)
    parser.add_argument('output', type=Path, help='new scratch directory for receipts and representatives')
    parser.add_argument('manifests', nargs='+', type=Path)
    args = parser.parse_args()
    excluded, excluded_digests = exclusions(args.manifests)
    scope = scope_map(args.scope)
    with args.archive.open('rb') as source:
        digest = hashlib.file_digest(source, 'sha256').hexdigest()
    if digest != ARCHIVE_SHA:
        raise SystemExit('Unexpected archive digest')
    args.output.mkdir(parents=True)
    representatives = {}
    counts = defaultdict(Counter)
    with tempfile.TemporaryDirectory(dir=args.output) as scratch, (args.output / 'candidates.jsonl').open('x') as log:
        path = Path(scratch) / 'input.smt2'
        with subprocess.Popen(['zstd', '-dc', '--', str(args.archive)], stdout=subprocess.PIPE) as decoder:
            with tarfile.open(fileobj=decoder.stdout, mode='r|', bufsize=1 << 20) as archive:
                for member in archive:
                    name = member.name
                    if not (member.isfile() and name.startswith(PREFIX) and name.endswith('.smt2')):
                        continue
                    family, relative = name[len(PREFIX):].split('/', 1)
                    n = counts[family]
                    n['archive_rows'] += 1
                    if name in excluded:
                        n['panel_excluded'] += 1
                    elif family not in scope or not scope[family][1].fullmatch(relative):
                        n['scope_excluded'] += 1
                    else:
                        n['in_scope'] += 1
                        if member.size > LIMIT_BYTES:
                            n['size_censored'] += 1
                            print(json.dumps({'path': name, 'bytes': member.size, 'status': 'size_censored'}),
                                  file=log, flush=True)
                            continue
                        data = archive.extractfile(member).read()
                        sha = hashlib.sha256(data).hexdigest()
                        if sha in excluded_digests:
                            n['in_scope'] -= 1
                            n['panel_excluded'] += 1
                            continue
                        if b'bvsrem' not in data or b'sign_extend' not in data:
                            n['lexical_negative'] += 1
                            continue
                        n['lexical_candidates'] += 1
                        path.write_bytes(data)
                        status, stats = inspect_worker(path)
                        n[status] += 1
                        lineage = scope[family][0]
                        receipt = {'path': name, 'family': family, 'lineage': lineage, 'bytes': len(data),
                                   'sha256': sha, 'status': status, **stats}
                        print(json.dumps(receipt), file=log, flush=True)
                        if status == 'positive':
                            n['matched_nodes'] += sum(stats['shapes'].values())
                            old = representatives.get(lineage)
                            if old is None or (len(data), name) < (old['bytes'], old['path']):
                                if old is not None:
                                    (args.output / old['path']).unlink()
                                dest = args.output / name
                                dest.parent.mkdir(parents=True, exist_ok=True)
                                dest.write_bytes(data)
                                representatives[lineage] = receipt
            decoder.stdout.close()
            if decoder.wait():
                raise SystemExit('zstd decompression failed')
    print(json.dumps({'archive_sha256': digest, 'families': dict(sorted(counts.items())),
                      'representatives': dict(sorted(representatives.items()))}, indent=2))


if __name__ == '__main__':
    if len(sys.argv) == 3 and sys.argv[1] == '--worker':
        worker(sys.argv[2])
    else:
        main()
