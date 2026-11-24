"""Serial end-to-end comparison; both proof checkers receive the same original input bytes."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
from time import monotonic


def run(command, seconds):
    start = monotonic()
    proc = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=seconds)
    return proc.returncode, monotonic() - start, proc.stdout.decode(errors='replace')


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('scratch', type=Path)
    ap.add_argument('veripb', type=Path)
    args = ap.parse_args()
    s = args.scratch
    x = s / 'linear/x3c'
    inputs = sorted((s / 'scratch/hall/panel').glob('chessboard*.cnf')) + sorted(x.glob('*/*.cnf'))
    if len(inputs) != 36:
        raise ValueError('need 18 registered boards and all 18 X3C files')
    root = Path(__file__).resolve().parents[2] / 'scripts'
    with (s / 'pb/service.jsonl').open('x') as out, tempfile.TemporaryDirectory(dir=s / 'pb') as stage:
        for i, source in enumerate(inputs):
            flags = [] if source.name.startswith('chessboard') else ['--linear']
            stop = source.name.startswith(('x3c-n81-', 'x3c-n162-'))
            for fmt in (('drat', 'pb') if i % 2 else ('pb', 'drat')):
                producer = root / ('cnf-pb.py' if fmt == 'pb' else 'cnf-mod3.py')
                proof = Path(stage) / fmt
                rc, gen, log = run(['uv', 'run', '--no-project', producer, *flags, source, proof], 5)
                rec = dict(input=str(source), sha256=digest(source), format=fmt, generate_s=gen, rc=rc)
                if stop:
                    if proof.exists() or rc != (2 if fmt == 'pb' else 0):
                        raise RuntimeError((source, log))
                    rec['result'] = 'abstain'
                else:
                    if rc != (0 if fmt == 'pb' else 20):
                        raise RuntimeError((source, log))
                    cmd = [args.veripb, '--cnf', source, proof] if fmt == 'pb' else [
                        s / 'bin/sat-bench', 'check-proof', '--timeout', '20', '--drat-trim', s / 'bin/drat-trim', source, proof]
                    status, check, receipt = run(cmd, 24)
                    success = 's VERIFIED UNSATISFIABLE' in receipt.splitlines() if fmt == 'pb' else receipt.splitlines()[-1] == 'verified'
                    rec.update(bytes=proof.stat().st_size, proof_sha256=digest(proof), check_s=check,
                               check_rc=status, result='verified' if success and status == 0 else 'not_verified', receipt=receipt)
                    proof.unlink()
                print(json.dumps(rec), file=out, flush=True)


if __name__ == '__main__':
    main()
