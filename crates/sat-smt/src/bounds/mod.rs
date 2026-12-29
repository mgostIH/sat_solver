//! B1: guarded unsigned differences, for solve preparation only.
//!
//! In `A && R`, retain every premise in `A` verbatim, and rewrite only
//! `R` under `A`. A contradiction in `A` refutes the conjunction. Each
//! positive disjunct gets a fresh graph and forwarding memo, inheriting
//! only its enclosing conjunctions. No fact is a permanent theory lemma.

mod affine;
mod graph;
#[cfg(test)]
mod tests;

use crate::array::{self, SolveForwardStats};
use crate::gf2_packed::HardStop;
use crate::linear_bridge::Meter;
use crate::term::FxMap;
use crate::{CheckTelemetry, Kind, Term, Terms};
use graph::{Comparison, Graph};
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

const MAX_WORK: u64 = 1 << 20;
const MAX_ROOTS: usize = 512;
const MAX_VISITS: usize = 8192;
// Includes the outer conjunction as well as each visited disjunct.
const MAX_OVERLAYS: usize = 128;
const MAX_DEPTH: usize = 8;

struct Pass<'a> {
    meter: &'a Meter<'a>,
    stop: Option<&'a Arc<AtomicBool>>,
    forward: SolveForwardStats,
    overlays: usize,
    discharged: u64,
    collapsed: u64,
    changes: usize,
}

/// Flatten only the requested connective. In particular a negated predicate,
/// implication, or ITE never exports any of its children's path conditions.
fn split(terms: &Terms, roots: &[Term], kind: Kind, meter: &Meter<'_>) -> Option<Vec<Term>> {
    (roots.len() <= MAX_ROOTS && meter.charge(roots.len())).then_some(())?;
    let mut pending: Vec<_> = roots.iter().rev().copied().collect();
    let mut seen = FxMap::default();
    let mut out = Vec::new();
    while let Some(t) = pending.pop() {
        meter.charge(1).then_some(())?;
        if seen.insert(t, ()).is_some() {
            continue;
        }
        if terms.kind(t) == kind {
            let args = terms.args(t);
            (args.len() <= MAX_ROOTS && meter.charge(args.len())).then_some(())?;
            pending.extend(args.iter().rev().copied());
        } else {
            (out.len() < MAX_ROOTS).then_some(())?;
            out.push(t);
        }
    }
    Some(out)
}

/// Scan the live non-premise cone. Only count the atom under a negation,
/// since substituting it also folds the enclosing Not.
fn residual_atoms(
    terms: &Terms,
    roots: &[Term],
    meter: &Meter<'_>,
    mut visit: impl FnMut(Term) -> Option<()>,
) -> Option<Vec<Term>> {
    let mut pending = roots.to_vec();
    let mut seen = FxMap::default();
    let mut atoms = Vec::new();
    while let Some(t) = pending.pop() {
        meter.charge(1).then_some(())?;
        if seen.insert(t, ()).is_some() {
            continue;
        }
        (seen.len() <= MAX_VISITS).then_some(())?;
        visit(t)?;
        if matches!(terms.kind(t), Kind::BvUlt | Kind::Eq) {
            atoms.push(t);
        }
        let args = terms.args(t);
        (args.len() <= MAX_VISITS && meter.charge(args.len())).then_some(())?;
        pending.extend(args.iter().copied().filter(|&a| terms.has_stores || terms.sort(a).is_bool()));
    }
    Some(atoms)
}

/// Register the *values* needed by queries, never their truth.
fn demands(terms: &Terms, roots: &[Term], graph: &mut Graph<'_>) -> Option<(Vec<Term>, bool)> {
    let mut reads = false;
    let atoms = residual_atoms(terms, roots, graph.meter, |t| {
        match terms.kind(t) {
            Kind::Select if terms.kind(terms.arg(t, 0)) == Kind::Store => {
                reads = true;
                graph.demand_address(terms, terms.arg(t, 1))?;
            }
            Kind::Store => graph.demand_address(terms, terms.arg(t, 1))?,
            Kind::BvUlt | Kind::Eq => {
                if let Some(fact) = Comparison::parse(terms, t) {
                    graph.demand(terms, fact)?;
                }
            }
            _ => {}
        }
        Some(())
    })?;
    Some((atoms, reads))
}

