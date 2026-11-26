# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy>=2", "scipy>=1.14"]
# ///
"""Scores sign patterns of a signed embedding as initial phases (note S4).

    uv run scripts/spectral/phases.py CNF --model SOLVER_OUTPUT --out FILE.jsonl

The signed variable graph: under the uniform distribution over the 2^k - 1 assignments that
satisfy a clause of k literals, literal signs s_i give E[x_i] = s_i / (2^k - 1) and
E[x_i x_j] = -s_i s_j / (2^k - 1). Summed over clauses these are a field h (the
Jeroslow-Wang polarity with weight 1/(2^k - 1)) and a coupling matrix J. Clauses of more
than 12 literals contribute to the field only.

Candidates, each a full assignment:

    false, true   constant phases (the solver starts from all-false)
    jw            sign(h)
    top           sign of the top eigenvector of D^-1/2 J D^-1/2, better of the two signs
    lowpass16     sign of D^-1/2 V V^T D^-1/2 h with V the 16 top eigenvectors: the scaled
                  field projected on them
    propagate     sign of the fixed point x = D^-1 (h + 0.9 J x), that is
                  D^-1/2 (I - 0.9 S)^-1 D^-1/2 h with S = D^-1/2 J D^-1/2 and D the absolute
                  row sums of J: the field spread over the whole signed graph by conjugate
                  gradients, no eigenvectors. A variable without couplings keeps sign(h)
    family256     best of 256 patterns sign(Z theta + h') with Z the 16 top eigenvectors and
                  theta random: the "search in spectral space" family, as a lower bound on
                  what a search over theta could find

For each: the share of clauses falsified, and the share of variables that agree with the
model in SOLVER_OUTPUT (the `v` lines of one solver run; models are not unique).
"""

import argparse
import json
import sys
import time
from pathlib import Path

import numpy as np
import scipy.sparse as sp
from scipy.sparse.linalg import cg, eigsh

sys.path.insert(0, str(Path(__file__).parent))
from order import clause_reduce, read_cnf  # noqa: E402


def signed_graph(num_vars, lits, ptr):
    var = np.abs(lits) - 1
    sign = np.sign(lits).astype(np.float64)
    sizes = np.diff(ptr)
    weight = 1.0 / (2.0 ** np.minimum(sizes, 60) - 1.0)
    field = np.bincount(var, weights=sign * np.repeat(weight, sizes), minlength=num_vars)
    rows, cols, values = [], [], []
    for k in np.unique(sizes):
        k = int(k)
        if k < 2 or k > 12:
            continue
        starts = ptr[:-1][sizes == k]
        members = var[starts[:, None] + np.arange(k)[None, :]]
        signs = sign[starts[:, None] + np.arange(k)[None, :]]
        for i in range(k):
            for j in range(i + 1, k):
                rows.append(members[:, i])
                cols.append(members[:, j])
                values.append(-signs[:, i] * signs[:, j] / (2.0**k - 1.0))
    if not rows:
        return field, sp.csr_matrix((num_vars, num_vars))
    r, c, v = np.concatenate(rows), np.concatenate(cols), np.concatenate(values)
    keep = r != c
    upper = sp.coo_matrix((v[keep], (r[keep], c[keep])), shape=(num_vars, num_vars)).tocsr()
    return field, (upper + upper.T).tocsr()


def falsified_share(assignment, lits, ptr):
    """`assignment` is +1/-1 per variable."""
    satisfied = (np.sign(lits) * assignment[np.abs(lits) - 1] > 0).astype(np.int64)
    return float(np.mean(clause_reduce(np.add, satisfied, ptr) == 0))


