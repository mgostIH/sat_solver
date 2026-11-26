# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy>=2", "scipy>=1.14", "pyamg>=5"]
# ///
"""Writes a renumbered and reordered copy of a DIMACS CNF, for order experiments.

    uv run scripts/spectral/order.py IN.cnf[.xz] ORDER OUT.cnf [--stats FILE.jsonl]

ORDER is one of

    spec       variables sorted along the Fiedler vector of the variable graph, component by
               component; clauses sorted by the mean position of their variables; literals
               ascending. The graph's long-clause rings follow the input's literal order, so
               the result is an order of this file, not an invariant of the formula.
    specrev    the reverse of `spec` (the sign of an eigenvector carries no information)
    rcm        reverse Cuthill-McKee instead of the eigenvector (the cheap control)
    tumble     variables numbered by first occurrence in the clause stream, as kissat does
               internally (`tumble=true`, import.c); clause and literal order kept
    rename:N   random variable names (numpy seed N); clause and literal order kept
    shuffle:N  clause and literal order shuffled; variable names kept
    shufflec:N clause order shuffled; literal order within clauses and variable names kept
    shufflel:N literal order within clauses shuffled; clause order and variable names kept
    reverse    variable i of n becomes n + 1 - i; clause and literal order kept
    specnames  the variable numbering of `spec` with the input's clause and literal order
    rcmnames   the variable numbering of `rcm` with the input's clause and literal order
    window:N[:W] a scramble that keeps locality: variable names permuted inside consecutive
               blocks of W (default 32) variables, clauses inside blocks of W clauses,
               literals within their clause (numpy seed N)

Polarities never change, so the output is the same formula up to renaming and clause order.

The variable graph: every clause of 2..=12 literals joins each pair of its variables with
weight 1/(k-1); a longer clause joins consecutive literals in a ring with weight 1/2 (the
quadratic clique of an at-least-one constraint would dominate the matrix). Either way a
clause gives each of its variables total weight 1.

`--stats` appends one JSON line: sizes, the eigen-solve's residuals and time, and the mean
log2 clause span (highest minus lowest variable position in a clause) before and after.
"""

import argparse
import json
import lzma
import sys
import time

import numpy as np
import scipy.sparse as sp
from scipy.sparse.csgraph import connected_components, reverse_cuthill_mckee
from scipy.sparse.linalg import lobpcg

CLIQUE_MAX = 12
DENSE_MAX = 600


def read_cnf(path):
    """Returns (num_vars, lits, ptr): clause i is lits[ptr[i]:ptr[i+1]], DIMACS literals."""
    opener = lzma.open if str(path).endswith(".xz") else open
    with opener(path, "rb") as handle:
        data = handle.read()
    declared = 0
    body = []
    for line in data.split(b"\n"):
        head = line[:1]
        if head == b"p":
            declared = int(line.split()[2])
        elif head == b"%":
            break
        elif head and head != b"c":
            body.append(line)
    tokens = np.array(b" ".join(body).split(), dtype=np.int64)
    ends = np.flatnonzero(tokens == 0)
    lits = tokens[tokens != 0]
    ptr = np.concatenate(([0], ends - np.arange(len(ends)))).astype(np.int64)
    lits = lits[: ptr[-1]]
    num_vars = max(declared, int(np.abs(lits).max()) if len(lits) else 0)
    return num_vars, lits, ptr


def write_cnf(path, num_vars, lits, ptr, comment):
    sizes = np.diff(ptr)
    out = np.zeros(len(lits) + len(sizes), dtype=np.int64)
    position = np.arange(len(lits)) + np.repeat(np.arange(len(sizes)), sizes)
    out[position] = lits
    text = " ".join(map(str, out.tolist())).replace(" 0 ", " 0\n")
    with open(path, "w") as handle:
        handle.write(f"c {comment}\np cnf {num_vars} {len(sizes)}\n")
        handle.write(text)
        handle.write("\n")


