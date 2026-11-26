# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy>=2", "scipy>=1.14", "pyamg>=5"]
# ///
"""Tests a conflict trace against the spectral embedding of its formula (note S1 to S3).

    uv run scripts/spectral/signals.py CNF --trace TRACE [--usage-trace TRACE2] --out FILE.jsonl

TRACE comes from `sat-solver --conflict-trace` (branch `spectral`, `sat-cdcl/src/trace.rs`)
on CNF with default options; TRACE2 from a run with learnt-clause reduction off, so that the
later use of every learnt clause is observed. One JSON line is appended to FILE:

  S1  share of the variance of per-variable bump counts explained by the first R
      eigenvectors, against degree buckets, RCM blocks and index blocks of the same dimension
  S2  share of the next window's bump mass on the top 1% of variables by score (at least 32
      variables), for the plain recency score and for that score plus a projection or
      neighbour average of itself
  S3  how well the spectral dispersion of a learnt clause separates clauses used again from
      clauses not used again, within classes of equal glue, size and recent use. A clause is
      identified by a hash of its literal set, so clauses whose hash was learnt more than once
      are left out; the test is run on the clauses still in the database at the end of the
      observation window ("survivors") and, for comparison, on all of them with a deleted or
      rewritten clause counted as not used

A variable's bump count is the number of conflicts at which the solver bumped it: the
variables collected by conflict analysis (first-UIP derivation and clause shrinking) and the
reason-side additions (S1 is also given without the reason side). Degree buckets cut the
degree order into equal parts, with equal degrees in random order, so that a bucket boundary
inside a tie carries no index information.

Variables outside the variable graph (in no clause of two or more literals) are left out, as
are extension variables the solver introduced. Embeddings are of the input formula, not of
the formula after preprocessing: that is what a solver would compute at load time.
"""

import argparse
import json
import sys
import time
from pathlib import Path

import numpy as np
import scipy.sparse as sp
from scipy.sparse.linalg import lobpcg
from scipy.stats import rankdata

sys.path.insert(0, str(Path(__file__).parent))
from order import rcm_order, read_cnf, variable_graph  # noqa: E402

WINDOW = 2000
RANKS = (16, 64)
# A learnt clause is the reason of its asserting literal, so nearly every clause is resolved on
# in the next few conflicts; that says nothing about it. "Recent use" starts after USE_SKIP.
USE_SKIP = 32
USE_AFTER = 2000
USE_UNTIL = 22000


TRACE_MAGIC = 0x54544153
TRACE_VERSION = 2


