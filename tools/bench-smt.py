#!/usr/bin/env python3
"""Run one warm sat-smt process and serial cold CLI comparisons; emit JSONL."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tarfile
import time


EXPERIMENTS = Path(__file__).resolve().parents[1] / "docs" / "experiments"
VERDICTS = {"sat", "unsat", "unknown"}
SMOKE = {
    "division_product": ("euclid_u_8.smt2", "mul_sat_16.smt2", "mul_shift_8.smt2"),
    "fp": ("sat_to_ubv_range_f32.smt2", "unsat_abs_not_negative_f32.smt2"),
    "generated_sat": ("divrem_00.smt2", "lookup_00.smt2"),
}


def queries_in(directory):
    return {path.name: path.read_bytes() for path in sorted(directory.glob("*.smt2"))}


def archive_queries(date_round, prefix):
    with tarfile.open(EXPERIMENTS / f"2026-12-05-sat-smt-{date_round}-queries.tar.gz") as archive:
        return {
            Path(member.name).name: archive.extractfile(member).read()
            for member in archive
            if member.isfile() and member.name.startswith(prefix + "/") and member.name.endswith(".smt2")
        }


def equiv_queries(path):
    # The committed equiv_suite emitter separates complete scripts with '; case NAME'.
    parts = path.read_bytes().split(b"; case ")
    if parts[0].strip():
        raise ValueError(f"unexpected text before first case in {path}")
    corpus = {}
    for part in parts[1:]:
        name, script = part.split(b"\n", 1)
        name = name.decode("ascii") + ".smt2"
        if Path(name).name != name or name in corpus:
            raise ValueError(f"invalid or repeated case name: {name!r}")
        corpus[name] = script
    return corpus


def mutate(script, before, after):
    if script.count(before) != 1:
        raise ValueError(f"mutation site changed: {before!r}")
    return script.replace(before, after)


def panel(args):
    corpus = equiv_queries(args.equiv_corpus) if args.equiv_corpus else queries_in(args.corpus)
    division = archive_queries("round3", "m1q")
    mutants = queries_in(args.mutants) if args.mutants else {}
    synthetic = {
        "signed_remainder_in_unsigned_identity.smt2": mutate(division["euclid_u_8.smt2"], b"bvurem", b"bvsrem"),
        "wrong_product_shift.smt2": mutate(
            division["mul_shift_8.smt2"], b"(bvmul a b) (_ bv3 8)", b"(bvmul a b) (_ bv2 8)"
        ),
    }
    if mutants.keys() & synthetic.keys():
        raise ValueError("custom mutant names overlap built-in mutants")
    families = {
        "corpus": corpus,
        "division_product": division,
        "fp": archive_queries("round3", "fpq"),
        "generated_sat": archive_queries("round4", "prop_sat"),
        "mutant": synthetic | mutants,
    }
    args.inputs_out.mkdir(parents=True)
    for family, queries in families.items():
        if not queries:
            raise ValueError(f"empty family: {family}")
        names = sorted(queries)
        if args.smoke and family != "mutant":
            if family == "corpus":
                names = ["branch-state.smt2", "thumb-single.smt2"] if args.equiv_corpus else names[:2]
            else:
                names = sorted(SMOKE[family])
        directory = args.inputs_out / family
        directory.mkdir()
        for name in names:
            path = directory / name
            path.write_bytes(queries[name])
            yield family, path, hashlib.sha256(queries[name]).hexdigest()


def cold_sample(command, timeout):
    start = time.perf_counter_ns()
    try:
        run = subprocess.run(command, capture_output=True, text=True, timeout=timeout, check=True)
    except subprocess.TimeoutExpired:
        return {"verdict": "timeout", "time_ns": time.perf_counter_ns() - start}
    elapsed = time.perf_counter_ns() - start
    answers = [line.strip() for line in run.stdout.splitlines() if line.strip() in VERDICTS]
    if len(answers) != 1:
        raise ValueError(f"expected one verdict from {command}: {run.stdout!r} {run.stderr!r}")
    return {"verdict": answers[0], "time_ns": elapsed}


def emit(row):
    print(json.dumps({"format": "sat-smt-bench-v1"} | row, sort_keys=True), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--warm", required=True, type=Path, help="built sat-cli example smt_warm")
    parser.add_argument("--cold", required=True, type=Path, help="built sat-solver CLI matching --warm")
    parser.add_argument("--r6", type=Path, help="optional Round 6 comparison sat-solver CLI")
    parser.add_argument("--z3", type=Path, help="optional Z3 CLI")
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--corpus", type=Path, help="directory of emitted, standalone single-check .smt2 obligations")
    source.add_argument("--equiv-corpus", type=Path, help="stdout of the custom_ir equiv_suite emitter")
    parser.add_argument("--mutants", type=Path, help="directory of additional satisfiable single-check mutant obligations")
    parser.add_argument("--inputs-out", required=True, type=Path, help="new directory for the exact measured obligations")
    parser.add_argument("--smoke", action="store_true", help="fixed small panel across all five families")
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--tick-limit", type=int, default=5_000_000, help="sat-smt work limit per check")
    parser.add_argument("--cold-timeout", type=float, default=10.0, help="cold wall timeout per sample, in seconds")
    args = parser.parse_args()
    if args.repeats < 1 or not 0 <= args.tick_limit < 2**64 or not 0 < args.cold_timeout < float("inf"):
        parser.error("repeats must be positive, tick-limit a u64, and cold-timeout positive and finite")

    cases = list(panel(args))
    binaries = {
        name: path.resolve()
        for name in ("warm", "cold", "r6", "z3")
        if (path := getattr(args, name)) is not None
    }
    emit({
        "kind": "run", "smoke": args.smoke, "repeats": args.repeats, "tick_limit": args.tick_limit,
        "cold_timeout_s": args.cold_timeout, "queries": len(cases),
        "binary_sha256": {name: hashlib.sha256(path.read_bytes()).hexdigest() for name, path in binaries.items()},
    })
    smt_args = ["--tick-limit", str(args.tick_limit)]
    warm = subprocess.run(
        [binaries["warm"], "--repeats", str(args.repeats), *smt_args, *(path for _, path, _ in cases)],
        check=True, stdout=subprocess.PIPE, text=True,
    )
    ok = True
    for (family, path, fingerprint), line in zip(cases, warm.stdout.splitlines(), strict=True):
        row = json.loads(line)
        if row.pop("obligation_sha256") != fingerprint:
            raise ValueError(f"warm obligation mismatch: {path}")
        answer = row["result"]["verdict"]
        cold = {
            name: [cold_sample([binary, *(["-smt2"] if name == "z3" else ["smt", *smt_args]), path],
                               args.cold_timeout) for _ in range(args.repeats)]
            for name, binary in binaries.items() if name != "warm"
        }
        current = {sample["verdict"] for sample in cold["cold"]} - {"timeout"}
        decided = {sample["verdict"] for samples in cold.values() for sample in samples} & {"sat", "unsat"}
        decided |= {answer} & {"sat", "unsat"}
        conflict = (len(decided) > 1 or bool(current - {answer})
                    or (family in {"mutant", "generated_sat"} and "unsat" in decided))
        emit({"kind": "query", "family": family, "file": path.name, "obligation_sha256": fingerprint,
              "warm": row, "cold": cold, "disagreement": conflict})
        ok &= not conflict
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