impl Pass<'_> {
    /// A successful call either keeps the complete conjunction or proves it
    /// impossible. Returning None declines the enclosing transaction instead.
    fn scope(
        &mut self,
        terms: &mut Terms,
        roots: &[Term],
        inherited: &mut Vec<Comparison>,
        depth: usize,
    ) -> Option<Vec<Term>> {
        (depth <= MAX_DEPTH && self.overlays < MAX_OVERLAYS).then_some(())?;
        self.overlays += 1;
        let mut out = split(terms, roots, Kind::And, self.meter)?;
        let prefix = inherited.len();
        let mut residual = Vec::new();
        let mut slots = Vec::new();
        let mut disjunctions = Vec::new();
        for (i, &t) in out.iter().enumerate() {
            if let Some(fact) = Comparison::premise(terms, t) {
                inherited.push(fact);
            } else if terms.kind(t) == Kind::Or {
                disjunctions.push(i);
            } else {
                slots.push(i);
                residual.push(t);
            }
        }
        self.meter.charge(inherited.len()).then_some(())?;
        if inherited.iter().any(|fact| fact.is_guard(terms)) {
            let mut graph = Graph::new(self.meter);
            for &fact in inherited.iter() {
                graph.assume(terms, fact)?;
            }
            let (mut atoms, reads) = demands(terms, &residual, &mut graph)?;
            graph.propagate()?;
            for &fact in inherited.iter() {
                if graph.refuted(fact)? {
                    self.discharged += 1;
                    self.changes += 1;
                    inherited.truncate(prefix);
                    return Some(vec![terms.ff()]);
                }
            }
            if reads {
                let hits = Cell::new(0);
                let disequal = |a, b| {
                    let proved = graph.prove_disequal(a, b);
                    hits.set(hits.get() + u64::from(proved));
                    proved
                };
                if let Some(forwarded) =
                    array::forward_roots_with(terms, &residual, self.stop, &mut self.forward, Some(&disequal))
                {
                    self.collapsed += hits.get();
                    self.changes += 1;
                    residual = forwarded;
                    // A skipped store can drop its whole value cone. Do not
                    // count or substitute comparisons no longer reachable.
                    atoms = residual_atoms(terms, &residual, self.meter, |_| Some(()))?;
                }
            }
            let mut memo = FxMap::default();
            for atom in atoms {
                if let Some(value) = graph.prove_comparison(terms, atom) {
                    memo.insert(atom, terms.bool_val(value));
                    self.discharged += 1;
                    self.changes += 1;
                }
            }
            let rewrite = !memo.is_empty();
            for (slot, t) in slots.into_iter().zip(residual) {
                out[slot] = if rewrite {
                    terms.substitute_one_metered::<true>(t, &mut memo, |ts, n| {
                        self.meter.charge(n) && !ts.over_limit()
                    })?
                } else {
                    t
                };
            }
        }
        for i in disjunctions {
            let before = self.changes;
            let mut choices = split(terms, terms.args(out[i]), Kind::Or, self.meter)?;
            for child in &mut choices {
                let start = self.changes;
                let branch = self.scope(terms, &[*child], inherited, depth + 1)?;
                if self.changes != start {
                    *child = terms.and(&branch);
                }
                if terms.over_limit() {
                    return None;
                }
            }
            if self.changes != before {
                out[i] = terms.or(&choices);
            }
        }
        inherited.truncate(prefix);
        Some(out)
    }
}

