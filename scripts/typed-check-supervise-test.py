#!/usr/bin/env python3
"""Harmless tests for output caps, timeout and cancellation across session boundaries."""

from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest


WATCHDOG = Path(__file__).with_name('typed-check-supervise.py')


def command(code, *, seconds=2, cap=128, args=()):
    return [sys.executable, str(WATCHDOG), '--timeout', str(seconds), '--max-output-bytes', str(cap), '--',
            sys.executable, '-c', code, *args]


class WatchdogTest(unittest.TestCase):
    def test_stdout_and_stderr_limits(self):
        for fd in (1, 2):
            with self.subTest(fd=fd):
                for size, rc in ((128, 0), (129, 126)):
                    proc = subprocess.run(command(f'import os; os.write({fd}, b"x" * {size})'),
                                          capture_output=True, timeout=10)
                    self.assertEqual(proc.returncode, rc)
                    self.assertLessEqual(len(proc.stdout) + len(proc.stderr), 128)

    def test_reap_escaped_grandchild_after_timeout_or_cancel(self):
        script = '''import pathlib, subprocess, sys, time
p = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)'], start_new_session=True)
pathlib.Path(sys.argv[1]).write_text(str(p.pid))
time.sleep(60)
'''
        for should_cancel in (False, True):
            with self.subTest(cancel=should_cancel), tempfile.TemporaryDirectory() as temporary:
                receipt = Path(temporary) / 'pid'
                with subprocess.Popen(command(script, seconds=2, args=(str(receipt),)),
                                      stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
                    deadline = time.monotonic() + 1
                    while not receipt.exists() and time.monotonic() < deadline:
                        time.sleep(0.005)
                    self.assertTrue(receipt.exists())
                    if should_cancel:
                        proc.terminate()
                    proc.communicate(timeout=10)
                    self.assertEqual(proc.returncode, 130 if should_cancel else 124)
                self.assertFalse((Path('/proc') / receipt.read_text()).exists(), 'orphaned process survived')


if __name__ == '__main__':
    unittest.main()
