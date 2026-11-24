#!/usr/bin/env python3
"""Integration cases for typed-check.py; UNSAT cases use the pinned local tools."""

import hashlib
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest


CHECK = Path(__file__).with_name('typed-check.py')
BV = '''(set-logic QF_BV)
(declare-fun x () (_ BitVec 8))
(declare-const unused Bool)
(assert (= x #x2a))
(check-sat)
(exit)
'''
X = '(define-fun x () (_ BitVec 8) #x2a)'
UNUSED = '(define-fun unused () Bool false)'
ABV = '''(set-logic QF_ABV)
(declare-const A (Array (_ BitVec 2) (_ BitVec 8)))
(assert (= (select A #b00) #x23))
(assert (= (select A #b01) #x78))
(check-sat)
'''


def model(*bindings):
    return 'sat\n(\n' + '\n'.join(bindings) + '\n)\n'


class TypedCheckTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def invoke(self, source, witness=None, *, reject_at=None, reason=None, extra=()):
        source_path = self.root / 'source.smt2'
        source_path.write_text(source)
        mode = 'unsat' if witness is None else 'sat'
        command = [sys.executable, str(CHECK), mode, str(source_path)]
        if witness is not None:
            model_path = self.root / 'bitwuzla.stdout'
            model_path.write_text(witness)
            command.append(str(model_path))
        process = subprocess.run(command + list(extra), capture_output=True, text=True, timeout=120)
        self.assertEqual(process.returncode, int(reject_at is not None), process.stdout + process.stderr)
        result = json.loads(process.stdout)
        self.assertIn('parse_source', result['timings_s'])
        self.assertEqual(result['timings_s'].keys(), result['cpu_s'].keys())
        if reject_at is not None:
            self.assertEqual(result['status'], 'rejected', result)
            self.assertEqual(result['stage'], reject_at, result)
            if reason is not None:
                self.assertIn(reason, result['reason'])
        else:
            self.assertEqual(result['status'], 'source_sat_verified' if mode == 'sat' else 'clausal_unsat_verified')
        return result

    def test_scalar_and_unused_binding(self):
        self.assertEqual(self.invoke(BV, model(X, UNUSED))['model_values'], 2)

    def test_macro_and_quoted_symbol(self):
        source = '''(set-logic QF_BV)
(set-info :source "quoted ""comment; ()""")
(declare-fun |x; (query)| () (_ BitVec 8))
(define-fun next ((x (_ BitVec 8))) (_ BitVec 8) (bvadd x #x01))
(assert (= (next |x; (query)|) #x2b))
(check-sat)
(get-model)
'''
        self.invoke(source, model(X.replace(' x ', ' |x; (query)| ')))

    def test_ground_let_and_explicit_missing_values(self):
        let_value = X.replace('#x2a', '(let ((folded #x2a)) folded)')
        self.invoke(BV, model(let_value, UNUSED))
        result = self.invoke(BV, model(), reject_at='parse_model', reason='missing model value')
        self.assertEqual(result['failure_kind'], 'model_incomplete')
        self.assertEqual(result['missing_model_values'], 2)

    def test_array_default_and_overwritten_store(self):
        definition = '''(define-fun A () (Array (_ BitVec 2) (_ BitVec 8))
            (let ((base ((as const (Array (_ BitVec 2) (_ BitVec 8))) #x23)))
                (store (store base #b01 #x56) #b01 #x78)))'''
        self.invoke(ABV, model(definition))
        self.invoke(ABV, model(definition.replace('#x23', '#x00')), reject_at='evaluate', reason='assertion 1')
        self.invoke(ABV, model(definition.replace('#x78', '#x56')), reject_at='evaluate', reason='assertion 2')

    def test_reject_incomplete_spurious_and_false_witnesses(self):
        cases = [
            (model(UNUSED), 'parse_model', 'missing model value'),
            (model(X), 'parse_model', 'missing model value'),
            (model(X, UNUSED, X), 'parse_model', 'duplicate model value'),
            (model(X, UNUSED, X.replace(' x ', ' stranger ')), 'parse_model', 'extra'),
            (model(X.replace('BitVec 8', 'BitVec 16'), UNUSED), 'parse_model', 'wrong model sort'),
            (model(X.replace('#x2a', '#x2b'), UNUSED), 'evaluate', 'assertion 1'),
            (model(X.replace('#x2a', '(ite unused #x2a #x00)'), UNUSED), 'parse_model', 'unknown constant'),
            (model(X, UNUSED) + 'unknown\n', 'parse_model', 'exactly one sat status'),
            ('unsat\n', 'parse_model', 'exactly one sat status'),
        ]
        for witness, stage, reason in cases:
            with self.subTest(witness=witness):
                self.invoke(BV, witness, reject_at=stage, reason=reason)

    def test_reject_incremental_and_unsupported_queries(self):
        for query in ['(push 1)\n(check-sat)', '(check-sat-assuming (unused))',
                      '(check-sat)\n(check-sat)', '(check-sat)\n(assert unused)',
                      '(check-sat)\n(get-value (x))', '(reset)\n(check-sat)', '']:
            with self.subTest(query=query):
                self.invoke(BV.replace('(check-sat)\n(exit)', query), model(X, UNUSED), reject_at='parse_source')
        self.invoke('(set-logic QF_UFBV)\n(check-sat)', model(), reject_at='parse_source', reason='logic')
        self.invoke('(declare-fun f ((_ BitVec 8)) Bool)\n(check-sat)', model(), reject_at='parse_source', reason='non-nullary')
        self.invoke('(assert (forall ((x Bool)) x))\n(check-sat)', model(), reject_at='parse_source', reason='quantifier')

    def test_replay_and_canonical_check(self):
        source = BV.replace('(check-sat)', '(assert (= (bvadd x #x01) #x2c))\n(check-sat)')
        artifacts = self.root / 'evidence'
        result = self.invoke(source, extra=('--artifacts', str(artifacts)))
        self.assertTrue((artifacts / 'proof.drat').is_file())
        self.assertGreaterEqual(result['cnf_clauses'], 1)
        self.assertIn('canonical_cnf_sha256', result)
        self.assertIn('proof_check', result['timings_s'])

    def test_exact_array_projection_with_nested_reads(self):
        result = self.invoke('''(set-logic QF_ABV)
(declare-const A (Array (_ BitVec 2) (_ BitVec 2)))
(declare-const B (Array (_ BitVec 2) (_ BitVec 2)))
(declare-const i (_ BitVec 2))
(declare-const j (_ BitVec 2))
(assert (= i j))
(assert (distinct (select A (select B i)) (select A (select B j))))
(check-sat)
''')
        self.assertEqual(result['array_read_links'], 2)

    def test_auxiliary_names_do_not_alias_source_symbols(self):
        self.invoke('''(set-logic QF_ABV)
(declare-const A (Array (_ BitVec 2) (_ BitVec 8)))
(declare-const |evidence_read!0| (_ BitVec 8))
(declare-const |k!0| Bool)
(declare-const |k!1| Bool)
(assert (= |evidence_read!0| #x00))
(assert (= (select A #b00) #x01))
(assert |k!0|)
(assert (not |k!1|))
(check-sat)
''', reject_at='kissat', reason='exit 10')

    def test_bare_carriage_return_does_not_end_comment(self):
        source = '(set-logic QF_BV)\n; comment\r(assert false)\n(check-sat)\n'
        self.assertEqual(self.invoke(source, model())['assertions'], 0)
        self.invoke(source, reject_at='kissat', reason='exit 10')
        self.invoke(source, 'sat\n; comment\r()\n', reject_at='parse_model', reason='exactly one sat')

    def test_reject_satisfiable_cnf_and_residual_array_equality(self):
        self.invoke(BV, reject_at='kissat', reason='exit 10')
        self.invoke('''(set-logic QF_ABV)
(declare-const A (Array (_ BitVec 2) (_ BitVec 8)))
(declare-const B (Array (_ BitVec 2) (_ BitVec 8)))
(assert (= A B))
(check-sat)
''', reject_at='lower_to_cnf', reason='residual array expression')

    def test_reject_unpinned_executable(self):
        fake = self.root / 'kissat'
        fake.write_text('#!/bin/sh\nexit 20\n')
        self.invoke(BV, reject_at='pin_tools', reason='unpinned kissat', extra=('--tool-dir', str(self.root)))

    def test_combined_ledger_sha_resolution_and_reuse(self):
        ledger = self.root / 'runs.jsonl'
        raw = self.root / 'raw'
        roots, records = [], []
        timed = raw / 'snapshots'
        timed.mkdir(parents=True)
        for value in ('#x2a', '#x2b'):
            source = BV.replace('#x2a', value)
            sha = hashlib.sha256(source.encode()).hexdigest()
            root, out = self.root / value, raw / sha
            root.mkdir()
            out.mkdir(parents=True)
            (root / 'same.smt2').write_text(source)
            timed_source = timed / (sha + '.smt2')
            timed_source.write_text(source)
            roots.append(root)
            for arm in ('z3', 'cvc5'):
                text = model(X.replace('#x2a', value), UNUSED)
                (out / f'{arm}.stdout').write_text(text)
                records.append(dict(split='discovery', source=value, path='same.smt2', sha256=sha, arm=arm,
                                    status='sat_unchecked', stdout_sha256=hashlib.sha256(text.encode()).hexdigest()))
                if arm == 'cvc5':
                    records[-1].update(private_snapshots=True, command=['cvc5', str(timed_source)])
        ledger.write_text(''.join(json.dumps(row) + '\n' for row in records))
        receipts = self.root / 'receipts.jsonl'
        command = [sys.executable, str(CHECK.with_name('typed-check-evidence.py')), '--out', receipts]
        for root in roots:
            command += ['--panel', ledger, root, raw]
        process = subprocess.run(command, capture_output=True, text=True, timeout=60)
        self.assertEqual(process.returncode, 0, process.stderr)
        rows = [json.loads(line) for line in receipts.read_text().splitlines()]
        self.assertEqual([row['check']['status'] for row in rows], ['source_sat_verified'] * 4)
        self.assertEqual([row['reused'] for row in rows], [False, True, False, True])

    def test_capture_replacement_and_unbound_receipt_never_pass(self):
        driver = runpy.run_path(str(CHECK.with_name('typed-check-evidence.py')))
        path, directory = self.root / 'captured.stdout', self.root / 'snapshots'
        directory.mkdir()
        original = model(X, UNUSED).encode()
        expected = hashlib.sha256(original).hexdigest()
        path.write_bytes(original)
        snapshot = driver['snapshot'](path, expected, directory, '.stdout')
        path.write_bytes(original + b'; changed live file\n')
        self.assertEqual(snapshot.read_bytes(), original)
        with self.assertRaisesRegex(ValueError, 'SHA-256 mismatch'):
            driver['snapshot'](path, expected, directory, '.stdout')
        with self.assertRaisesRegex(ValueError, 'missing or invalid captured SHA-256'):
            driver['snapshot'](path, None, directory, '.stdout')
        fifo = self.root / 'fifo'
        os.mkfifo(fifo)
        with self.assertRaisesRegex(ValueError, 'not a regular file'):
            driver['snapshot'](fifo, expected, directory, '.stdout')
        current = {'status': 'source_sat_verified', 'source_sha256': 'source', 'model_sha256': 'model',
                   'checker_sha256': 'checker', 'supervisor_sha256': 'watchdog', 'z3_library_sha256': '0' * 64}
        bind = driver['bind_receipt']
        for kind in ('source_sha256', 'model_sha256', 'checker_sha256', 'supervisor_sha256', 'z3_library_sha256'):
            mismatch = {**current, kind: 'different'}
            self.assertEqual(bind(mismatch, 0, 'sat', 'source', 'model', 'checker', 'watchdog', None, '0' * 64)['status'],
                             'evidence_inconclusive')
        self.assertEqual(bind(current, 1, 'sat', 'source', 'model', 'checker', 'watchdog', None, '0' * 64)['status'],
                         'evidence_inconclusive')


if __name__ == '__main__':
    unittest.main()
