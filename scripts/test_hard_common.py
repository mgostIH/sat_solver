# /// script
# requires-python = ">=3.11"
# ///
"""Regression checks for transfer CNF framing and scratch cleanup."""
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import unittest

from hard_common import canonicalize


class HardCommonTests(unittest.TestCase):
    def test_multiline_clauses_and_relaxed_header(self):
        with tempfile.TemporaryDirectory() as d:
            source, output = Path(d) / 'input.cnf', Path(d) / 'canonical.cnf'
            source.write_text('c source\np cnf 1 2\n1 \n-1 0 2 0\n')
            self.assertEqual(canonicalize(source, output), [2, 2])
            self.assertEqual(output.read_text().splitlines()[1:], ['1 -1 0', '2 0'])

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
