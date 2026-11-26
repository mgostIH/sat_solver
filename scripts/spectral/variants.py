# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy>=2", "scipy>=1.14", "pyamg>=5"]
# ///
"""Builds the order variants of a benchmark pool for the order experiments.

    uv run scripts/spectral/variants.py --pool DIR --hashes FILE --out DIR \
        --scramble BIN --seeds 2611 2612 --from-orig tumble rename:1 --from-scr spec rcm

For every GBD hash in FILE (one per line): `orig/<hash>.cnf` is the decompressed input,
`scr<seed>/<hash>.cnf` a `sat-scramble` copy, `<order>/<hash>.cnf` an order from
`order.py` applied to the original (`--from-orig`) or to the first seed's scrambled copy
(`--from-scr`), which has no access to the encoder's order. `--census` adds orders whose
statistics are recorded without writing a file. Statistics go to `<out>/stats.jsonl`.
Existing files are kept, so the command can be repeated with more orders.
"""

import argparse
import json
import lzma
import os
import subprocess
import sys
from concurrent.futures import ProcessPoolExecutor, as_completed
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from order import Reorderer  # noqa: E402


def one(task):
    args, name = task
    out = Path(args.out)
    records = []
    orig = out / "orig" / f"{name}.cnf"
    if not orig.exists():
        with lzma.open(Path(args.pool) / f"{name}.cnf.xz", "rb") as source:
            data = source.read()
        temporary = orig.with_suffix(".tmp")
        temporary.write_bytes(data)
        os.replace(temporary, orig)
    for seed in args.seeds:
        target = out / f"scr{seed}" / f"{name}.cnf"
        if not target.exists():
            temporary = target.with_suffix(".tmp")
            with open(temporary, "wb") as handle:
                subprocess.run([args.scramble, str(orig), f"seed={seed}", "flip=0"], stdout=handle, check=True)
            os.replace(temporary, target)
    plans = [(orig, args.from_orig, args.census_orig)]
    if args.seeds:
        plans.append((out / f"scr{args.seeds[0]}" / f"{name}.cnf", args.from_scr, args.census_scr))
    for source, written, counted in plans:
        todo = [o for o in written if not (out / o.replace(":", "") / f"{name}.cnf").exists()]
        if not todo and not counted:
            continue
        formula = Reorderer(source)
        for order in todo:
            target = out / order.replace(":", "") / f"{name}.cnf"
            temporary = target.with_suffix(".tmp")
            stats = formula.emit(order, temporary)
            os.replace(temporary, target)
            records.append(stats | {"hash": name, "source": source.parent.name, "written": True})
        for order in counted:
            stats = formula.emit(order, None)
            records.append(stats | {"hash": name, "source": source.parent.name, "written": False})
    return records


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--pool", required=True)
    parser.add_argument("--hashes", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--scramble", required=True)
    parser.add_argument("--seeds", type=int, nargs="*", default=[])
    parser.add_argument("--from-orig", nargs="*", default=[])
    parser.add_argument("--from-scr", nargs="*", default=[])
    parser.add_argument("--census-orig", nargs="*", default=[])
    parser.add_argument("--census-scr", nargs="*", default=[])
    parser.add_argument("--jobs", type=int, default=8)
    args = parser.parse_args()

    names = [line.strip() for line in open(args.hashes) if line.strip()]
    out = Path(args.out)
    directories = ["orig"] + [f"scr{seed}" for seed in args.seeds]
    directories += [order.replace(":", "") for order in args.from_orig + args.from_scr]
    for directory in directories:
        (out / directory).mkdir(parents=True, exist_ok=True)
    failures = 0
    with ProcessPoolExecutor(args.jobs) as pool, open(out / "stats.jsonl", "a") as log:
        futures = {pool.submit(one, (args, name)): name for name in names}
        # Completion order: one slow instance must not hold back the records of the others.
        for future in as_completed(futures):
            name = futures[future]
            try:
                for record in future.result():
                    log.write(json.dumps(record) + "\n")
                log.flush()
            except Exception as error:  # report and continue: one bad instance must not hide the rest
                failures += 1
                print(f"{name}: {type(error).__name__}: {error}", file=sys.stderr)
    print(f"{len(names) - failures} of {len(names)} instances done", file=sys.stderr)
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