def read_model(path, num_vars):
    model = np.zeros(num_vars, dtype=np.int64)
    for line in open(path):
        if line.startswith("v "):
            values = np.array(line.split()[1:], dtype=np.int64)
            values = values[(values != 0) & (np.abs(values) <= num_vars)]
            model[np.abs(values) - 1] = np.sign(values)
    return model


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("cnf")
    parser.add_argument("--model", help="solver output with `v` lines; without it no agreement is reported")
    parser.add_argument("--out", required=True)
    parser.add_argument("--name")
    parser.add_argument("--write-phases", help="directory for <name>.<candidate>.phase files (DIMACS literals)")
    parser.add_argument("--no-family", action="store_true", help="skip the 256 random patterns")
    parser.add_argument("--no-eigen", action="store_true", help="only the candidates that need no eigenvectors")
    args = parser.parse_args()

    num_vars, lits, ptr = read_cnf(args.cnf)
    model = read_model(args.model, num_vars) if args.model else np.zeros(num_vars, dtype=np.int64)
    field, coupling = signed_graph(num_vars, lits, ptr)
    degree = np.asarray(abs(coupling).sum(axis=1)).ravel()
    active = degree > 0
    scale = np.where(active, 1.0 / np.sqrt(np.maximum(degree, 1e-300)), 0.0)
    normalized = (sp.diags(scale) @ coupling @ sp.diags(scale)).tocsr()

    def phases(score):
        return np.where(score > 0, 1, -1)

    # With y = D^1/2 x the fixed point x = D^-1 (h + alpha J x) reads (I - alpha S) y = D^-1/2 h.
    scaled_field = field * scale
    system = sp.identity(num_vars, format="csr") - 0.9 * normalized
    iterations = [0]

    def count(_):
        iterations[0] += 1

    started = time.perf_counter()
    spread, _ = cg(system, scaled_field, rtol=1e-6, maxiter=500, callback=count)
    spread_seconds = time.perf_counter() - started
    spread = spread * scale
    candidates = {
        "false": -np.ones(num_vars, dtype=np.int64),
        "true": np.ones(num_vars, dtype=np.int64),
        "jw": phases(field),
        "propagate": phases(np.where(active, spread, field)),
    }
    values = []
    if not args.no_eigen:
        rank = min(16, max(1, int(active.sum()) - 2))
        start = np.random.default_rng(1).standard_normal(num_vars)
        values, vectors = eigsh(normalized, k=rank, which="LA", v0=start, tol=1e-4, maxiter=20000)
        order = np.argsort(-values)
        values, vectors = values[order], vectors[:, order]
        embedding = vectors * scale[:, None]
        lowpass = embedding @ (vectors.T @ scaled_field)
        candidates["lowpass16"] = phases(np.where(active, lowpass, field))
        top = embedding[:, 0]
        both = [phases(np.where(active, s * top, field)) for s in (1, -1)]
        candidates["top"] = min(both, key=lambda a: falsified_share(a, lits, ptr))
        if not args.no_family:
            rng = np.random.default_rng(2)
            unit_field = field / max(np.abs(field).max(), 1e-300)
            spread_scale = np.abs(embedding).mean() * np.sqrt(rank)
            best = None
            for _ in range(256):
                theta = rng.standard_normal(rank)
                pattern = phases(embedding @ theta / max(spread_scale, 1e-300) + unit_field)
                share = falsified_share(pattern, lits, ptr)
                if best is None or share < best[0]:
                    best = (share, pattern)
            candidates["family256"] = best[1]
    name = args.name or Path(args.cnf).stem
    if args.write_phases:
        variables = np.arange(1, num_vars + 1)
        for candidate in ("jw", "lowpass16", "propagate", "top"):
            if candidate in candidates:
                target = Path(args.write_phases) / f"{name}.{candidate}.phase"
                target.write_text(" ".join(map(str, (variables * candidates[candidate]).tolist())) + "\n")

    known = model != 0
    record = {
        "name": name,
        "vars": num_vars,
        "clauses": len(ptr) - 1,
        "top_eigenvalues": [float(v) for v in values[:3]],
        "propagate_iterations": iterations[0],
        "propagate_seconds": spread_seconds,
        "model_true_share": float(np.mean(model[known] > 0)) if known.any() else None,
        "falsified": {name: falsified_share(a, lits, ptr) for name, a in candidates.items()},
        "agreement": {name: float(np.mean(a[known] == model[known])) for name, a in candidates.items()}
        if known.any()
        else None,
    }
    with open(args.out, "a") as handle:
        handle.write(json.dumps(record) + "\n")


if __name__ == "__main__":
    main()
