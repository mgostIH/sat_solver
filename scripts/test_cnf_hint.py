"""Hint converter regressions. Set SAT_BENCH, DRAT_TRIM and VERIPB for proof checks."""

from itertools import combinations, product
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from cnf_evidence import Budget, ROWS, VARIABLES
from cnf_hint import HINT_BYTES, UnitPropagation


CLI = Path(__file__).with_name('cnf-hint.py').resolve()
VERIFIERS = all(os.getenv(k) for k in ('SAT_BENCH', 'DRAT_TRIM', 'VERIPB'))


def rectangle():
    return [[[3*i + j] for j in (1, 2, 3)] for i in range(4)]


def problem(rows):
    """Full-row ALOs and cross-row exclusions only, including multi-choice cells."""
    demand = [tuple(x for cell in row for x in cell) for row in rows]
    groups = [tuple(dict.fromkeys(x for cell in column for x in cell)) for column in zip(*rows, strict=True)]
    exclusions = set()
    for column in zip(*rows, strict=True):
        for a, b in combinations(column, 2):
            for x, y in product(a, b):
                if abs(x) != abs(y):
                    exclusions.add(tuple(sorted((-x, -y))))
    return demand + sorted(exclusions), hint(range(1, len(rows)+1), groups)


def hint(ids, groups=(), refuted=()):
    rows = [f'c certificate clause {i}\n' for i in ids]
    rows.extend('c certificate group ' + ' '.join(map(str, (*g, 0))) + '\n' for g in groups)
    if refuted:
        rows.append('c certificate refuted ' + ' '.join(map(str, (*refuted, 0))) + '\n')
    return ''.join(rows).encode('ascii')


def dimacs(clauses, nvars=None):
    if nvars is None:
        nvars = max(abs(x) for c in clauses for x in c)
    return (f'p cnf {nvars} {len(clauses)}\n' + ''.join(' '.join(map(str, (*c, 0))) + '\n' for c in clauses)).encode('ascii')


