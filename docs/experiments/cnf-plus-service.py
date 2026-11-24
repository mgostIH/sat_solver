"""Compare frozen bridge evidence formats serially; proof files are temporary, not inputs to scoring."""

import argparse
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import tempfile
from time import monotonic


def measured(command, timeout):
    start = monotonic()
    try:
        p = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=timeout)
        return p.returncode, monotonic() - start, p.stdout.decode(errors='replace')
    except subprocess.TimeoutExpired:
        return None, monotonic() - start, 'external deadline'


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('study', type=Path)
    ap.add_argument('veripb', type=Path)
    ap.add_argument('current', type=Path)
    ap.add_argument('out', type=Path)
    args = ap.parse_args()
    h = args.study / 'hints'
    old = h / 'domains/pin/cnf-hint.py'
    inputs = sorted((h/'linked').glob('*.cnf')) + sorted((h/'signed').glob('*.cnf')) + sorted((h/'wide').glob('*.cnf'))
    if len(inputs) != 34:
        raise ValueError('expected 17 linked, 10 signed and seven development input orders')
    with args.out.open('x') as log, tempfile.TemporaryDirectory(dir=args.out.parent) as tmp:
        for i, f in enumerate(inputs):
            repeated = f.stem in ('php31x30-sequential', 'php65x64-sequential')
            flags = ['--discover'] if f.stem.startswith('php31x30-sequential-s') else ['--hint', f.with_suffix('.hint')]
            formats = ['pb']
            if f.stem in ('php31x30-sequential', 'php31x30-sequential-s4532'):
                formats.append('drat')
            for fmt in formats:
                for rep in range(3 if repeated and fmt == 'pb' else 1):
                    arms = [('old', old), ('new', args.current)]
                    if (i + rep) % 2:
                        arms.reverse()
                    for name, source in arms:
                        out = Path(tmp)/'result'
                        cmd = ['uv', 'run', '--no-project', source, *flags]
                        if fmt == 'pb':
                            cmd.append('--pb')
                        rc, gen, text = measured([*cmd, f, out], 5)
                        line = next((s[7:] for s in text.splitlines() if s.startswith('c hint {')), None)
                        r = dict(path=str(f), input_sha=sha256(f.read_bytes()).hexdigest(), arm=name, repeat=rep, fmt=fmt,
                                 returncode=rc, generator_s=gen, stats=json.loads(line) if line else {}, outcome='abstain')
                        if rc == (0 if fmt == 'pb' else 20) and out.is_file():
                            check = ([args.veripb, '--cnf', f, out] if fmt == 'pb' else
                                     [args.study/'bin/sat-bench','check-proof','--timeout','20','--drat-trim',args.study/'bin/drat-trim',f,out])
                            code, duration, message = measured(check, 25)
                            marker = 's VERIFIED UNSATISFIABLE' if fmt == 'pb' else 'verified'
                            r.update(bytes=out.stat().st_size, proof_sha=sha256(out.read_bytes()).hexdigest(), check_s=duration,
                                     checker=message, outcome='verified' if code == 0 and marker in message.splitlines() else 'not_verified')
                        elif rc != (2 if fmt == 'pb' else 0):
                            r.update(outcome='generator_failure', error=text)
                        out.unlink(missing_ok=True)
                        print(json.dumps(r),file=log,flush=True)


if __name__ == '__main__':
    main()
