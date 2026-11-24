#!/usr/bin/env python3
"""Materialize the pinned CNF-hour panel without cloning its upstream corpus."""

import argparse
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
import csv
import hashlib
import json
import lzma
from pathlib import Path
import re
import subprocess
import tempfile
from urllib.parse import quote
from urllib.request import urlopen


REPO = "lukehutch/SAT-benchmarks"
COMMIT = "b295c5ebddbc691788fdc356c44f7175599c6e0a"
TREE = "98c431ed39a8d830244b551bf05b913c46ac326e"
API = f"https://api.github.com/repos/{REPO}/git"
RAW = f"https://raw.githubusercontent.com/{REPO}/{COMMIT}"
PINS = Path(__file__).resolve().parents[1] / "docs/experiments/cnf-hour-panel-sources.tsv"
COPIES = ("orig", "s2601", "s2602")
SOURCE_SHA256 = "46d3a648a33d54e8447dfcd5ae61ce67d6ba1b06e10f089147e86e79461b50b1"
MANIFEST_SHA256 = {
    "discovery": "7ce24add1798c380450993e114db643aa90fcf3376ba77db744b442812566413",
    "transfer": "652d83b3885fc2a12466f3d0e679613466eb14efd6fc717ecc951172063a3129",
}
LABEL_MANIFEST_SHA256 = {
    "discovery": (
        "2cbd6010761f91b98533e4b9cfa109fb57651b444074b4ca932dd38410112dd9",
        "72811449afdc998be24454766caf194070b8a01d6b6a57599a6345665f0caf17",
        "b269b46ae9d3390db7d3c228d4eb7eb9219956e0c0e3e03a33794d841b1e7327",
    ),
    "transfer": (
        "0f11328c076c050861874b7177af98c059ce4f0cb1cf1c809839874469fe462c",
        "84933fa96026817713c666c590c78e631b9365429c0c5743f01d1585e516249e",
        "3a19e662302161eeb3d8424413302c6a505cce31d9d6675b6a2684155d78409d",
    ),
}


def get(url):
    with urlopen(url, timeout=40) as response:
        return response.read()


def require(condition, message):
    if not condition:
        raise ValueError(message)


def git_oid(kind, data):
    return hashlib.sha1(f"{kind} {len(data)}\0".encode() + data).hexdigest()


def source_tree():
    commit = json.loads(get(f"{API}/commits/{COMMIT}"))
    require(commit["sha"] == COMMIT and commit["tree"]["sha"] == TREE, "unexpected commit or root tree")
    recursive = json.loads(get(f"{API}/trees/{TREE}?recursive=1"))
    require(recursive["sha"] == TREE and not recursive["truncated"], "unexpected or truncated source tree")
    entries = {row["path"]: row for row in recursive["tree"]}
    require(len(entries) == len(recursive["tree"]), "duplicate source paths")
    children = defaultdict(list)
    for path, row in entries.items():
        parent, _, name = path.rpartition("/")
        children[parent].append((name.encode(), row))
    for parent, rows in children.items():
        # Git sorts tree entries as if directory names have a trailing slash.
        rows.sort(key=lambda pair: pair[0] + (b"/" if pair[1]["type"] == "tree" else b""))
        data = b"".join(
            row["mode"].lstrip("0").encode() + b" " + name + b"\0" + bytes.fromhex(row["sha"])
            for name, row in rows
        )
        require(git_oid("tree", data) == (entries[parent]["sha"] if parent else TREE), f"tree mismatch: {parent}")
    return entries


def verify_blob(path, oid, tree, size=None):
    hit = tree[path]
    require(hit["type"] == "blob" and hit["mode"] == "100644" and hit["sha"] == oid, f"unmatched blob pin: {path}")
    if size is not None:
        require(hit["size"] == size, f"tree size mismatch: {path}")
    return hit["size"]


def fetch_blob(path, oid, size):
    data = get(f"{RAW}/{quote(path)}")
    require(len(data) == size and git_oid("blob", data) == oid, f"downloaded blob mismatch: {path}")
    return data