/// Cheap unmetered pre-filter (bounded by `MAX_ROOTS`). Skip starting the
/// scratch graph when there is no conjunction/disjunction, no residual target,
/// no other premise, and at most one distinct guard that cannot refute itself.
fn may_apply(terms: &Terms, base: &[Term], targets: &[Term]) -> bool {
    let mut guard: Option<(Term, Comparison)> = None;
    let mut has_other_premise = false;
    let mut has_residual = false;
    for (in_target, t) in
        base.iter().map(|&t| (false, t)).chain(targets.iter().map(|&t| (true, t)))
    {
        if matches!(terms.kind(t), Kind::And | Kind::Or) {
            return true;
        }
        if let Some(fact) = Comparison::premise(terms, t) {
            if fact.is_guard(terms) {
                if guard.is_some_and(|(g, _)| g != t) {
                    return true;
                }
                guard = Some((t, fact));
            } else {
                has_other_premise = true;
            }
        } else if in_target {
            has_residual = true;
        }
    }
    let Some((_, fact)) = guard else { return false };
    has_other_premise || has_residual || !fact.is_trivial_single(terms)
}

/// A family probe can read its original assertion prefix, never replace it.
/// The entire scratch graph, including lazy path rows, dies before returning.
/// `None` is an optional decline or no change; hard stops are not declines.
pub(crate) fn simplify(
    terms: &mut Terms,
    base: &[Term],
    targets: &[Term],
    ticks: u64,
    stop: Option<&Arc<AtomicBool>>,
    telemetry: &mut CheckTelemetry,
) -> Result<Option<Vec<Term>>, HardStop> {
    if targets.is_empty() || base.len().saturating_add(targets.len()) > MAX_ROOTS {
        return Ok(None);
    }
    // Avoid starting an arithmetic pass on ordinary algebraic equalities or a
    // lone satisfiable guard with nothing else to simplify or contradict.
    if !may_apply(terms, base, targets) {
        return Ok(None);
    }
    let local = MAX_WORK - telemetry.bounds_work;
    let meter = Meter { limit: Some(ticks.min(local)), stop: stop.map(Arc::as_ref), ..Meter::default() };
    let mut pass = Pass {
        meter: &meter,
        stop,
        forward: telemetry.solve_forward,
        overlays: 0,
        discharged: 0,
        collapsed: 0,
        changes: 0,
    };
    let ceiling = terms.len().saturating_add(array::SOLVE_TERMS);
    let rewritten = terms.try_rewrite_bounded(ceiling, stop, |terms| {
        let mut facts = Vec::new();
        for t in split(terms, base, Kind::And, &meter)? {
            if let Some(fact) = Comparison::premise(terms, t) {
                facts.push(fact);
            }
        }
        let roots = pass.scope(terms, targets, &mut facts, 0)?;
        // A read-only query can decline after a hard stop, including inside
        // forwarding. Never commit even an earlier result in that case.
        (meter.charge(0) && !meter.exhausted.get() && !meter.cancelled.get()).then_some(roots)
    });
    telemetry.bounds_work += meter.spent.get();
    if rewritten.is_none() {
        // A late rollback unpublishes results, not effort. In particular,
        // prepare() and later probes must see the spent visit, alias and ITE budgets.
        pass.forward.rewritten = telemetry.solve_forward.rewritten;
        pass.forward.new_terms = telemetry.solve_forward.new_terms;
    }
    telemetry.solve_forward = pass.forward;
    if meter.cancelled.get() {
        return Err(HardStop::Cancelled);
    }
    if meter.exhausted.get() && ticks <= local {
        return Err(HardStop::TickLimit);
    }
    if rewritten.is_none() {
        telemetry.bounds_cap_exits += 1;
        return Ok(None);
    }
    telemetry.bounds_discharged += pass.discharged;
    telemetry.bounds_alias_collapsed += pass.collapsed;
    Ok(rewritten.filter(|_| pass.changes > 0))
}