def variable_graph(num_vars, lits, ptr):
    """Symmetric weighted adjacency (CSR, zero diagonal) over variables 0..num_vars."""
    var = np.abs(lits) - 1
    sizes = np.diff(ptr)
    rows, cols, weights = [], [], []
    for k in np.unique(sizes):
        k = int(k)
        if k < 2:
            continue
        starts = ptr[:-1][sizes == k]
        members = var[starts[:, None] + np.arange(k)[None, :]]
        if k <= CLIQUE_MAX:
            for i in range(k):
                for j in range(i + 1, k):
                    rows.append(members[:, i])
                    cols.append(members[:, j])
                    weights.append(np.full(len(starts), 1.0 / (k - 1)))
        else:
            rows.append(members.ravel())
            cols.append(np.roll(members, -1, axis=1).ravel())
            weights.append(np.full(members.size, 0.5))
    if not rows:
        return sp.csr_matrix((num_vars, num_vars))
    r = np.concatenate(rows)
    c = np.concatenate(cols)
    w = np.concatenate(weights)
    keep = r != c
    upper = sp.coo_matrix((w[keep], (r[keep], c[keep])), shape=(num_vars, num_vars)).tocsr()
    graph = (upper + upper.T).tocsr()
    graph.sum_duplicates()
    return graph


def fiedler(graph, rng, tol, maxiter):
    """Second eigenvector of the random-walk Laplacian of a connected graph.

    Returns (vector, eigenvalue, relative residual, iterations or 0 for a dense solve).
    """
    n = graph.shape[0]
    degree = np.asarray(graph.sum(axis=1)).ravel()
    scale = 1.0 / np.sqrt(degree)
    normalized = sp.diags(scale) @ graph @ sp.diags(scale)
    laplacian = (sp.identity(n, format="csr") - normalized).tocsr()
    trivial = np.sqrt(degree)
    trivial /= np.linalg.norm(trivial)
    if n <= DENSE_MAX:
        values, vectors = np.linalg.eigh(laplacian.toarray())
        u = vectors[:, 1]
        value = float(values[1])
        iterations = 0
    else:
        import pyamg

        # The shifted matrix is positive definite, which the multigrid setup wants; it is only
        # the preconditioner, so the shift does not change the eigenvectors LOBPCG converges to.
        shifted = laplacian + 1e-5 * sp.identity(n, format="csr")
        preconditioner = pyamg.smoothed_aggregation_solver(shifted.tocsr()).aspreconditioner()
        block = rng.standard_normal((n, 4))
        history = []
        values, vectors, history = lobpcg(
            laplacian,
            block,
            M=preconditioner,
            Y=trivial[:, None],
            tol=tol,
            maxiter=maxiter,
            largest=False,
            retResidualNormsHistory=True,
        )
        best = int(np.argmin(values))
        u = vectors[:, best]
        value = float(values[best])
        iterations = len(history)
    u = u - trivial * (trivial @ u)
    u /= np.linalg.norm(u)
    residual = float(np.linalg.norm(laplacian @ u - value * u) / max(value, 1e-12))
    v = u * scale
    if np.sum(degree * v**3) < 0:
        v = -v
    return v, value, residual, iterations


def spectral_order(graph, seed, tol, maxiter):
    """Variable order (new position -> old index) and a per-component solve report."""
    n = graph.shape[0]
    count, label = connected_components(graph, directed=False)
    sizes = np.bincount(label, minlength=count)
    # Components become contiguous blocks, largest first, so each is one cheap slice. Indexing
    # the full matrix per component costs O(n) each and does not finish on formulas with
    # tens of thousands of components.
    rank_of_component = np.empty(count, dtype=np.int64)
    rank_of_component[np.argsort(-sizes, kind="stable")] = np.arange(count)
    by_component = np.argsort(rank_of_component[label], kind="stable")
    blocked = graph[by_component][:, by_component].tocsr()
    offsets = np.concatenate(([0], np.cumsum(np.sort(sizes)[::-1])))
    rng = np.random.default_rng(seed)
    order = np.empty(n, dtype=np.int64)
    filled = 0
    report = {"components": int(count), "largest": int(sizes.max()) if n else 0, "solves": []}
    for component in range(count):
        first, last = offsets[component], offsets[component + 1]
        members = by_component[first:last]
        if len(members) >= 3:
            sub = blocked[first:last][:, first:last].tocsr()
            v, value, residual, iterations = fiedler(sub, rng, tol, maxiter)
            members = members[np.argsort(v, kind="stable")]
            if len(members) >= 64:
                report["solves"].append(
                    {"n": len(members), "lambda2": value, "residual": residual, "iterations": iterations}
                )
        order[filled : filled + len(members)] = members
        filled += len(members)
    return order, report