def labels_for(collection, oid, tree):
    path = f"{collection}/expected.tsv"
    data = fetch_blob(path, oid, verify_blob(path, oid, tree))
    labels = {}
    for line in data.decode().splitlines():
        name, result = line.split("\t")
        require(name not in labels and result in {"SAT", "UNSAT", "UNKNOWN"}, f"invalid label row: {path}: {name}")
        labels[name] = result
    prefix = f"{collection}/cnf-orig/"
    native = {path.removeprefix(prefix).removesuffix(".xz") for path in tree if path.startswith(prefix) and path.endswith(".cnf.xz")}
    require(labels.keys() == native, f"expected.tsv does not cover exactly the native CNFs: {collection}")
    return labels


def dimensions(data):
    header = next(line.split() for line in data.splitlines() if line.startswith(b"p "))
    require(len(header) == 4 and header[:2] == [b"p", b"cnf"], "not a native DIMACS CNF header")
    return int(header[2]), int(header[3])


def materialize(row, stage, scramble):
    case, split, family, rank, path = (row[key] for key in ("id", "split", "family", "rank", "path"))
    compressed = fetch_blob(path, row["xz_git_blob"], int(row["xz_bytes"]))
    plain = lzma.decompress(compressed, format=lzma.FORMAT_XZ)
    variables, clauses = dimensions(plain)
    original = Path(split) / "orig" / f"{case}.cnf"
    (stage / original).write_bytes(plain)
    hashes = [hashlib.sha256(plain).hexdigest()]
    for copy in COPIES[1:]:
        output = stage / split / copy / f"{case}.cnf"
        with output.open("wb") as out:
            proc = subprocess.run([scramble, original, f"seed={copy[1:]}", "flip=0"], cwd=stage, stdout=out, stderr=subprocess.PIPE, check=True)
        require(not proc.stderr, f"{case}: {proc.stderr.decode(errors='replace').strip()}")
        data = output.read_bytes()
        require(dimensions(data) == (variables, clauses), f"{case}: changed DIMACS dimensions")
        hashes.append(hashlib.sha256(data).hexdigest())
    return {
        "hash": case, "split": split, "family": family, "rank": rank, "vars": variables, "clauses": clauses,
        **{f"{copy}_sha256": digest for copy, digest in zip(COPIES, hashes, strict=True)},
    }


def write_tsv(path, fields, rows):
    with path.open("x", newline="") as file:
        writer = csv.DictWriter(file, fields, delimiter="\t", lineterminator="\n", extrasaction="ignore")
        writer.writeheader()
        writer.writerows(rows)


def check_sha256(path, digest):
    with path.open("rb") as file:
        actual = hashlib.file_digest(file, "sha256").hexdigest()
    require(actual == digest, f"{path}: SHA-256 {actual} differs from pin {digest}")


def verify_panel(out, *, verify_files):
    registered = {}
    for split, digest in MANIFEST_SHA256.items():
        manifest = out / split / f"{split}.tsv"
        check_sha256(manifest, digest)
        for copy, label_digest in zip(COPIES, LABEL_MANIFEST_SHA256[split], strict=True):
            check_sha256(out / "private" / f"{split}-{copy}.tsv", label_digest)
        if not verify_files:
            continue
        with manifest.open(newline="") as file:
            rows = list(csv.DictReader(file, delimiter="\t"))
        for copy in COPIES:
            directory = out / split / copy
            expected = {directory / f"{row['hash']}.cnf": row[f"{copy}_sha256"] for row in rows}
            actual = {p for p in directory.rglob("*") if p.is_file() and p.name.endswith((".cnf", ".cnf.xz"))}
            require(actual == expected.keys(), f"{directory}: unexpected or missing CNF files")
            for path, digest in expected.items():
                check_sha256(path, digest)
                registered[split, copy, path.name] = digest
    return registered


def verify_runs(runs, registered):
    total = 0
    for path in runs:
        count = 0
        with path.open() as file:
            for number, line in enumerate(file, 1):
                instance = json.loads(line)["instance"]
                key = tuple(Path(instance["path"]).parts[-3:])
                expected = registered.get(key)
                require(expected is not None, f"{path}:{number}: unregistered panel case/order {key}")
                require(instance["sha256"] == expected, f"{path}:{number}: wrong input SHA-256 for {key}")
                count += 1
        require(count > 0, f"{path}: no run records")
        total += count
    print(f"Matched case, order and input SHA-256 in {total} records")


