#!/usr/bin/env python3
"""Linux evidence watchdog: bounded output and reaped descendants, even across sessions."""

import argparse
import ctypes
import math
import os
from pathlib import Path
import selectors
import signal
import subprocess
import sys
import time


TIMED_OUT = 124
INFRASTRUCTURE = 125
OUTPUT_LIMIT = 126
CANCELLED = 130


class OutputLimit(Exception):
    pass


class Cancelled(Exception):
    pass


def subreaper():
    # Orphaned grandchildren reparent here instead of escaping cleanup to init.
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.prctl(36, 1, 0, 0, 0) != 0:  # PR_SET_CHILD_SUBREAPER
        code = ctypes.get_errno()
        raise OSError(code, os.strerror(code))
    signal.signal(signal.SIGCHLD, signal.SIG_DFL)
    return Path(f'/proc/self/task/{os.getpid()}/children')


def remaining(deadline, command):
    seconds = deadline - time.monotonic()
    if seconds <= 0:
        raise subprocess.TimeoutExpired(command, 0)
    return seconds


def relay(proc, deadline, max_bytes):
    with selectors.DefaultSelector() as events:
        events.register(proc.stdout, selectors.EVENT_READ, [sys.stdout.buffer, max_bytes])
        events.register(proc.stderr, selectors.EVENT_READ, [sys.stderr.buffer, max_bytes])
        while events.get_map():
            for key, _ in events.select(remaining(deadline, proc.args)):
                sink, budget = key.data
                chunk = os.read(key.fd, min(1 << 16, budget + 1))
                if not chunk:
                    events.unregister(key.fileobj)
                elif len(chunk) > budget:
                    raise OutputLimit
                else:
                    sink.write(chunk)
                    key.data[1] -= len(chunk)
    return proc.wait(timeout=remaining(deadline, proc.args))


def cleanup(children, proc):
    # Do not let a second cancellation interrupt the synchronous reap.
    for sig in (signal.SIGTERM, signal.SIGINT):
        signal.signal(sig, signal.SIG_IGN)
    if proc is not None:
        if proc.poll() is None:
            proc.kill()
        proc.wait()
    # Only this single-threaded supervisor waits on its direct children. A PID
    # read here cannot be reused until we reap it. Kill each successive set of
    # adoptees; ECHILD means there can be no hidden descendants left to adopt.
    while True:
        for pid in map(int, children.read_text().split()):
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        try:
            while os.waitpid(-1, os.WNOHANG)[0]:
                pass
        except ChildProcessError:
            return
        time.sleep(0.005)


def cancelled(_signum, _frame):
    raise Cancelled


def supervise(command, timeout, max_bytes):
    children, proc = subreaper(), None
    try:
        for sig in (signal.SIGTERM, signal.SIGINT):
            signal.signal(sig, cancelled)
        deadline = time.monotonic() + timeout
        pipe = subprocess.PIPE if max_bytes is not None else None
        proc = subprocess.Popen(command, stdout=pipe, stderr=pipe, start_new_session=True)
        rc = (proc.wait(timeout=remaining(deadline, command)) if max_bytes is None
              else relay(proc, deadline, max_bytes))
        return rc if rc >= 0 else 128 - rc
    except subprocess.TimeoutExpired:
        return TIMED_OUT
    except OutputLimit:
        return OUTPUT_LIMIT
    except Cancelled:
        return CANCELLED
    finally:
        cleanup(children, proc)
        if proc is not None:
            for stream in (proc.stdout, proc.stderr):
                if stream is not None:
                    stream.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--timeout', type=float, required=True)
    parser.add_argument('--max-output-bytes', type=int, help='separate cap on stdout and stderr')
    parser.add_argument('command', nargs=argparse.REMAINDER)
    args = parser.parse_args()
    if args.command[:1] == ['--']:
        args.command.pop(0)
    if (not math.isfinite(args.timeout) or args.timeout <= 0 or not args.command
            or (args.max_output_bytes is not None and args.max_output_bytes < 1)):
        parser.error('expected positive finite limits and a command')
    try:
        return supervise(args.command, args.timeout, args.max_output_bytes)
    except OSError as exc:
        print(f'evidence watchdog: {exc}', file=sys.stderr)
        return INFRASTRUCTURE


if __name__ == '__main__':
    raise SystemExit(main())