def rcm_order(graph):
    return np.asarray(reverse_cuthill_mckee(graph.tocsr(), symmetric_mode=True), dtype=np.int64)


def tumble_order(num_vars, lits):
    var = np.abs(lits) - 1
    seen, first = np.unique(var, return_index=True)
    used = seen[np.argsort(first, kind="stable")]
    unused = np.setdiff1d(np.arange(num_vars), seen)
    return np.concatenate((used, unused))


def clause_reduce(ufunc, values, ptr):
    """`ufunc` over each clause's slice of `values`; empty clauses give 0."""
    sizes = np.diff(ptr)
    result = np.zeros(len(sizes), dtype=values.dtype)
    nonempty = sizes > 0
    if nonempty.any():
        result[nonempty] = ufunc.reduceat(values, ptr[:-1][nonempty])
    return result


def mean_log_span(position, lits, ptr):
    wide = np.diff(ptr) >= 2
    if not wide.any():
        return 0.0
    p = position[np.abs(lits) - 1]
    span = clause_reduce(np.maximum, p, ptr) - clause_reduce(np.minimum, p, ptr)
    return float(np.mean(np.log2(span[wide] + 1)))


def apply(num_vars, lits, ptr, order, sort_clauses):
    """Renames variable order[i] to i+1; optionally sorts literals and clauses by position."""
    position = np.empty(num_vars, dtype=np.int64)
    position[order] = np.arange(num_vars)
    renamed = np.sign(lits) * (position[np.abs(lits) - 1] + 1)
    if not sort_clauses:
        return renamed, ptr
    sizes = np.diff(ptr)
    clause_of = np.repeat(np.arange(len(sizes)), sizes)
    magnitude = np.abs(renamed)
    centroid = clause_reduce(np.add, magnitude, ptr) / np.maximum(sizes, 1)
    clause_rank = np.empty(len(sizes), dtype=np.int64)
    clause_rank[np.argsort(centroid, kind="stable")] = np.arange(len(sizes))
    literal_order = np.lexsort((magnitude, clause_rank[clause_of]))
    new_sizes = sizes[np.argsort(clause_rank, kind="stable")]
    new_ptr = np.concatenate(([0], np.cumsum(new_sizes)))
    return renamed[literal_order], new_ptr


