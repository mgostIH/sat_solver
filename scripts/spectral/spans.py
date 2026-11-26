# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy>=2", "scipy>=1.14", "pyamg>=5"]
# ///
"""Locality of each order variant: mean log2 clause span, read from the variant files.

    uv run scripts/spectral/spans.py --variants DIR --hashes FILE --out FILE.jsonl NAME...

One JSON line per hash with the mean log2 span (highest minus lowest variable index in a
clause, plus one) of every named variant directory, and of `tumble` (first-occurrence
numbering, what kissat uses internally) computed from the first named variant.
"""

import argparse
import json
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from order import mean_log_span, read_cnf, tumble_order  # noqa: E402


def one(task):
    root, names, name = task
    record = {"hash": name}
    for index, variant in enumerate(names):
        path = Path(root) / variant / f"{name}.cnf"
        if not path.exists():
            continue
        num_vars, lits, ptr = read_cnf(path)
        record["vars"] = num_vars
        record["clauses"] = len(ptr) - 1
        record[variant] = mean_log_span(np.arange(num_vars), lits, ptr)
        if index == 0:
            position = np.empty(num_vars, dtype=np.int64)
            position[tumble_order(num_vars, lits)] = np.arange(num_vars)
            record["tumble"] = mean_log_span(position, lits, ptr)
    return record


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--variants", required=True)
    parser.add_argument("--hashes", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--jobs", type=int, default=6)
    parser.add_argument("names", nargs="+")
    args = parser.parse_args()
    hashes = [line.strip() for line in open(args.hashes) if line.strip()]
    with ProcessPoolExecutor(args.jobs) as pool, open(args.out, "w") as out:
        for record in pool.map(one, [(args.variants, args.names, name) for name in hashes]):
            out.write(json.dumps(record) + "\n")


if __name__ == "__main__":
    main()
