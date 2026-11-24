"""Tiny signed proof regressions. External integration: set SAT_BENCH, DRAT_TRIM and VERIPB."""

from itertools import combinations
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from cnf_evidence import Budget, Miss, staged_proof
from cnf_linear import find
from cnf_modular import component, emit


def all_but_one():
    choices = [-1, 2, -3, 4]
    rows = list(combinations(choices, 3))
    mutex = [(-a, -b) for a, b in combinations(choices, 2)]
    return rows, mutex


class Certificates(unittest.TestCase):
    def test_overlap_requires_the_fourth_original_row(self):
        rows, mutex = all_but_one()
        with self.assertRaisesRegex(Miss, 'no-closed'):
            component(rows + mutex, Budget(10000, 'limit'))
        support, _ = find(rows + mutex, Budget(10000, 'limit'))
        self.assertEqual({c for c, _ in support}, {tuple(sorted(c)) for c in rows})
        # Dropping any one ALO permits selecting its omitted edge. The same
        # original mutexes remain: a detector must not count the missing row.
        for i in range(4):
            with self.assertRaisesRegex(Miss, 'consistent'):
                find(rows[:i] + rows[i+1:] + mutex, Budget(10000, 'limit'))

    def test_clause_budget_never_publishes_a_partial_proof(self):
        rows, mutex = all_but_one()
        with tempfile.TemporaryDirectory() as d:
            dest = Path(d) / 'proof'
            with self.assertRaisesRegex(Miss, 'proof-step-cap'):
                with staged_proof(dest, '.test-') as stream:
                    emit(rows + mutex, 4, stream, linear=True, step_limit=2)
            self.assertEqual(list(Path(d).iterdir()), [])
            with self.assertRaises(FileExistsError):
                with staged_proof(dest, '.test-') as stream:
                    stream.write(b'candidate')
                    dest.write_bytes(b'leave this file alone')
            self.assertEqual(dest.read_bytes(), b'leave this file alone')

    @unittest.skipUnless(all(os.getenv(k) for k in ('SAT_BENCH', 'DRAT_TRIM', 'VERIPB')), 'external verifiers not configured')
    def test_signed_proofs_on_exact_source(self):
        root = Path(__file__).resolve().parent
        rows, mutex = all_but_one()
        with tempfile.TemporaryDirectory() as d:
            for i, clauses in enumerate((rows + mutex, [(-1,), (2,), (-1, 2), (1, -2)])):
                src = Path(d) / f'{i}.cnf'
                src.write_text(f'p cnf 4 {len(clauses)}\n' + ''.join(' '.join(map(str, (*c, 0))) + '\n' for c in clauses))
                for name in ('cnf-mod3.py', 'cnf-pb.py'):
                    artifact = Path(d) / f'proof{i}-{name}'
                    got = subprocess.run(['uv', 'run', '--no-project', root/name, '--linear', src, artifact], capture_output=True)
                    drat = name == 'cnf-mod3.py'
                    self.assertEqual(got.returncode, 20 if drat else 0, got.stderr)
                    cmd = ([os.environ['SAT_BENCH'], 'check-proof', '--timeout', '10', '--drat-trim', os.environ['DRAT_TRIM']]
                           if drat else [os.environ['VERIPB'], '--cnf'])
                    checked = subprocess.run([*cmd, src, artifact], capture_output=True, timeout=15)
                    self.assertEqual(checked.returncode, 0, checked.stderr)
                    self.assertIn(b'verified' if drat else b's VERIFIED UNSATISFIABLE', checked.stdout.splitlines())


if __name__ == '__main__':
    unittest.main()
