# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy>=2", "scipy>=1.14", "pyamg>=5"]
# ///
"""Writes initial decision orders by occurrence count for `sat-solver --order-file`.

    uv run scripts/spectral/degree_order.py --variants DIR --hashes FILE --out DIR

For each hash: `<hash>.deg.order` lists the variables of `DIR/<hash>.cnf` by ascending number
of clauses they occur in (the most frequent variable last, so it is decided first), and
`<hash>.degrev.order` the reverse. Ties keep index order, which is random in a scrambled copy.
"""

import argparse
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from order import read_cnf  # noqa: E402


def one(task):
    source, out, name = task
    num_vars, lits, _ = read_cnf(Path(source) / f"{name}.cnf")
    count = np.bincount(np.abs(lits) - 1, minlength=num_vars)
    ascending = np.argsort(count, kind="stable") + 1
    Path(out, f"{name}.deg.order").write_text(" ".join(map(str, ascending.tolist())) + "\n")
    Path(out, f"{name}.degrev.order").write_text(" ".join(map(str, ascending[::-1].tolist())) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--variants", required=True)
    parser.add_argument("--hashes", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--jobs", type=int, default=6)
    args = parser.parse_args()
    names = [line.strip() for line in open(args.hashes) if line.strip()]
    with ProcessPoolExecutor(args.jobs) as pool:
        list(pool.map(one, [(args.variants, args.out, name) for name in names]))


if __name__ == "__main__":
    main()
