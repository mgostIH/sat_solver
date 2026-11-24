# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Run the frozen native range detector on the same published scope, without using solver verdicts."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import select
import shutil
import subprocess
import tarfile
import tempfile
import time

scope = runpy.run_path(str(Path(__file__).with_name('typed-program-exposure.py')))


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('archive', type=Path)
    ap.add_argument('solver', type=Path)
    ap.add_argument('out', type=Path)
    ap.add_argument('--jobs', type=int, choices=range(1, 14), default=1)
    args = ap.parse_args()
    with args.archive.open('rb') as f:
        if hashlib.file_digest(f, 'sha256').hexdigest() != scope['ARCHIVE_SHA256']:
            ap.error('archive pin mismatch')
    solver = args.solver.resolve(strict=True)
    with solver.open('rb') as f:
        sha = hashlib.file_digest(f, 'sha256').hexdigest()
    if sha != 'babfa873e9742117f92b570e1ae6bed050e7f52bd66eecccefc3dfb69fe5aadb':
        ap.error('expected the frozen detector, not the ordinary Bitwuzla binary')
    env = os.environ | {'TYPED_MEMORY_RANGES': '1'}

    def scan(pair):
        member, local = pair
        t = time.monotonic()
        with subprocess.Popen([solver, '--pp-only', local], stdout=subprocess.DEVNULL,
                              stderr=subprocess.PIPE, env=env) as proc:
            data = bytearray()
            state = 'timeout'
            reads = implications = None
            while (remaining := t + 5 - time.monotonic()) > 0:
                if not select.select([proc.stderr], [], [], remaining)[0]:
                    break
                chunk = os.read(proc.stderr.fileno(), 8192)
                if not chunk:
                    state = 'not_reached' if proc.wait() == 0 else 'error'
                    break
                data.extend(chunk)
                match = re.search(rb'^typed-memory reads=(\d+) implications=(\d+)\n', data, re.MULTILINE)
                if match:
                    reads, implications = map(int, match.groups())
                    state = 'completed'
                    break
            if proc.poll() is None:
                proc.kill()  # census stops at the marker; never ask for a SAT status
        return dict(path=member, solver_sha256=sha, state=state, reads=reads, implications=implications,
                    wall_s=time.monotonic() - t, diagnostic=bytes(data[:300]).decode(errors='replace') if state == 'error' else '')

    with tempfile.TemporaryDirectory(dir=args.out.parent) as scratch:
        inputs = []
        with subprocess.Popen(['zstd', '-dc', '--', args.archive], stdout=subprocess.PIPE) as decoder:
            with tarfile.open(fileobj=decoder.stdout, mode='r|', bufsize=1 << 20) as archive:
                for entry in archive:
                    if not entry.isfile() or not entry.name.startswith(scope['PREFIX']) or not entry.name.endswith('.smt2'):
                        continue
                    family = entry.name[len(scope['PREFIX']):].split('/', 1)[0]
                    if scope['in_scope'](family, Path(entry.name).name):
                        local = Path(scratch) / f'{len(inputs)}.smt2'
                        with local.open('xb') as dest:
                            shutil.copyfileobj(archive.extractfile(entry), dest)
                        inputs.append((entry.name, local))
            decoder.stdout.close()
            if decoder.wait() != 0:
                raise ValueError('archive decode failed')
        if len(inputs) != 692:
            raise ValueError('source filter differs from frozen 692-row cohort')
        with ThreadPoolExecutor(args.jobs) as pool, args.out.open('x') as out:
            for result in pool.map(scan, inputs):
                print(json.dumps(result), file=out)


if __name__ == '__main__':
    main()