def generate(out, scramble):
    check_sha256(PINS, SOURCE_SHA256)
    trees = source_tree()
    with PINS.open(newline="") as file:
        rows = list(csv.DictReader(file, delimiter="\t"))
    ids = set()
    blobs = set()
    expected = {}
    for row in rows:
        case, split, path, oid = (row[key] for key in ("id", "split", "path", "xz_git_blob"))
        collection, fmt, _ = path.split("/")
        require(split in {"discovery", "transfer"} and re.fullmatch(rf"{split[0]}[0-9]{{2}}", case), f"invalid id/split: {case}")
        require(fmt == "cnf-orig" and path.endswith(".cnf.xz"), f"non-native input pin: {path}")
        require(case not in ids and oid not in blobs, f"duplicate case or blob: {path}")
        verify_blob(path, oid, trees, int(row["xz_bytes"]))
        ids.add(case)
        blobs.add(oid)
        pin = row["expected_git_blob"]
        require(expected.setdefault(collection, pin) == pin, f"conflicting expected.tsv pins: {collection}")

    out.mkdir(parents=True, exist_ok=True)
    splits = ("discovery", "transfer")
    children = (*splits, "private")
    require(not any((out / name).exists() for name in children), "panel already materialized; use a fresh output directory")
    with tempfile.TemporaryDirectory(prefix=".panel-", dir=out) as tmp, ThreadPoolExecutor(max_workers=8) as pool:
        stage = Path(tmp)
        for split in splits:
            for copy in COPIES:
                (stage / split / copy).mkdir(parents=True)
        (stage / "private").mkdir(mode=0o700)
        label_jobs = {collection: pool.submit(labels_for, collection, oid, trees) for collection, oid in expected.items()}
        jobs = [pool.submit(materialize, row, stage, scramble) for row in rows]
        labels = {collection: job.result() for collection, job in label_jobs.items()}
        variants = set()
        outputs = []
        for row, job in zip(rows, jobs, strict=True):
            metadata = job.result()
            for copy in COPIES:
                digest = metadata[f"{copy}_sha256"]
                require(digest not in variants, f"duplicate CNF bytes: {metadata['hash']} {copy}")
                variants.add(digest)
            collection, _, name = row["path"].split("/")
            outputs.append({**metadata, "result": labels[collection][name.removesuffix(".xz")]})
        for split in splits:
            members = [row for row in outputs if row["split"] == split]
            # Distinct manifest basenames are required by screen-compare --gate.
            fields = ["hash", "family", "rank", "vars", "clauses", *(f"{copy}_sha256" for copy in COPIES)]
            write_tsv(stage / split / f"{split}.tsv", fields, members)
            for copy in COPIES:
                write_tsv(stage / "private" / f"{split}-{copy}.tsv", ["hash", "sha256", "family", "result"],
                          ({**row, "sha256": row[f"{copy}_sha256"]} for row in members))
            print(f"{split}: {len(members)} originals, {len({row['family'] for row in members})} families, two scrambled copies")
        verify_panel(stage, verify_files=False)
        for name in children:
            (stage / name).rename(out / name)
    print(f"source {REPO}@{COMMIT}, root tree {TREE}; private statuses not printed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="scratch directory for the discovery and transfer panels")
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--scramble", type=Path, help="materialize the panel using this sat-scramble executable")
    mode.add_argument("--verify", action="store_true", help="check a materialized panel against published pins")
    parser.add_argument("--verify-runs", nargs="+", type=Path, metavar="JSONL",
                        help="with --verify, also match recorded panel case/order digests")
    args = parser.parse_args()
    if args.verify_runs and not args.verify:
        parser.error("--verify-runs requires --verify")
    if args.verify:
        registered = verify_panel(args.out.resolve(strict=True), verify_files=True)
        print("Verified discovery and transfer manifests and all 126 CNF files; private statuses not printed")
        if args.verify_runs:
            verify_runs(args.verify_runs, registered)
    else:
        generate(args.out.resolve(), args.scramble.resolve(strict=True))


if __name__ == "__main__":
    main()
