#!/usr/bin/env python3
"""Integration tests with pinned cvc5, Ethos, and CPC rules."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


CPC = Path(__file__).with_name('typed-cpc.py')
SOURCE = '''(set-logic QF_BV)
(declare-fun x () (_ BitVec 16))
(declare-fun y () (_ BitVec 16))
(assert (not (= (bvadd x y) (bvadd y x))))
(check-sat)
'''
RAW = '''unsat
(
(declare-const y (_ BitVec 16))
(declare-const x (_ BitVec 16))
(define @t1 () (bvadd y x))
(define @t2 () (bvadd x y))
(define @t3 () (not (= @t2 @t1)))
(assume @p1 @t3)
(step @p2 :rule evaluate :args ((not true)))
(step @p3 :rule bv_poly_norm :args ((= @t1 @t2)))
(step @p4 :rule true_intro :premises (@p3))
(step @p5 :rule eq-symm :args (@t2 @t1))
(step @p6 :rule trans :premises (@p5 @p4))
(step @p7 :rule cong :premises (@p6) :args (@t3))
(step @p8 :rule trans :premises (@p7 @p2))
(step @p9 false :rule eq_resolve :premises (@p1 @p8))
)
'''


class CpcTest(unittest.TestCase):
    def invoke(self, *, source=SOURCE, raw=None, stage=None, reason=None, extra=()):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            src = root / 'input.smt2'
            src.write_text(source)
            command = [sys.executable, str(CPC), str(src)]
            if raw is not None:
                proof = root / 'raw'
                proof.write_text(raw)
                command += ['--raw-proof', str(proof)]
            proc = subprocess.run(command + list(extra), capture_output=True, text=True, timeout=30)
            self.assertEqual(proc.returncode, int(stage is not None), proc.stdout + proc.stderr)
            result = json.loads(proc.stdout)
            self.assertEqual(result['timings_s'].keys(), result['cpu_s'].keys())
            if stage is not None:
                self.assertEqual(result['status'], 'cpc_inconclusive')
                self.assertEqual(result['stage'], stage, result)
                if reason is not None:
                    self.assertIn(reason, result['reason'])
            else:
                self.assertEqual(result['status'], 'source_cpc_unsat_verified')
                self.assertIn('ethos_check', result['timings_s'])
            return result

    def test_generated_and_replayed_proof(self):
        self.assertIn('cvc5_proof', self.invoke()['timings_s'])
        self.assertNotIn('cvc5_proof', self.invoke(raw=RAW)['timings_s'])
        self.assertIn('--arrays-eager-lemmas', self.invoke(extra=('--eager-arrays',))['cvc5_options'])

    def test_wrong_source_is_rejected_by_ethos(self):
        # Same declarations and real proof, but the asserted formula is now true.
        self.invoke(raw=RAW, source=SOURCE.replace('(assert (not (= (bvadd x y) (bvadd y x))))', '(assert true)'),
                    stage='ethos_check')

    def test_empty_proof_and_nonfalse_step_do_not_pass(self):
        self.invoke(raw='unsat\n()\n', stage='bind_proof', reason='no proof steps')
        self.invoke(raw='unsat\n((step @p1 :rule evaluate :args ((not true))))\n', stage='ethos_check')

    def test_incomplete_not_certified(self):
        self.invoke(raw='unsat\n((step @p1 false :rule trust :args (false)))\n',
                    stage='ethos_check', reason='incomplete')

    def test_reject_non_reference_local_assumptions_and_unbalanced_scopes(self):
        cases = [
            ('(assume-push @p1 true) (assume @p2 false)', 'ordinary CPC assumption'),
            ('(step-pop @p1 :rule scope :premises (@p2))', 'without an open scope'),
            ('(assume-push @p1 true) (step @p2 :rule evaluate :args ((not true)))', 'unclosed CPC'),
        ]
        for body, reason in cases:
            with self.subTest(body=body):
                self.invoke(raw=f'unsat\n({body})\n', stage='bind_proof', reason=reason)

    def test_limit_and_redeclarations(self):
        self.invoke(raw=RAW, stage='bind_proof', reason='size cap', extra=('--max-proof-bytes', '32'))
        self.invoke(raw=RAW.replace('declare-const x (_ BitVec 16)', 'declare-const x (_ BitVec 8)'),
                    stage='bind_proof', reason='does not match')
        self.invoke(raw=RAW.replace('declare-const x ', 'declare-const extra '), stage='bind_proof', reason='does not match')


if __name__ == '__main__':
    unittest.main()