class HintConverter(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix='cnf-hint-test-')
        self.addCleanup(scratch.cleanup)
        self.work = Path(scratch.name)

    def convert(self, clauses, certificate, *, pb=False, stdin=False, limit=None):
        formula = self.work/'source.cnf'
        formula.write_bytes(clauses if isinstance(clauses, bytes) else dimacs(clauses))
        proof = self.work/('proof.pbp' if pb else 'proof.drat')
        if stdin:
            origin = '-'
        else:
            origin = str(self.work/'source.hint')
            Path(origin).write_bytes(certificate)
        flags = ['--hint', origin, str(formula), str(proof)]
        if pb:
            flags.insert(0, '--pb')
        if limit is None:
            launch = [sys.executable, str(CLI)]
        else:
            # Exercise the real guarded writer and CLI staging after at least
            # one line was emitted. Only lower its keyword-default step limit.
            lower = (
                'import runpy, sys; from cnf_capacity import Proof; '
                'cli, steps = sys.argv[1:3]; '
                'Proof.__init__.__defaults__ = (int(steps), Proof.__init__.__defaults__[1]); '
                'sys.argv = [cli] + sys.argv[3:]; runpy.run_path(cli, run_name="__main__")'
            )
            launch = [sys.executable, '-c', lower, str(CLI), str(limit)]
        got = subprocess.run([*launch, *flags], input=certificate if stdin else None,
                             capture_output=True, timeout=10, cwd=CLI.parent)
        comments = [line for line in got.stdout.splitlines() if line.startswith(b'c hint {')]
        self.assertEqual(len(comments), 1, (got.stdout, got.stderr))
        return got, json.loads(comments[0][7:]), formula, proof

    def verified(self, clauses, certificate, *, pb=False, stdin=False, **expected):
        got, stats, formula, proof = self.convert(clauses, certificate, pb=pb, stdin=stdin)
        self.assertEqual(got.returncode, 0 if pb else 20, (got.stdout, got.stderr))
        self.assertIn(b'c hint-hit 1', got.stdout.splitlines())
        if pb:
            self.assertFalse(any(line.startswith(b's ') for line in got.stdout.splitlines()))
            cmd = [os.environ['VERIPB'], '--cnf']
            verdict = b's VERIFIED UNSATISFIABLE'
        else:
            self.assertIn(b's UNSATISFIABLE', got.stdout.splitlines())
            cmd = [os.environ['SAT_BENCH'], 'check-proof', '--timeout', '10', '--drat-trim', os.environ['DRAT_TRIM']]
            verdict = b'verified'
        looks = {key: stats.get(key) for key in expected}
        self.assertEqual(looks, expected, stats)
        self.assertGreater(stats['steps'], 0)
        content = proof.read_bytes()
        self.assertTrue(content)
        self.assertEqual(stats['bytes'], len(content))
        check = subprocess.run([*cmd, str(formula), str(proof)], capture_output=True, timeout=15)
        self.assertEqual(check.returncode, 0, (check.stdout, check.stderr))
        self.assertIn(verdict, check.stdout.splitlines())
        proof.unlink()
        return content

    def abstains(self, clauses, certificate, reason, *, pb=False, stdin=False, limit=None):
        got, stats, _, proof = self.convert(clauses, certificate, pb=pb, stdin=stdin, limit=limit)
        self.assertEqual(got.returncode, 2 if pb else 0, (got.stdout, got.stderr))
        self.assertEqual(stats.get('miss'), reason)
        self.assertIn(b'c hint-hit 0', got.stdout.splitlines())
        self.assertNotIn(b's UNSATISFIABLE', got.stdout.splitlines())
        if not pb:
            self.assertIn(b's UNKNOWN', got.stdout.splitlines())
        self.assertFalse(os.path.lexists(proof))
        self.assertEqual(list(self.work.glob('.hint-*')), [])
        self.assertEqual(list(self.work.glob('.mod3-*')), [])

    @unittest.skipUnless(VERIFIERS, 'external verifiers not configured')
    def test_double_cell_without_intra_cell_mutex(self):
        rows = rectangle()
        rows[0][0].append(13)
        cnf, support = problem(rows)
        self.assertNotIn((-13, -1), cnf)
        up = UnitPropagation(cnf, Budget(10000, 'fixture cap'))
        self.assertTrue(up.probe(1, 13))  # no local proof of the flat AMO premise
        self.verified(cnf, support, stdin=True, rows=4, holes=3, merged_cells=1,
                      derived=0, modular=0, units=0)
        self.abstains(cnf, support, 'unproved-exclusion', pb=True)

    @unittest.skipUnless(VERIFIERS, 'external verifiers not configured')
    def test_joint_only_rup_exclusion(self):
        cnf, support = problem(rectangle())
        cnf.remove((-4, -1))
        cnf.extend([(-1, -4, 13), (-1, -4, -13)])
        up = UnitPropagation(cnf, Budget(10000, 'fixture cap'))
        self.assertTrue(up.probe(1))
        self.assertNotIn(-4, up.truth)
        self.assertTrue(up.probe(4))
        self.assertNotIn(-1, up.truth)
        self.assertFalse(up.probe(1, 4))
        drat = self.verified(cnf, support, rows=4, holes=3, derived=1, merged_cells=0, modular=0)
        self.assertTrue({b'-1 -4 0', b'-4 -1 0'}.intersection(drat.splitlines()))
        pb = self.verified(cnf, support, pb=True, rows=4, holes=3, derived=1, merged_cells=0)
        self.assertTrue(any(term in pb for term in (b' rup 1 ~x1 1 ~x4 >= 1;', b' rup 1 ~x4 1 ~x1 >= 1;')))

    @unittest.skipUnless(VERIFIERS, 'external verifiers not configured')
    def test_complementary_choice_reification(self):
        rows = rectangle()
        rows[1][0][0] = -1
        cnf, support = problem(rows)
        drat = self.verified(cnf, support, rows=4, holes=3, derived=0, probes=0, merged_cells=0, modular=0)
        # Both signs of x1 must get their own original-domain-disjoint OR
        # variables, not be passed as aliases to the PHP contraction.
        additions = {tuple(map(int, line.split()[:-1])) for line in drat.splitlines()
                     if not line.startswith(b'd ') and len(line.split()) == 3}
        nvars = max(abs(x) for c in cnf for x in c)
        choices = {lit: {-v for v, atom in additions if v < -nvars and atom == lit and (-v, -lit) in additions}
                   for lit in (1, -1)}
        self.assertTrue(any(x != y for x in choices[1] for y in choices[-1]), choices)
        pb = self.verified(cnf, support, pb=True, rows=4, holes=3, derived=0, probes=0, merged_cells=0)
        self.assertTrue(any(term in pb for term in (b' rup 1 ~x1 1 x1 >= 1;', b' rup 1 x1 1 ~x1 >= 1;')))

    @unittest.skipUnless(VERIFIERS, 'external verifiers not configured')
    def test_noncontiguous_one_based_demands(self):
        rows = rectangle()
        cnf, _ = problem(rows)
        order = [4, 2, 5, 0, 6, 3, 7, 1, *range(8, len(cnf))]
        source = [cnf[i] for i in order]
        ids = [order.index(i) + 1 for i in range(4)]
        groups = zip(*([cell[0] for cell in row] for row in rows), strict=True)
        support = hint(ids, groups=groups)
        self.assertEqual(ids, [4, 8, 2, 6])
        for pb in (False, True):
            with self.subTest(pb=pb):
                self.verified(source, support, pb=pb, rows=4, holes=3, derived=0, modular=0)

    @unittest.skipUnless(VERIFIERS, 'external verifiers not configured')
    def test_refuted_and_root_conflict_branches(self):
        dead_row = [(1, 2), (-1, 3), (-1, -3), (-2, 4), (-2, -4)]
        root_conflict = [(1,), (-1, 2), (-2,)]
        strengthened, support = problem(rectangle())
        strengthened[0] += (13,)
        strengthened.append((-13,))
        for pb in (False, True):
            with self.subTest(case='empty-weakened-row', pb=pb):
                self.verified(dead_row, hint([1], refuted=(1, 2)), pb=pb,
                              rows=0, holes=0, units=2, derived=0, probes=2, modular=0)
            with self.subTest(case='original-root-conflict', pb=pb):
                self.verified(root_conflict, hint([1]), pb=pb,
                              rows=0, holes=0, units=0, derived=0, probes=0, modular=0)
            with self.subTest(case='original-root-unit-weakens-row', pb=pb):
                self.verified(strengthened, support, pb=pb,
                              rows=4, holes=3, units=1, derived=0, probes=0, modular=0)

    def test_sat_missing_mutex_and_shared_choice_are_not_certified(self):
        cnf, support = problem(rectangle())
        cnf.remove((-4, -1))  # Reuse the valid original hint on near-identical SAT bytes.
        rows = rectangle()
        rows[1][0][0] = 1
        shared_cnf, shared_support = problem(rows)
        for clauses, spec, model, reason in (
            (cnf, support, {1, 4, 8, 12}, 'unproved-exclusion'),
            (shared_cnf, shared_support, {1, 8, 12}, 'shared-or-uncovered-choice'),
        ):
            self.assertTrue(all(any((abs(x) in model) == (x > 0) for x in c) for c in clauses))
            for pb in (False, True):
                with self.subTest(reason=reason, pb=pb):
                    self.abstains(clauses, spec, reason, pb=pb)

    def test_corrupt_hint_is_not_a_premise(self):
        cnf = [(1, 2), (-1, -2)]
        cases = (
            (hint([1], refuted=(1, 2)), 'unproved-failed-literal'),
            (hint([1, 2], groups=((1, 2, -1, -2),)), 'unproved-exclusion'),
            (hint([1], groups=((1, 1, 2),)), 'duplicate-hint-literal'),
            (hint([1, 1]), 'missing-or-repeated-demand'),
            (b's UNSATISFIABLE\n', 'missing-or-repeated-demand'),
        )
        for raw, reason in cases:
            with self.subTest(reason=reason):
                self.abstains(cnf, raw, reason, stdin=True)

    def test_hint_lexical_and_capacity_guards(self):
        cnf = [(1, 2), (-1, -2)]
        for row in (b'clause 0', b'clause 3', b'clause +1', b'clause 00000000001',
                    b'group 1 2', b'group 1 0 2 0', b'refuted 3 0', b'unknown 1'):
            with self.subTest(row=row):
                self.abstains(cnf, b'c certificate ' + row + b'\n', 'bad-hint-record')
        self.abstains(cnf, b'#' * (HINT_BYTES + 1), 'hint-size-cap')
        self.abstains(cnf, b'c certificate clause 1\n' * (ROWS + 1), 'hint-graph-cap')
        self.abstains(dimacs(cnf, VARIABLES+1), hint([1]), 'input-cap')
        self.abstains(b'p cnf 2 1\n01 2 0\n', hint([1]), 'strict-dimacs')

    def test_mid_proof_cap_does_not_publish_prefix(self):
        cnf, support = problem(rectangle())
        self.abstains(cnf, support, 'proof-size-cap', limit=2)


if __name__ == '__main__':
    unittest.main()