def windowed_permutation(count, width, rng):
    """A random permutation that keeps every index inside its block of `width` consecutive ones."""
    return np.argsort(np.arange(count) // width + rng.random(count), kind="stable")


def shuffle(lits, ptr, seed, clauses=True, literals=True, width=None):
    rng = np.random.default_rng(seed)
    sizes = np.diff(ptr)
    clause_of = np.repeat(np.arange(len(sizes)), sizes)
    if not clauses:
        clause_rank = np.arange(len(sizes))
    elif width is None:
        clause_rank = rng.permutation(len(sizes))
    else:
        clause_rank = np.empty(len(sizes), dtype=np.int64)
        clause_rank[windowed_permutation(len(sizes), width, rng)] = np.arange(len(sizes))
    within = rng.random(len(lits)) if literals else np.arange(len(lits))
    literal_order = np.lexsort((within, clause_rank[clause_of]))
    new_sizes = sizes[np.argsort(clause_rank, kind="stable")]
    return lits[literal_order], np.concatenate(([0], np.cumsum(new_sizes)))


class Reorderer:
    """One parsed formula. The variable graph and the eigen-solve are shared between orders."""

    def __init__(self, path, seed=1, tol=1e-6, maxiter=200):
        self.path = str(path)
        self.num_vars, self.lits, self.ptr = read_cnf(path)
        self.seed = seed
        self.tol = tol
        self.maxiter = maxiter
        self.graph = None
        self.graph_seconds = 0.0
        self.spectral = None

    def _graph(self):
        if self.graph is None:
            started = time.perf_counter()
            self.graph = variable_graph(self.num_vars, self.lits, self.ptr)
            self.graph_seconds = time.perf_counter() - started
        return self.graph

    def _spectral(self):
        if self.spectral is None:
            started = time.perf_counter()
            order, report = spectral_order(self._graph(), self.seed, self.tol, self.maxiter)
            report["eigen_seconds"] = time.perf_counter() - started
            self.spectral = (order, report)
        return self.spectral

    def emit(self, name, output):
        """Computes order `name`, writes it to `output` unless that is None, returns its statistics."""
        identity = np.arange(self.num_vars)
        stats = {
            "input": self.path,
            "order": name,
            "vars": self.num_vars,
            "clauses": len(self.ptr) - 1,
            "literals": len(self.lits),
            "span_before": mean_log_span(identity, self.lits, self.ptr),
        }
        started = time.perf_counter()
        kind, _, parameter = name.partition(":")
        sort_clauses = kind in ("spec", "specrev", "rcm")
        if kind in ("spec", "specrev", "rcm", "specnames", "rcmnames"):
            graph = self._graph()
            stats["graph_seconds"] = self.graph_seconds
            stats["graph_nnz"] = int(graph.nnz)
        if kind in ("rcm", "rcmnames"):
            order = rcm_order(graph)
        elif kind in ("spec", "specrev", "specnames"):
            order, report = self._spectral()
            stats.update(report)
            if kind == "specrev":
                order = order[::-1].copy()
        elif kind == "tumble":
            order = tumble_order(self.num_vars, self.lits)
        elif kind == "rename":
            order = np.random.default_rng(int(parameter)).permutation(self.num_vars)
        elif kind in ("shuffle", "shufflec", "shufflel"):
            order = identity
        elif kind == "window":
            seed, _, width = parameter.partition(":")
            width = int(width or 32)
            if width < 1:
                raise ValueError(f"window width must be positive in {name!r}")
            order = windowed_permutation(self.num_vars, width, np.random.default_rng(int(seed)))
        elif kind == "reverse":
            order = identity[::-1].copy()
        else:
            raise ValueError(f"unknown order {name!r}")
        stats["order_seconds"] = time.perf_counter() - started
        position = np.empty(self.num_vars, dtype=np.int64)
        position[order] = identity
        stats["span_after"] = mean_log_span(position, self.lits, self.ptr)
        # Rank correlation of the new positions with the input's variable numbers: for an order
        # computed on an original file, how much of the encoder's order (or its reverse) it is.
        if self.num_vars > 2:
            stats["index_correlation"] = float(np.corrcoef(position, identity)[0, 1])
        if output is not None:
            if kind in ("shuffle", "shufflec", "shufflel"):
                clauses, literals = kind != "shufflel", kind != "shufflec"
                new_lits, new_ptr = shuffle(self.lits, self.ptr, int(parameter), clauses, literals)
            elif kind == "window":
                new_lits, new_ptr = apply(self.num_vars, self.lits, self.ptr, order, False)
                new_lits, new_ptr = shuffle(new_lits, new_ptr, int(seed) + 1, width=width)
            else:
                new_lits, new_ptr = apply(self.num_vars, self.lits, self.ptr, order, sort_clauses)
            write_cnf(output, self.num_vars, new_lits, new_ptr, f"spectral/order.py {name} of {self.path}")
        return stats


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("input")
    parser.add_argument("order")
    parser.add_argument("output")
    parser.add_argument("--stats")
    parser.add_argument("--seed", type=int, default=1, help="start vectors of the eigen-solve")
    parser.add_argument("--tol", type=float, default=1e-6)
    parser.add_argument("--maxiter", type=int, default=200)
    args = parser.parse_args()

    formula = Reorderer(args.input, args.seed, args.tol, args.maxiter)
    try:
        stats = formula.emit(args.order, args.output)
    except ValueError as error:
        parser.error(str(error))
    if args.stats:
        with open(args.stats, "a") as handle:
            handle.write(json.dumps(stats) + "\n")
    else:
        json.dump(stats, sys.stderr)
        sys.stderr.write("\n")


if __name__ == "__main__":
    main()
