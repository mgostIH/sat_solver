# /// script
# requires-python = ">=3.11"
# ///
"""Regression checks for transfer CNF framing and scratch cleanup."""
import importlib.util
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import unittest

from hard_common import canonicalize, validate_sat


class HardCommonTests(unittest.TestCase):
    def test_multiline_clauses_and_relaxed_header(self):
        with tempfile.TemporaryDirectory() as d:
            source, output = Path(d) / 'input.cnf', Path(d) / 'canonical.cnf'
            source.write_text('c source\np cnf 1 2\n1 \n-1 0 2 0\n')
            self.assertEqual(canonicalize(source, output), [2, 2])
            self.assertEqual(output.read_text().splitlines()[1:], ['1 -1 0', '2 0'])

    def test_header_end_marker_and_opb_counts(self):
        spec = importlib.util.spec_from_file_location('hard_structure', Path(__file__).with_name('hard-structure.py'))
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        with tempfile.TemporaryDirectory() as d:
            source = Path(d) / 'input.cnf'
            canonical = Path(d) / 'canonical.cnf'
            output = Path(d) / 'output.opb'
            source.write_text('p\tcnf\t3\t4\n-1 -2 0\n-1 -3 0\n-2 -3 0\n1 2 3 0\n%\n0\n')
            canonicalize(source, canonical)
            self.assertEqual(len(list(module.clauses(source))), 4)
            module.opb(canonical, output, module.scan(canonical))
            self.assertEqual(output.read_text().splitlines()[0], '* #variable= 3 #constraint= 2')
            source.write_text('p cnf 1 1\n1\n')
            self.assertEqual(list(module.clauses(source)), [[1]])
            self.assertEqual(canonicalize(source, canonical), [1, 1])
            self.assertEqual(canonical.read_text().splitlines()[1:], ['1 0'])

    def test_opb_preserves_declared_domain_and_constant_conflict(self):
        spec = importlib.util.spec_from_file_location('hard_structure', Path(__file__).with_name('hard-structure.py'))
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        with tempfile.TemporaryDirectory() as d:
            source, output = Path(d) / 'input.cnf', Path(d) / 'output.opb'
            source.write_text('p cnf 4 1\n1 0\n')
            module.opb(source, output, module.scan(source))
            self.assertEqual(output.read_text().splitlines()[0], '* #variable= 4 #constraint= 1')
            source.write_text('p cnf 0 1\n0\n')
            module.opb(source, output, module.scan(source))
            self.assertEqual(output.read_text().splitlines(), ['* #variable= 0 #constraint= 1', '>= 1 ;'])

    def test_cadical_empty_formula_witness(self):
        root = Path(__file__).resolve().parent.parent
        if not (root / 'tools/bin/cadical').exists():
            self.skipTest('CaDiCaL not installed')
        with tempfile.TemporaryDirectory() as d:
            cnf = Path(d) / 'empty.cnf'
            cnf.write_text('p cnf 0 0\n')
            proc = subprocess.run(['uv', 'run', str(root / 'scripts/hard-reason.py'),
                                   'cadical-factor', str(cnf)], capture_output=True, text=True)
            self.assertEqual(proc.returncode, 10, proc.stderr)
            self.assertIn('v 0', proc.stdout)

    def test_empty_and_invalid_witnesses(self):
        with tempfile.TemporaryDirectory() as d:
            cnf = Path(d) / 'input.cnf'
            cnf.write_text('p cnf 0 0\n')
            validate_sat(cnf, 's SATISFIABLE\nv 0\n')
            cnf.write_text('p cnf 1 1\n1 0\n')
            with self.assertRaises(ValueError):
                validate_sat(cnf, 's SATISFIABLE\nv 0\n')

    def test_timeout_cleanup(self):
        script = ("import time\nfrom hard_common import scratch\n"
                  "with scratch() as p:\n print(p, flush=True)\n time.sleep(60)\n")
        env = dict(os.environ, PYTHONPATH=str(Path(__file__).resolve().parent))
        p = subprocess.Popen([sys.executable, '-c', script], stdout=subprocess.PIPE, text=True, env=env)
        path = Path(p.stdout.readline().strip())
        self.assertTrue(path.is_dir())
        p.send_signal(signal.SIGTERM)
        p.wait(timeout=5)
        p.stdout.close()
        self.assertFalse(path.exists())


if __name__ == '__main__':
    unittest.main()
