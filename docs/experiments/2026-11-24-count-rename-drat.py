#!/usr/bin/env python3
"""Check constructive DRAT on the exact renamed CNFs from the count matrix."""

import argparse
import hashlib
import json
from pathlib import Path
import random
import runpy
import subprocess


HERE = Path(__file__).resolve().parent


def rows(name):
    return [json.loads(line) for line in (HERE / f'2026-11-24-count-{name}.jsonl').read_text().splitlines()]


def sha(path):
    with path.open('rb') as source:
        return hashlib.file_digest(source, 'sha256').hexdigest()


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for key in ('original_cnfs', 'original_proofs', 'renamed_cnfs', 'out', 'bench', 'drat_trim'):
        p.add_argument(key, type=Path)
    a = p.parse_args()
    a.out.mkdir(parents=True, exist_ok=False)
    cert = runpy.run_path(str(HERE / '2026-11-24-count-certificate.py'))
    require, read_cnf = cert['require'], cert['read_cnf']
    original = {r['case']: r for r in rows('original-checks') if r['kind'] == 'direct_drat_check'}
    copies = {(r['original'], r['rename_seed']): r for r in rows('matrix')
              if r['kind'] == 'translation' and r['rename_seed'] is not None}
    expected = [(case, seed) for case in ('116bae11', '50d081a4') for seed in range(6101, 6106)]
    require(set(copies) == set(expected), 'unexpected renamed cohort')
    for case, seed in expected:
        copy = copies[case, seed]
        renamed = a.renamed_cnfs / f'{copy["case"]}.cnf'
        source = a.original_cnfs / f'{case}.cnf'
        source_proof = a.original_proofs / f'{case}.drat'
        require(sha(source) == original[case]['input_sha256'], 'original CNF does not match receipt')
        require(sha(source_proof) == original[case]['proof_sha256'], 'original proof does not match receipt')
        require(sha(renamed) == copy['cnf_sha256'], 'renamed CNF does not match matrix')
        nvars, clauses = read_cnf(source)
        deck = list(range(1, nvars + 1))
        random.Random(seed).shuffle(deck)

        def rename(lit):
            var = abs(lit)
            if var > nvars:
                return lit  # Fresh proof variable; original-domain permutation fixes it.
            return deck[var - 1] if lit > 0 else -deck[var - 1]

        require(read_cnf(renamed) == (nvars, [tuple(map(rename, c)) for c in clauses]),
                'mapped original clauses do not match renamed CNF in exact order')
        proof = a.out / f'{copy["case"]}.drat'
        steps = 0
        with source_proof.open() as f, proof.open('w') as out:
            for line in f:
                lits = list(map(int, line.split()))  # Source receipts are addition-only text DRAT.
                require(lits and lits[-1] == 0 and 0 not in lits[:-1], 'malformed proof clause')
                # Replacing literals in place preserves the first (RAT pivot) position.
                out.write(' '.join(map(str, (*map(rename, lits[:-1]), 0))) + '\n')
                steps += 1
        require(steps == original[case]['proof_steps'], 'proof step count changed')
        command = [a.bench, 'check-proof', '--timeout', '30', '--drat-trim', a.drat_trim, renamed, proof]
        checked = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=35)
        output = checked.stdout.splitlines()
        (a.out / f'{copy["case"]}.check.log').write_text(checked.stdout)
        check = next((json.loads(line) for line in output if line.startswith('{')), None)
        require(checked.returncode == 0 and check is not None and check['verified'] is True,
                f'canonical checker failed: {copy["case"]}')
        require('relaxed parsing: false' in output and f'canonical formula sha256={copy["cnf_sha256"]}' in output,
                'unexpected canonical input digest or parsing mode')
        print(json.dumps(dict(case=copy['case'], rename_seed=seed, input_sha256=copy['cnf_sha256'],
                              source_input_sha256=original[case]['input_sha256'],
                              source_proof_sha256=original[case]['proof_sha256'],
                              proof_sha256=sha(proof), proof_bytes=proof.stat().st_size, proof_steps=steps,
                              exact_clause_match=True, exit_code=checked.returncode, check=check),
                         separators=(',', ':')), flush=True)


if __name__ == '__main__':
    main()
