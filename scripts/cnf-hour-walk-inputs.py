#!/usr/bin/env python3
"""Extract fixed public SATLIB cohorts and generate mathematical transfer CNFs."""

import argparse
import hashlib
import re
import tarfile
from itertools import combinations
from pathlib import Path

ARCHIVES = {
    "uf250-1065": (16, "ebe9b90d674bfd4d3cc76ed048f144e2728b1758cb8aac157c7ce38bb1d1931d"),
    "uuf250-1065": (16, "1b6d59619e3c805947c5602703ff3190dfbfeff55d6cb62187838668b0fd4126"),
    "flat200-479": (12, "a27f57132377dc6be4fd11a938c78e6ec245e65fb33fa7a86579ef986c7c242b"),
    "QG": (None, "6b8153ace76d0c0f042ce061360ebd40cdf67429b1477ffbdac631c2e9cc4207"),
}


def sha(data):
    return hashlib.sha256(data).hexdigest()


def store(root, family, name, data, source, member_sha):
    target = root / family / name
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(data)
    print(f"{family}\t{name}\t{source}\t{member_sha}\t{sha(data)}")


def extract(archives, root):
    for family, (count, expected) in ARCHIVES.items():
        path = archives / f"{family}.tar.gz"
        if sha(path.read_bytes()) != expected:
            raise ValueError(f"archive digest mismatch: {path}")
        with tarfile.open(path) as archive:
            members = [m for m in archive.getmembers() if m.isfile() and m.name.endswith(".cnf")]
            if count is not None:
                members.sort(key=lambda m: int(re.search(r"-(\d+)\.cnf$", m.name)[1]))
            else:
                members.sort(key=lambda m: m.name)
            for member in members[:count]:
                with archive.extractfile(member) as handle:
                    raw = handle.read()
                data = re.split(rb"(?m)^[ \t]*%", raw, maxsplit=1)[0]
                store(root, family, Path(member.name).name, data, member.name, sha(raw))


def paired_clauses(variables, edges):
    clauses = [f"p cnf {variables} {2 * len(edges)}\n"]
    for edge in edges:
        for sign in (1, -1):
            clauses.append(" ".join(str(sign * var) for var in edge) + " 0\n")
    return "".join(clauses).encode()


def generate(root):
    for n in range(14, 19):
        index = {edge: i for i, edge in enumerate(combinations(range(n), 2), 1)}
        edges = [tuple(index[pair] for pair in combinations(vertices, 2))
                 for vertices in combinations(range(n), 4)]
        store(root, "ramsey-44", f"ramsey44-{n}.cnf", paired_clauses(len(index), edges), "generated", "-")
    for n in (155, 165, 175, 177, 178):
        edges = [(a, a + d, a + 2*d, a + 3*d, a + 4*d)
                 for d in range(1, (n-1)//4 + 1) for a in range(1, n - 4*d + 1)]
        store(root, "vdw-55", f"vdw55-{n}.cnf", paired_clauses(n, edges), "generated", "-")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archives", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    print("family\tinput\tsource_member\tmember_sha256\tinput_sha256")
    extract(args.archives, args.output)
    generate(args.output)


if __name__ == "__main__":
    main()
