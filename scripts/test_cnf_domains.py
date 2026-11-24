"""Regression cases for signed domain discovery and proof-format-specific sequential premises."""

from io import BytesIO
from itertools import combinations
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from cnf_domains import discover
from cnf_evidence import Budget, Miss
from cnf_hint import arithmetic, clausal, validate


class SignedDomains(unittest.TestCase):
    def setUp(self):
        self.rows = [(1, 2, 3), (4, 5, 6), (7, 8, 9), (10, 11, 12)]
        self.groups = list(zip(*self.rows))
        self.hint = ([1, 2, 3, 4], self.groups, set())

    def test_failed_unrelated_row_does_not_hide_deficiency(self):
        pairs = [(-a, -b) for col in self.groups for a, b in combinations(col, 2)]
        cnf = [(13, 14, 15), (-13,), *self.rows, *pairs]
        w = validate(cnf, discover(cnf))
        self.assertEqual({w.ids[i] for i in w.rows}, {3, 4, 5, 6})
        self.assertEqual({len(row) for row in w.rows.values()}, {3})

    @unittest.skipUnless(os.getenv('VERIPB'), 'VERIPB not configured')
    def test_only_physical_binary_ids_enter_pb_chain(self):
        # Cell column (1,4,7,10); negative prefix phases ensure this is not
        # positional positive-only chain recognition. Other columns explicit.
        pairs = [(-a, -b) for col in self.groups[1:] for a, b in combinations(col, 2)]
        chain = [(-1, -13), (13, 14), (-4, 13), (-4, 14), (-14, -15), (-7, -14), (-7, -15), (-10, 15)]
        with tempfile.TemporaryDirectory() as tmp:
            for first, fast in [(chain[0], True), ((-1, -1, -13), False)]:
                cnf = [*self.rows, *pairs, first, *chain[1:]]
                w = validate(cnf, self.hint, flat=True)
                self.assertEqual(bool(w.chains), fast)
                if fast:
                    with self.assertRaisesRegex(Miss, 'pb-premises'):
                        clausal(w, cnf, 15, BytesIO(), Budget(10000, 'cap'))
                source, proof = Path(tmp)/'in.cnf', Path(tmp)/'out.pbp'
                source.write_text(f'p cnf 15 {len(cnf)}\n' + ''.join(' '.join(map(str, (*row, 0)))+'\n' for row in cnf))
                with proof.open('wb') as out:
                    arithmetic(w, cnf, out)
                verified = subprocess.run([os.environ['VERIPB'], '--cnf', source, proof], capture_output=True, timeout=10)
                self.assertEqual(verified.returncode, 0, verified.stderr)
                self.assertIn(b's VERIFIED UNSATISFIABLE', verified.stdout.splitlines())


if __name__ == '__main__':
    unittest.main()