def read_trace(path):
    """Splits the word stream of `trace.rs` into per-conflict arrays."""
    words = np.fromfile(path, dtype="<u4")
    total = len(words)
    if total < 2 or int(words[0]) != TRACE_MAGIC or int(words[1]) != TRACE_VERSION:
        sys.exit(f"{path}: not a conflict trace of format {TRACE_VERSION} (written by an older binary?)")
    antecedents, bumped, literals, deleted = [], [], [], []
    analyzed, glue, stable, hashes = [], [], [], []
    at = 2
    while at < total:
        count = int(words[at])
        bump_at = at + 1 + 2 * count
        if bump_at + 2 > total:
            break
        bumps = int(words[bump_at])
        learnt_at = bump_at + 2 + bumps
        if learnt_at + 5 > total:
            break
        length = int(words[learnt_at])
        deleted_at = learnt_at + 5 + length
        if deleted_at + 1 > total:
            break
        end = deleted_at + 1 + 2 * int(words[deleted_at])
        if end > total:
            break
        antecedents.append(words[at + 1 : bump_at])
        analyzed.append(int(words[bump_at + 1]))
        bumped.append(words[bump_at + 2 : learnt_at])
        glue.append(int(words[learnt_at + 1]))
        stable.append(int(words[learnt_at + 2]))
        hashes.append(int(words[learnt_at + 3]) | (int(words[learnt_at + 4]) << 32))
        literals.append(words[learnt_at + 5 : deleted_at])
        deleted.append(words[deleted_at + 1 : end])
        at = end

    def pack(parts, scale=1):
        sizes = np.array([len(p) // scale for p in parts], dtype=np.int64)
        flat = np.concatenate(parts) if parts else np.zeros(0, dtype=np.uint32)
        return flat, np.concatenate(([0], np.cumsum(sizes)))

    def hashes_of(parts):
        flat, ptr = pack(parts, 2)
        return flat[0::2].astype(np.uint64) | (flat[1::2].astype(np.uint64) << np.uint64(32)), ptr

    ante_hash, ante_ptr = hashes_of(antecedents)
    gone_hash, gone_ptr = hashes_of(deleted)
    bump_vars, bump_ptr = pack(bumped)
    lit_codes, lit_ptr = pack(literals)
    return {
        "conflicts": len(glue),
        "ante_hash": ante_hash,
        "ante_ptr": ante_ptr,
        "gone_hash": gone_hash,
        "gone_ptr": gone_ptr,
        "bump_vars": bump_vars.astype(np.int64),
        "bump_ptr": bump_ptr,
        "analyzed": np.array(analyzed, dtype=np.int64),
        "lit_vars": (lit_codes >> 1).astype(np.int64),
        "lit_ptr": lit_ptr,
        "glue": np.array(glue, dtype=np.int64),
        "stable": np.array(stable, dtype=np.int64),
        "hash": np.array(hashes, dtype=np.uint64),
    }


def eigenbasis(graph, rank, seed=1, tol=1e-5, maxiter=400):
    """The `rank` + 1 smoothest eigenvectors of the random-walk Laplacian of `graph`.

    Returns (vectors n x k as columns, eigenvalues, residual norms of the unit eigenvectors;
    the spectrum lies in [0, 2], so 1e-3 is a converged vector). Column 0 is constant
    on a connected graph.
    """
    n = graph.shape[0]
    k = min(rank + 1, n - 1)
    degree = np.asarray(graph.sum(axis=1)).ravel()
    scale = 1.0 / np.sqrt(degree)
    laplacian = (sp.identity(n, format="csr") - sp.diags(scale) @ graph @ sp.diags(scale)).tocsr()
    if n <= 2500:
        values, vectors = np.linalg.eigh(laplacian.toarray())
        values, vectors = values[:k], vectors[:, :k]
    else:
        import pyamg

        shifted = (laplacian + 1e-5 * sp.identity(n, format="csr")).tocsr()
        preconditioner = pyamg.smoothed_aggregation_solver(shifted).aspreconditioner()
        block = np.random.default_rng(seed).standard_normal((n, k))
        block[:, 0] = np.sqrt(degree)
        values, vectors = lobpcg(laplacian, block, M=preconditioner, tol=tol, maxiter=maxiter, largest=False)
        order = np.argsort(values)
        values, vectors = values[order], vectors[:, order]
    residual = np.linalg.norm(laplacian @ vectors - vectors * values, axis=0) / np.linalg.norm(vectors, axis=0)
    return vectors * scale[:, None], values, residual


def explained(basis, signal):
    """Share of the variance of `signal` captured by least squares on `basis` (has the constant)."""
    centered = signal - signal.mean()
    energy = float(centered @ centered)
    if energy <= 0:
        return None
    coefficients = basis.T @ centered
    return float(coefficients @ coefficients) / energy


def explained_by_groups(group, groups, signal):
    centered = signal - signal.mean()
    energy = float(centered @ centered)
    if energy <= 0:
        return None
    sums = np.bincount(group, weights=centered, minlength=groups)
    sizes = np.maximum(np.bincount(group, minlength=groups), 1)
    return float(np.sum(sums * sums / sizes)) / energy


def orthonormal_with_constant(vectors):
    n = vectors.shape[0]
    q, _ = np.linalg.qr(np.column_stack((np.ones(n), vectors)))
    return q


def window_counts(trace, keep, n_keep, analysis_only=False):
    """Bump counts per window of WINDOW conflicts over the kept variables (dense, windows x n).

    `analysis_only` leaves out the reason-side additions.
    """
    windows = trace["conflicts"] // WINDOW
    counts = np.zeros((windows, n_keep), dtype=np.float32)
    ptr = trace["bump_ptr"]
    for w in range(windows):
        first, last = w * WINDOW, (w + 1) * WINDOW
        if analysis_only:
            parts = [
                trace["bump_vars"][ptr[c] : ptr[c] + trace["analyzed"][c]] for c in range(first, last)
            ]
            variables = np.concatenate(parts)
        else:
            variables = trace["bump_vars"][ptr[first] : ptr[last]]
        variables = keep[variables[variables < len(keep)]]
        variables = variables[variables >= 0]
        counts[w] = np.bincount(variables, minlength=n_keep)
    return counts


def compression(counts, bases, controls):
    """S1: share of the variance of the bump counts that each basis and each control explains.

    `bases[rank]` is an orthonormal basis with the constant, `controls[rank]` maps a control's
    name to a partition of the variables into `rank` + 1 groups. Whole run and median over
    the windows, raw counts and log(1 + count).
    """
    n = counts.shape[1]
    total = counts.sum(axis=0).astype(np.float64)
    result = {}
    for rank, basis in bases.items():
        groups = rank + 1
        entry = {"random": rank / (n - 1)}
        for label, transform in (("raw", lambda x: x), ("log", np.log1p)):
            signal = transform(total)
            entry[f"spectral_{label}"] = explained(basis, signal)
            for name, group in controls[rank].items():
                entry[f"{name}_{label}"] = explained_by_groups(group, groups, signal)
            per_window = {"spectral": [], **{name: [] for name in controls[rank]}}
            for w in range(counts.shape[0]):
                signal = transform(counts[w].astype(np.float64))
                value = explained(basis, signal)
                if value is None:
                    continue
                per_window["spectral"].append(value)
                for name, group in controls[rank].items():
                    per_window[name].append(explained_by_groups(group, groups, signal))
            for name, series in per_window.items():
                entry[f"{name}_{label}_window_median"] = float(np.median(series)) if series else None
        result[str(rank)] = entry
    return result


def top_share(score, target, k):
    total = float(target.sum())
    if total <= 0:
        return None
    top = np.argpartition(-score, k - 1)[:k]
    return float(target[top].sum()) / total


def prediction(counts, smoothers, k):
    """Mean share of the next window's bumps on the top-k variables, per score variant."""
    betas = (0.03, 0.1, 0.3, 1.0, 3.0)
    windows = counts.shape[0]
    recency = np.zeros(counts.shape[1])
    shares = {"plain": [], "oracle": []}
    for name in smoothers:
        for beta in betas:
            shares[f"{name}@{beta}"] = []
        shares[f"{name}@only"] = []
    for w in range(windows - 1):
        recency = 0.5 * recency + counts[w]
        target = counts[w + 1].astype(np.float64)
        if target.sum() <= 0 or recency.sum() <= 0:
            continue
        shares["plain"].append(top_share(recency, target, k))
        shares["oracle"].append(top_share(target, target, k))
        unit = recency / np.linalg.norm(recency)
        for name, smooth in smoothers.items():
            smoothed = smooth(recency)
            norm = np.linalg.norm(smoothed)
            smoothed = smoothed / norm if norm > 0 else smoothed
            shares[f"{name}@only"].append(top_share(smoothed, target, k))
            for beta in betas:
                shares[f"{name}@{beta}"].append(top_share(unit + beta * smoothed, target, k))
    result = {key: float(np.mean(value)) for key, value in shares.items() if value}
    best = {}
    for name in smoothers:
        options = {beta: result.get(f"{name}@{beta}") for beta in betas}
        options = {beta: value for beta, value in options.items() if value is not None}
        if options:
            beta = max(options, key=options.get)
            best[name] = {"beta": beta, "share": options[beta], "alone": result.get(f"{name}@only")}
    return {"windows": len(shares["plain"]), "plain": result.get("plain"), "oracle": result.get("oracle"), "best": best}


def foresight(counts, smoothers):
    """Why smoothing does or does not predict: correlations with the next window's bumps.

    Per pair of consecutive windows, on log(1 + count): the correlation of the next window with
    a variable's own recency score, with each smoothed version of that score, and the partial
    correlation of the smoothed version given the variable's own score. Means over windows.
    """
    recency = np.zeros(counts.shape[1])
    series = {"own": []}
    for name in smoothers:
        series[name] = []
        series[f"{name}_given_own"] = []
        series[f"{name}_with_own"] = []
    for w in range(counts.shape[0] - 1):
        recency = 0.5 * recency + counts[w]
        own = np.log1p(recency)
        target = np.log1p(counts[w + 1].astype(np.float64))
        if own.std() == 0 or target.std() == 0:
            continue
        r_own = float(np.corrcoef(target, own)[0, 1])
        series["own"].append(r_own)
        for name, smooth in smoothers.items():
            smoothed = smooth(own)
            if smoothed.std() == 0:
                continue
            r_target = float(np.corrcoef(target, smoothed)[0, 1])
            r_between = float(np.corrcoef(own, smoothed)[0, 1])
            denominator = np.sqrt(max((1 - r_own**2) * (1 - r_between**2), 1e-300))
            series[name].append(r_target)
            series[f"{name}_with_own"].append(r_between)
            series[f"{name}_given_own"].append((r_target - r_own * r_between) / denominator)
    return {name: float(np.mean(values)) for name, values in series.items() if values}


def auc(score, label):
    """Probability that a positive has a higher score than a negative (ties count half)."""
    positives = int(label.sum())
    negatives = len(label) - positives
    if positives == 0 or negatives == 0:
        return None
    ranks = rankdata(score)
    return float((ranks[label].sum() - positives * (positives + 1) / 2) / (positives * negatives))


def match_learnt(trace, event_hash, event_time):
    """The learnt record an event (a use as antecedent, a deletion) at a given conflict refers to.

    That is the latest record with the event's clause hash before the event. Returns the record
    index per event and whether there is such a record.
    """
    learnt_hash = trace["hash"]
    _, inverse = np.unique(np.concatenate((learnt_hash, event_hash)), return_inverse=True)
    learnt_id = inverse[: len(learnt_hash)].astype(np.int64)
    event_id = inverse[len(learnt_hash) :].astype(np.int64)
    learnt_key = learnt_id * (1 << 32) + np.arange(len(learnt_hash))
    order = np.argsort(learnt_key)
    sorted_key = learnt_key[order]
    slot = np.searchsorted(sorted_key, event_id * (1 << 32) + event_time, side="left") - 1
    valid = slot >= 0
    candidate = order[np.maximum(slot, 0)]
    valid &= learnt_id[candidate] == event_id
    return candidate, valid


def clause_usage(trace):
    """For each learnt clause: conflicts at which it was an antecedent, as (clause, time) pairs."""
    time = np.repeat(np.arange(trace["conflicts"]), np.diff(trace["ante_ptr"]))
    candidate, valid = match_learnt(trace, trace["ante_hash"], time)
    return candidate[valid], time[valid], float(valid.mean()) if len(valid) else None


def deletion_times(trace):
    """Per learnt clause the conflict by which it had been deleted or rewritten (never: a huge value)."""
    time = np.repeat(np.arange(trace["conflicts"]), np.diff(trace["gone_ptr"]))
    candidate, valid = match_learnt(trace, trace["gone_hash"], time)
    deleted = np.full(trace["conflicts"], np.iinfo(np.int64).max, dtype=np.int64)
    np.minimum.at(deleted, candidate[valid], time[valid])
    return deleted


def dispersion_test(trace, keep, embedding, block, log_degree, survivors=True):
    """Within-class AUCs of clause features for "used as an antecedent again".

    `survivors`: only clauses still in the database when their observation window ends;
    otherwise all, where a clause deleted or rewritten in the window counts as not used.
    """
    clause, when, matched = clause_usage(trace)
    conflicts = trace["conflicts"]
    born = np.arange(conflicts)
    age = when - born[clause]
    recent = np.bincount(clause[(age > USE_SKIP) & (age <= USE_AFTER)], minlength=conflicts)
    later = np.bincount(clause[(age > USE_AFTER) & (age <= USE_UNTIL)], minlength=conflicts)

    ptr = trace["lit_ptr"]
    sizes = np.diff(ptr)
    mapped = np.full(len(trace["lit_vars"]), -1, dtype=np.int64)
    inside = trace["lit_vars"] < len(keep)
    mapped[inside] = keep[trace["lit_vars"][inside]]
    known = np.add.reduceat((mapped >= 0).astype(np.int64), ptr[:-1])
    # The hash stands for the clause, so a literal set learnt twice cannot be followed.
    _, first, copies = np.unique(trace["hash"], return_index=True, return_counts=True)
    single = np.zeros(conflicts, dtype=bool)
    single[first[copies == 1]] = True
    observable = (sizes >= 3) & (known == sizes) & (born + USE_UNTIL < conflicts)
    ambiguous = 1.0 - float((observable & single).sum()) / max(int(observable.sum()), 1)
    observable &= single
    alive = deletion_times(trace) > born + USE_UNTIL
    lost = 1.0 - float((observable & alive).sum()) / max(int(observable.sum()), 1)
    index = np.flatnonzero(observable & alive if survivors else observable)
    counts = {"matched_antecedents": matched, "eligible": int(len(index)), "deleted_in_window": lost}
    counts["repeated_hash"] = ambiguous
    if len(index) < 1000:
        return counts

    # Dispersion = mean squared norm minus squared norm of the mean, per clause.
    square = np.einsum("ij,ij->i", embedding, embedding)
    dispersion = np.empty(len(index))
    blocks = np.empty(len(index))
    degree = np.empty(len(index))
    for start in range(0, len(index), 20000):
        chunk = index[start : start + 20000]
        rows = np.concatenate([mapped[ptr[c] : ptr[c + 1]] for c in chunk])
        local = np.concatenate(([0], np.cumsum(sizes[chunk])))
        mean = np.add.reduceat(embedding[rows], local[:-1], axis=0) / sizes[chunk][:, None]
        mean_square = np.add.reduceat(square[rows], local[:-1]) / sizes[chunk]
        dispersion[start : start + len(chunk)] = mean_square - np.einsum("ij,ij->i", mean, mean)
        member = np.repeat(np.arange(len(chunk)), sizes[chunk]) * (int(block.max()) + 1) + block[rows]
        touched = np.unique(member) // (int(block.max()) + 1)
        blocks[start : start + len(chunk)] = np.bincount(touched, minlength=len(chunk))
        degree[start : start + len(chunk)] = np.add.reduceat(log_degree[rows], local[:-1]) / sizes[chunk]

    label = later[index] > 0
    glue = trace["glue"][index]
    size = sizes[index]
    used_recently = recent[index] > 0
    size_class = np.digitize(size, (5, 9, 17, 33))
    glue_class = np.minimum(glue, 12)
    stratum = (glue_class * 8 + size_class) * 2 + used_recently
    features = {
        "dispersion": dispersion,
        "blocks": blocks,
        "size": size.astype(float),
        "glue": glue.astype(float),
        "degree": degree,
    }
    # What dispersion says beyond the other features: residual of a rank regression on them.
    design = np.column_stack([rankdata(features[name]) for name in ("blocks", "size", "glue", "degree")])
    design = np.column_stack((np.ones(len(index)), design))
    target = rankdata(dispersion)
    coefficients, *_ = np.linalg.lstsq(design, target, rcond=None)
    features["dispersion_residual"] = target - design @ coefficients
    within = {name: [0.0, 0] for name in ("dispersion", "dispersion_residual", "blocks", "size", "degree")}
    for value in np.unique(stratum):
        members = stratum == value
        positives = int(label[members].sum())
        if positives < 30 or members.sum() - positives < 30:
            continue
        for name in within:
            # Lower dispersion, fewer blocks or shorter is scored as "more likely used".
            result = auc(-features[name][members], label[members])
            within[name][0] += result * members.sum()
            within[name][1] += int(members.sum())
    return counts | {
        "used_later": float(label.mean()),
        "auc_overall": {name: auc(-features[name], label) for name in features}
        | {"used_recently": auc(used_recently.astype(float), label)},
        "auc_within": {name: (total / count if count else None) for name, (total, count) in within.items()},
        "within_clauses": within["dispersion"][1],
        "spearman_dispersion_glue": float(np.corrcoef(rankdata(dispersion), rankdata(glue))[0, 1]),
        "spearman_dispersion_size": float(np.corrcoef(rankdata(dispersion), rankdata(size))[0, 1]),
    }

def same_norms(embedding, seed=1):
    """Random directions with the row norms of `embedding`: what dispersion sees without geometry."""
    noise = np.random.default_rng(seed).standard_normal(embedding.shape).astype(np.float32)
    scale = np.linalg.norm(embedding, axis=1) / np.maximum(np.linalg.norm(noise, axis=1), 1e-30)
    return noise * scale[:, None]



def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("cnf")
    parser.add_argument("--trace", required=True)
    parser.add_argument("--usage-trace")
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", default=None)
    args = parser.parse_args()

    started = time.perf_counter()
    num_vars, lits, ptr = read_cnf(args.cnf)
    graph = variable_graph(num_vars, lits, ptr)
    degree = np.asarray(graph.sum(axis=1)).ravel()
    active = np.flatnonzero(degree > 0)
    keep = np.full(num_vars, -1, dtype=np.int64)
    keep[active] = np.arange(len(active))
    n = len(active)
    graph = graph[active][:, active].tocsr()
    degree = degree[active]
    record = {"name": args.name or Path(args.cnf).stem, "vars": num_vars, "active": n, "clauses": len(ptr) - 1}

    eigen_started = time.perf_counter()
    vectors, values, residual = eigenbasis(graph, max(RANKS))
    record["eigen_seconds"] = time.perf_counter() - eigen_started
    record["lambda"] = [float(values[min(i, len(values) - 1)]) for i in (1, 16, 64)]
    record["max_residual"] = float(residual.max())
    record["zero_modes"] = int(np.sum(values < 1e-8))
    rcm_position = np.empty(n, dtype=np.int64)
    rcm_position[rcm_order(graph)] = np.arange(n)
    degree_rank = np.empty(n, dtype=np.int64)
    degree_rank[np.lexsort((np.random.default_rng(1).permutation(n), degree))] = np.arange(n)

    trace = read_trace(args.trace)
    record["conflicts"] = trace["conflicts"]
    counts = window_counts(trace, keep, n)
    record["windows"] = int(counts.shape[0])
    record["bumped_share_of_variables"] = float((counts.sum(axis=0) > 0).mean())

    # S1
    bases, controls = {}, {}
    for rank in RANKS:
        if rank + 1 > vectors.shape[1] or rank >= n // 4:
            continue
        bases[rank] = orthonormal_with_constant(vectors[:, 1 : rank + 1])
        groups = rank + 1
        controls[rank] = {
            "degree": degree_rank * groups // n,
            "rcm": rcm_position * groups // n,
            "index": np.arange(n) * groups // n,
        }
    compress = compression(counts, bases, controls)
    record["compress"] = compress
    record["compress_analysis_side"] = compression(window_counts(trace, keep, n, analysis_only=True), bases, controls)

    # S2
    if counts.shape[0] >= 3:
        walk = sp.diags(1.0 / degree) @ graph
        smoothers = {"hop": lambda x: walk @ x}
        for rank in RANKS:
            if rank in bases:
                basis = bases[rank]
                smoothers[f"spectral{rank}"] = lambda x, basis=basis: basis @ (basis.T @ x)
        blocks64 = rcm_position * 65 // n
        sizes64 = np.maximum(np.bincount(blocks64, minlength=65), 1)
        smoothers["rcm64"] = lambda x: (np.bincount(blocks64, weights=x, minlength=65) / sizes64)[blocks64]
        top = {"top1pct": max(32, n // 100), "top10pct": max(32, n // 10)}
        record["predict"] = {key: prediction(counts, smoothers, k) | {"k": k} for key, k in top.items()}
        record["foresight"] = foresight(counts, smoothers)

    # S3
    if args.usage_trace:
        usage = read_trace(args.usage_trace)
        record["usage_conflicts"] = usage["conflicts"]
        # The 16 smoothest modes with a positive eigenvalue: a graph of c components has c zero
        # modes, which carry no distance within a component.
        modes = np.flatnonzero(values > 1e-9)[:16]
        record["usage_modes"] = int(len(modes))
        if len(modes) == 16 and usage["conflicts"] > USE_UNTIL + 5000:
            resistance = (vectors[:, modes] / np.sqrt(values[modes])).astype(np.float32)
            plain = vectors[:, modes].astype(np.float32)
            blocks = rcm_position * 64 // n
            record["usage"] = {
                "resistance16": dispersion_test(usage, keep, resistance, blocks, np.log(degree)),
                "plain16": dispersion_test(usage, keep, plain, blocks, np.log(degree)),
                "norms16": dispersion_test(usage, keep, same_norms(resistance), blocks, np.log(degree)),
                "resistance16_all": dispersion_test(usage, keep, resistance, blocks, np.log(degree), survivors=False),
            }
    record["seconds"] = time.perf_counter() - started
    with open(args.out, "a") as handle:
        handle.write(json.dumps(record) + "\n")


if __name__ == "__main__":
    main()
