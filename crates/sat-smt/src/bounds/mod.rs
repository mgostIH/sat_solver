//! B1+: scoped equality, guarded differences and reads, for preparation only.
//!
//! In `A && R`, retain every premise in `A` verbatim, and rewrite only
//! `R` under `A`. A contradiction in `A` refutes the conjunction. Each
//! positive disjunct gets a fresh graph and forwarding memo, inheriting
//! only its enclosing conjunctions. No fact is a permanent theory lemma.

mod affine;
mod equality;
mod graph;
#[cfg(test)]
mod tests;

use crate::array::{self, ForwardEffort, ForwardOutcome, IndexRelation};
use crate::gf2_packed::HardStop;
use crate::linear_bridge::Meter;
use crate::term::FxMap;
use crate::{CheckTelemetry, Kind, Term, Terms};
use graph::{Comparison, FailKind, Graph, GraphStatus};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

const MAX_WORK: u64 = 1 << 26;
const MAX_ROOTS: usize = 512;
const MAX_VISITS: usize = 8192;
// Includes the outer conjunction as well as each visited disjunct.
const MAX_OVERLAYS: usize = 2048;
const MAX_DEPTH: usize = 8;

struct Pass<'a> {
    meter: &'a Meter<'a>,
    stop: Option<&'a Arc<AtomicBool>>,
    effort: &'a mut ForwardEffort,
    outcome: ForwardOutcome,
    committed_new_terms: usize,
    overlays: usize,
    discharged: u64,
    collapsed: u64,
    local_caps: u64,
    changes: usize,
    equalities: equality::Equalities,
}

#[derive(Default)]
struct InheritedGuards {
    extra: Vec<(Comparison, Comparison)>,
    ite: Vec<(Comparison, Comparison)>,
    disjoint: Vec<DisjointGuard>,
    protected: FxMap<Term, ()>,
}

impl InheritedGuards {
    fn snapshot(&self) -> (usize, usize, usize, Vec<Term>) {
        (self.extra.len(), self.ite.len(), self.disjoint.len(), Vec::new())
    }

    fn rollback(&mut self, snap: (usize, usize, usize, Vec<Term>)) {
        self.extra.truncate(snap.0);
        self.ite.truncate(snap.1);
        self.disjoint.truncate(snap.2);
        for key in snap.3 {
            self.protected.remove(&key);
        }
    }

    fn protect(&mut self, term: Term, added: &mut Vec<Term>) {
        if self.protected.insert(term, ()).is_none() {
            added.push(term);
        }
    }
}

enum ArmGraph<'m> {
    Refuted,
    Open(Box<Graph<'m>>),
}

type ArmPair<'m> = (ArmGraph<'m>, ArmGraph<'m>);

impl ArmGraph<'_> {
    fn prove_disequal(&self, a: Term, b: Term) -> bool {
        match self {
            Self::Refuted => true,
            Self::Open(g) => g.prove_disequal(a, b),
        }
    }
}

fn pair_disequal(ga: &ArmGraph<'_>, gb: &ArmGraph<'_>, a: Term, b: Term) -> bool {
    ga.prove_disequal(a, b) && gb.prove_disequal(a, b)
}

fn pair_comparison(ga: &ArmGraph<'_>, gb: &ArmGraph<'_>, terms: &Terms, atom: Term) -> Option<bool> {
    match (ga, gb) {
        (ArmGraph::Refuted, ArmGraph::Refuted) => None,
        (ArmGraph::Refuted, ArmGraph::Open(g)) | (ArmGraph::Open(g), ArmGraph::Refuted) => {
            g.prove_comparison_fast(terms, atom)
        }
        (ArmGraph::Open(a), ArmGraph::Open(b)) => {
            let va = a.prove_comparison_fast(terms, atom)?;
            (b.prove_comparison_fast(terms, atom) == Some(va)).then_some(va)
        }
    }
}

fn has_unresolved_read_alias(terms: &Terms, roots: &[Term], graph: &Graph<'_>, meter: &Meter<'_>) -> bool {
    let mut seen = FxMap::default();
    let mut stack = roots.to_vec();
    while let Some(t) = stack.pop() {
        if !meter.charge(1) || seen.len() > MAX_VISITS {
            return false;
        }
        if seen.insert(t, ()).is_some() {
            continue;
        }
        if terms.kind(t) == Kind::Select && terms.kind(terms.arg(t, 0)) == Kind::Store {
            let raddr = terms.arg(t, 1);
            if graph.contains(raddr) {
                let mut arr = terms.arg(t, 0);
                let mut depth = 0usize;
                while terms.kind(arr) == Kind::Store && depth < 32 {
                    let waddr = terms.arg(arr, 1);
                    if graph.contains(waddr) && !graph.prove_disequal(raddr, waddr) {
                        return true;
                    }
                    arr = terms.arg(arr, 0);
                    depth += 1;
                }
            }
        }
        for &a in terms.args(t) {
            if terms.has_stores || terms.sort(a).is_bool() {
                stack.push(a);
            }
        }
    }
    false
}

/// Build arm graphs for binary and disjoint-interval guards. Returns `Err(())`
/// on hard stop / meter exhaustion, `Ok(None)` if both arms refute (meaning
/// the enclosing scope is UNSAT), or `Ok(Some(arms))`.
fn build_arms<'m>(
    terms: &Terms,
    graph: &Graph<'m>,
    guards: &InheritedGuards,
    meter: &Meter<'m>,
) -> Result<Option<Vec<ArmPair<'m>>>, ()> {
    let mut arms = Vec::new();
    let finish_arm = |mut g: Graph<'m>| -> Result<Option<ArmGraph<'m>>, ()> {
        match g.propagate() {
            GraphStatus::Ok => Ok(Some(ArmGraph::Open(Box::new(g)))),
            GraphStatus::Refuted => Ok(Some(ArmGraph::Refuted)),
            GraphStatus::Failed(FailKind::Meter) => Err(()),
            GraphStatus::Failed(_) => Ok(None),
        }
    };
    for &(g0, g1) in &guards.extra {
        if meter.exhausted.get() || meter.cancelled.get() {
            return Err(());
        }
        let (mut ga, mut gb) = (graph.clone_fresh(), graph.clone_fresh());
        if ga.assume(terms, g0).is_none() || gb.assume(terms, g1).is_none() {
            if meter.exhausted.get() || meter.cancelled.get() {
                return Err(());
            }
            continue;
        }
        let (Some(a), Some(b)) = (finish_arm(ga)?, finish_arm(gb)?) else {
            continue;
        };
        if matches!(a, ArmGraph::Refuted) && matches!(b, ArmGraph::Refuted) {
            return Ok(None);
        }
        arms.push((a, b));
    }
    for dg in &guards.disjoint {
        if meter.exhausted.get() || meter.cancelled.get() {
            return Err(());
        }
        if dg.cond.is_some_and(|c| graph.refuted(c) != Some(true)) {
            continue;
        }
        let (mut ga, mut gb) = (graph.clone_fresh(), graph.clone_fresh());
        if !ga.is_positive(terms, dg.len_a)
            || !ga.is_positive(terms, dg.len_b)
            || ga.assume_add_le(terms, dg.a, dg.len_a, dg.b).is_none()
            || gb.assume_add_le(terms, dg.b, dg.len_b, dg.a).is_none()
        {
            if meter.exhausted.get() || meter.cancelled.get() {
                return Err(());
            }
            continue;
        }
        let (Some(a), Some(b)) = (finish_arm(ga)?, finish_arm(gb)?) else {
            continue;
        };
        if matches!(a, ArmGraph::Refuted) && matches!(b, ArmGraph::Refuted) {
            return Ok(None);
        }
        arms.push((a, b));
    }
    Ok(Some(arms))
}

fn strip_not(terms: &Terms, mut t: Term) -> Term {
    while terms.kind(t) == Kind::Not {
        t = terms.arg(t, 0);
    }
    t
}

/// A guarded modular interval-disjointness pair: when `cond` (if present) is
/// refuted, `!(a - b < len_b) && !(b - a < len_a)` with `len_a >= 1 && len_b >= 1`
/// unconditionally implies the exact integer disjunction
/// `a + len_a <= b || b + len_b <= a`.
#[derive(Clone, Copy)]
struct DisjointGuard {
    cond: Option<Comparison>,
    a: Term,
    b: Term,
    len_a: Term,
    len_b: Term,
}

fn parse_no_wrap_sub_ge(terms: &Terms, t: Term) -> Option<(Term, Term, Term, Term)> {
    // Matches `!(BvSub(a, b) < len)` and returns `(atom, a, b, len)`.
    if terms.kind(t) != Kind::Not {
        return None;
    }
    let atom = terms.arg(t, 0);
    if terms.kind(atom) != Kind::BvUlt {
        return None;
    }
    let lhs = terms.arg(atom, 0);
    let len = terms.arg(atom, 1);
    if terms.kind(lhs) != Kind::BvSub {
        return None;
    }
    let (a, b) = (terms.arg(lhs, 0), terms.arg(lhs, 1));
    let _ = Comparison::premise(terms, atom)?;
    Some((atom, a, b, len))
}

fn parse_disjoint_and(terms: &Terms, t: Term) -> Option<(Term, Term, Term, Term, Term, Term)> {
    if terms.kind(t) != Kind::And {
        return None;
    }
    let args = terms.args(t);
    if args.len() != 2 {
        return None;
    }
    let (atom0, a0, b0, len0) = parse_no_wrap_sub_ge(terms, args[0])?;
    let (atom1, a1, b1, len1) = parse_no_wrap_sub_ge(terms, args[1])?;
    if a0 == b1 && b0 == a1 {
        // `!(a0 - b0 < len_b) && !(b0 - a0 < len_a)`
        Some((atom0, atom1, a0, b0, len1, len0))
    } else {
        None
    }
}

/// Read-only De Morgan extraction of implied premises (`And`, `Not(Or)`),
/// binary disjunction guards (`Or`, `Not(And)`), guarded `Ite` premises
/// (`!(ite(c, a, b) < rhs)` when `c` can be refuted later), and guarded
/// modular interval-disjointness pairs (`Or(cond, !(a-b < len_b) && !(b-a < len_a))`).
/// Never alters AST. Any atom whose truth is exported into `facts` (or supports
/// an `ite_fact` / `disjoint_guards`) is recorded in `protected` so substitution
/// never erases its own premise.
#[allow(clippy::too_many_arguments)]
fn collect_facts(
    terms: &Terms,
    roots: &[Term],
    facts: &mut Vec<Comparison>,
    guards: &mut InheritedGuards,
    added_protected: &mut Vec<Term>,
    meter: &Meter<'_>,
) -> Option<()> {
    const MAX_GUARDS: usize = 8;
    const MAX_ITE_FACTS: usize = 8;
    const MAX_DISJOINT: usize = 8;
    let mut pending: Vec<(Term, bool)> = roots.iter().rev().map(|&t| (t, true)).collect();
    let mut seen = FxMap::default();
    let mut steps = 0usize;
    while let Some((t, pos)) = pending.pop() {
        meter.charge(1).then_some(())?;
        steps += 1;
        if steps > MAX_ROOTS * 2 || seen.insert((t, pos), ()).is_some() {
            continue;
        }
        match (terms.kind(t), pos) {
            (Kind::Not, _) => pending.push((terms.arg(t, 0), !pos)),
            (Kind::And, true) | (Kind::Or, false) => {
                if pos
                    && guards.disjoint.len() < MAX_DISJOINT
                    && let Some((atom0, atom1, a, b, len_a, len_b)) = parse_disjoint_and(terms, t)
                {
                    guards.protect(atom0, added_protected);
                    guards.protect(atom1, added_protected);
                    guards.disjoint.push(DisjointGuard { cond: None, a, b, len_a, len_b });
                }
                let args = terms.args(t);
                if args.len() <= MAX_ROOTS {
                    meter.charge(args.len()).then_some(())?;
                    pending.extend(args.iter().rev().map(|&a| (a, pos)));
                }
            }
            (Kind::Or, true) | (Kind::And, false) => {
                let args = terms.args(t);
                if args.len() == 2 {
                    if guards.extra.len() < MAX_GUARDS {
                        let parse_arm = |arm| {
                            let (atom, arm_pos) =
                                if terms.kind(arm) == Kind::Not { (terms.arg(arm, 0), !pos) } else { (arm, pos) };
                            let fact = Comparison::premise(terms, atom)?;
                            Some((strip_not(terms, atom), if arm_pos { fact } else { fact.negated() }))
                        };
                        if let (Some((atom_a, a)), Some((atom_b, b))) = (parse_arm(args[0]), parse_arm(args[1])) {
                            guards.protect(atom_a, added_protected);
                            guards.protect(atom_b, added_protected);
                            guards.extra.push((a, b));
                        }
                    }
                    if pos && guards.disjoint.len() < MAX_DISJOINT {
                        for (c_term, d_term) in [(args[0], args[1]), (args[1], args[0])] {
                            if let (Some(cond), Some((atom0, atom1, a, b, len_a, len_b))) =
                                (Comparison::premise(terms, c_term), parse_disjoint_and(terms, d_term))
                            {
                                guards.protect(strip_not(terms, c_term), added_protected);
                                guards.protect(atom0, added_protected);
                                guards.protect(atom1, added_protected);
                                guards.disjoint.push(DisjointGuard { cond: Some(cond), a, b, len_a, len_b });
                            }
                        }
                    }
                }
            }
            (Kind::BvUlt, false) if guards.ite.len() < MAX_ITE_FACTS && terms.kind(terms.arg(t, 0)) == Kind::Ite => {
                // `!(ite(c, a, b) < rhs)` gives `rhs <= b` once `c` is refuted.
                let lhs = terms.arg(t, 0);
                let rhs = terms.arg(t, 1);
                let (cond, else_arm) = (terms.arg(lhs, 0), terms.arg(lhs, 2));
                if let Some(cond_fact) = Comparison::premise(terms, cond) {
                    let else_cmp = Comparison::parse_le_from_parts(terms, rhs, else_arm);
                    if let Some(implied) = else_cmp {
                        guards.protect(t, added_protected);
                        guards.protect(strip_not(terms, cond), added_protected);
                        guards.ite.push((cond_fact, implied));
                    }
                }
            }
            _ => {
                if let Some(fact) = Comparison::premise(terms, t) {
                    guards.protect(strip_not(terms, t), added_protected);
                    facts.push(if pos { fact } else { fact.negated() });
                }
            }
        }
    }
    Some(())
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
    barriers: Option<&FxMap<Term, ()>>,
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
        if barriers.is_some_and(|b| b.contains_key(&t)) {
            continue;
        }
        visit(t)?;
        if matches!(terms.kind(t), Kind::BvUlt | Kind::BvSlt | Kind::Eq) {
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
    let atoms = residual_atoms(terms, roots, graph.meter, None, |t| {
        match terms.kind(t) {
            Kind::Select if terms.kind(terms.arg(t, 0)) == Kind::Store => {
                reads = true;
                graph.demand_address(terms, terms.arg(t, 1))?;
            }
            Kind::Store => graph.demand_address(terms, terms.arg(t, 1))?,
            Kind::BvUlt | Kind::BvSlt | Kind::Eq => {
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

fn demand_guards(terms: &Terms, guards: &InheritedGuards, graph: &mut Graph<'_>) -> Option<()> {
    for &(cond, _) in &guards.ite {
        graph.demand(terms, cond)?;
    }
    for dg in &guards.disjoint {
        if let Some(cond) = dg.cond {
            graph.demand(terms, cond)?;
        }
    }
    Some(())
}

fn scan_demands(
    terms: &Terms,
    roots: &[Term],
    guards: &InheritedGuards,
    graph: &Graph<'_>,
    meter: &Meter<'_>,
) -> Option<(Vec<Term>, bool, bool)> {
    let mut reads = false;
    let mut missing = false;
    for &(cond, _) in &guards.ite {
        if !graph.has_comparison(cond) {
            missing = true;
            break;
        }
    }
    if !missing {
        for dg in &guards.disjoint {
            if let Some(cond) = dg.cond
                && !graph.has_comparison(cond)
            {
                missing = true;
                break;
            }
        }
    }
    let atoms = residual_atoms(terms, roots, meter, None, |t| {
        match terms.kind(t) {
            Kind::Select if terms.kind(terms.arg(t, 0)) == Kind::Store => {
                reads = true;
                let addr = terms.arg(t, 1);
                if graph.supports_address(terms, addr) && !graph.contains(addr) {
                    missing = true;
                }
            }
            Kind::Store => {
                let addr = terms.arg(t, 1);
                if graph.supports_address(terms, addr) && !graph.contains(addr) {
                    missing = true;
                }
            }
            Kind::BvUlt | Kind::BvSlt | Kind::Eq => {
                if let Some(fact) = Comparison::parse(terms, t)
                    && !graph.has_comparison(fact)
                {
                    missing = true;
                }
            }
            _ => {}
        }
        Some(())
    })?;
    Some((atoms, reads, missing))
}

impl<'a> Pass<'a> {
    fn hard_stop(&self, terms: &Terms) -> bool {
        self.meter.exhausted.get()
            || self.meter.cancelled.get()
            || self.stop.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed))
            || terms.over_limit()
    }

    /// A successful call either keeps the complete conjunction or proves it
    /// impossible. Local structural graph declines skip rewriting only the
    /// current scope's residual; meter/term/overlay/depth caps return None to
    /// abort the transaction cleanly.
    fn scope(
        &mut self,
        terms: &mut Terms,
        roots: &[Term],
        inherited: &mut Vec<Comparison>,
        guards: &mut InheritedGuards,
        parent: Option<(&Graph<'a>, Option<&[ArmPair<'a>]>)>,
        depth: usize,
    ) -> Option<Vec<Term>> {
        if !(depth <= MAX_DEPTH && self.overlays < MAX_OVERLAYS) {
            return None;
        }
        self.overlays += 1;
        let mut out = split(terms, roots, Kind::And, self.meter)?;
        let prefix = inherited.len();
        let mut guard_snap = guards.snapshot();
        let mut residual = Vec::new();
        let mut slots = Vec::new();
        let mut disjunctions = Vec::new();
        for (i, &t) in out.iter().enumerate() {
            if let Some(fact) = Comparison::premise(terms, t) {
                if [fact.left(), fact.right()]
                    .into_iter()
                    .any(|a| terms.kind(graph::strip_zext(terms, a)) == Kind::Select)
                {
                    guards.protect(strip_not(terms, t), &mut guard_snap.3);
                }
                inherited.push(fact);
            } else if terms.kind(t) == Kind::Or {
                disjunctions.push(i);
            } else if !self.equalities.protects(t) {
                slots.push(i);
                residual.push(t);
            }
        }
        // Extract read-only De Morgan facts from residual `Not(Or)`/`Not(And)`
        // and binary/disjoint/ITE guards without changing AST. Every source
        // atom stays an opaque barrier in both forwarding and substitution so
        // no premise ever erases or rewrites its own descendants.
        collect_facts(terms, &residual, inherited, guards, &mut guard_snap.3, self.meter)?;
        let or_roots: Vec<Term> = disjunctions.iter().map(|&i| out[i]).collect();
        collect_facts(terms, &or_roots, &mut Vec::new(), guards, &mut guard_snap.3, self.meter)?;
        self.meter.charge(inherited.len()).then_some(())?;
        let added_facts = inherited.len() > prefix;
        let added_guards = guards.extra.len() > guard_snap.0
            || guards.ite.len() > guard_snap.1
            || guards.disjoint.len() > guard_snap.2;
        if inherited.iter().any(|fact| fact.is_guard(terms)) || !self.equalities.is_empty() {
            let mut owned_graph: Option<Graph<'a>> = None;
            let mut local_ok = true;
            let mut refuted = false;
            let mut atoms = Vec::new();
            let mut reads = false;
            let mut reused_parent = false;
            if let Some((p_graph, _)) = parent
                && !added_facts
                && !added_guards
            {
                match scan_demands(terms, &residual, guards, p_graph, self.meter) {
                    Some((a, r, false)) => {
                        atoms = a;
                        reads = r;
                        reused_parent = true;
                    }
                    Some((_, _, true)) => {
                        let mut g = Graph::new(self.meter);
                        for &fact in inherited.iter() {
                            if g.assume(terms, fact).is_none() {
                                if self.hard_stop(terms) || g.last_fail() == FailKind::Meter {
                                    return None;
                                }
                                local_ok = false;
                                break;
                            }
                        }
                        if local_ok && demand_guards(terms, guards, &mut g).is_none() {
                            if self.hard_stop(terms) || g.last_fail() == FailKind::Meter {
                                return None;
                            }
                            local_ok = false;
                        }
                        if local_ok {
                            match demands(terms, &residual, &mut g) {
                                Some((a, r)) => {
                                    atoms = a;
                                    reads = r;
                                    owned_graph = Some(g);
                                }
                                None => {
                                    if self.hard_stop(terms) || g.last_fail() == FailKind::Meter {
                                        return None;
                                    }
                                    local_ok = false;
                                }
                            }
                        }
                    }
                    None => {
                        if self.hard_stop(terms) {
                            return None;
                        }
                        local_ok = false;
                    }
                }
            } else {
                // Start from a fresh graph containing only active `inherited` premises
                // rather than inheriting unrelated residual vertices from parent scopes.
                let mut g = Graph::new(self.meter);
                for &fact in inherited.iter() {
                    if g.assume(terms, fact).is_none() {
                        if self.hard_stop(terms) || g.last_fail() == FailKind::Meter {
                            return None;
                        }
                        local_ok = false;
                        break;
                    }
                }
                if local_ok && demand_guards(terms, guards, &mut g).is_none() {
                    if self.hard_stop(terms) || g.last_fail() == FailKind::Meter {
                        return None;
                    }
                    local_ok = false;
                }
                if local_ok {
                    match demands(terms, &residual, &mut g) {
                        Some((a, r)) => {
                            atoms = a;
                            reads = r;
                        }
                        None => {
                            if self.hard_stop(terms) || g.last_fail() == FailKind::Meter {
                                return None;
                            }
                            local_ok = false;
                        }
                    }
                }
                if local_ok {
                    owned_graph = Some(g);
                }
            }
            if local_ok && !reused_parent {
                let g = owned_graph.as_mut().expect("owned graph");
                match g.propagate() {
                    GraphStatus::Ok => {}
                    GraphStatus::Refuted => refuted = true,
                    GraphStatus::Failed(FailKind::Meter) => return None,
                    GraphStatus::Failed(_) => {
                        if self.hard_stop(terms) {
                            return None;
                        }
                        local_ok = false;
                    }
                }
                if local_ok && !refuted {
                    // Unlock `!(ite(n == 0, base, base + n - 1) < base)` once `n == 0` is refuted.
                    // Unlocked facts remain valid for child disjunctions too because the
                    // guarded source atoms stay protected in `guards.protected`.
                    let mut ite_added = false;
                    for &(cond, implied) in &guards.ite {
                        if g.refuted(cond) == Some(true) {
                            if g.assume(terms, implied).is_some() {
                                inherited.push(implied);
                                ite_added = true;
                            } else if self.hard_stop(terms) || g.last_fail() == FailKind::Meter {
                                return None;
                            } else {
                                local_ok = false;
                                break;
                            }
                        }
                    }
                    if ite_added {
                        match g.propagate() {
                            GraphStatus::Ok => {}
                            GraphStatus::Refuted => refuted = true,
                            GraphStatus::Failed(FailKind::Meter) => return None,
                            GraphStatus::Failed(_) => {
                                if self.hard_stop(terms) {
                                    return None;
                                }
                                local_ok = false;
                            }
                        }
                    }
                }
                if local_ok && !refuted {
                    for &fact in inherited.iter() {
                        if g.refuted(fact) == Some(true) || g.is_refuted() {
                            refuted = true;
                            break;
                        }
                        if self.hard_stop(terms) {
                            return None;
                        }
                    }
                }
            }
            if !local_ok {
                self.local_caps += 1;
            }
            if refuted {
                self.discharged += 1;
                self.changes += 1;
                guards.rollback(guard_snap);
                inherited.truncate(prefix);
                return Some(vec![terms.ff()]);
            }
            let active_graph: Option<&Graph<'a>> =
                if local_ok { if reused_parent { parent.map(|(g, _)| g) } else { owned_graph.as_ref() } } else { None };
            let usable_parent_arms = if reused_parent { parent.and_then(|(_, pa)| pa) } else { None };
            let mut owned_arms: Option<Vec<ArmPair<'a>>> = None;
            if let Some(graph) = active_graph {
                let has_arm_guards = !guards.extra.is_empty() || !guards.disjoint.is_empty();
                let mut filtered_atoms = false;
                if reads {
                    if usable_parent_arms.is_none()
                        && has_arm_guards
                        && has_unresolved_read_alias(terms, &residual, graph, self.meter)
                    {
                        match build_arms(terms, graph, guards, self.meter) {
                            Ok(Some(built)) => owned_arms = Some(built),
                            Ok(None) => {
                                self.discharged += 1;
                                self.changes += 1;
                                guards.rollback(guard_snap);
                                inherited.truncate(prefix);
                                return Some(vec![terms.ff()]);
                            }
                            Err(()) => return None,
                        }
                    }
                    let cur_arms = owned_arms.as_deref().or(usable_parent_arms);
                    let hits = std::cell::Cell::new(0);
                    let alias = |a, b| {
                        let answer = if graph.prove_disequal(a, b)
                            || (graph.contains(a)
                                && graph.contains(b)
                                && cur_arms.is_some_and(|list| list.iter().any(|(ga, gb)| pair_disequal(ga, gb, a, b))))
                        {
                            IndexRelation::ProvedDifferent
                        } else if graph.prove_equal(a, b) {
                            IndexRelation::ProvedEqual
                        } else {
                            self.equalities.index(a, b)
                        };
                        hits.set(
                            hits.get()
                                + u64::from(matches!(
                                    answer,
                                    IndexRelation::ProvedEqual | IndexRelation::ProvedDifferent
                                )),
                        );
                        answer
                    };
                    if let Some((forwarded, outcome)) = array::forward_roots_with(
                        terms,
                        &residual,
                        self.stop,
                        self.effort,
                        self.committed_new_terms.saturating_add(self.outcome.new_terms as usize),
                        Some(&alias),
                        Some(&guards.protected),
                    ) {
                        self.outcome.accumulate(outcome);
                        self.collapsed += hits.get();
                        self.changes += 1;
                        residual = forwarded;
                        // A skipped store can drop its whole value cone. Do not
                        // count or substitute comparisons no longer reachable
                        // or nested inside protected premises.
                        atoms = match residual_atoms(
                            terms,
                            &residual,
                            self.meter,
                            (!guards.protected.is_empty()).then_some(&guards.protected),
                            |_| Some(()),
                        ) {
                            Some(v) => v,
                            None => {
                                if self.hard_stop(terms) {
                                    return None;
                                }
                                Vec::new()
                            }
                        };
                        filtered_atoms = true;
                    } else if self.hard_stop(terms) {
                        return None;
                    }
                    for (slot, t) in slots.iter().zip(residual.iter()) {
                        out[*slot] = *t;
                    }
                }
                if !filtered_atoms && !guards.protected.is_empty() {
                    // Exclude atoms reachable only beneath protected premise barriers
                    // so they are never counted as discharged or rewritten, even when
                    // forwarding was a no-op or returned `None`.
                    atoms = match residual_atoms(terms, &residual, self.meter, Some(&guards.protected), |_| Some(())) {
                        Some(v) => v,
                        None => {
                            if self.hard_stop(terms) {
                                return None;
                            }
                            Vec::new()
                        }
                    };
                }
                if self.meter.charge(guards.protected.len()) {
                    let mut memo: FxMap<Term, Term> = guards.protected.keys().map(|&p| (p, p)).collect();
                    let mut rewrite = false;
                    let mut need_arms_for_cmp = false;
                    let mut unresolved = Vec::new();
                    let cur_arms = owned_arms.as_deref().or(usable_parent_arms);
                    for atom in atoms {
                        if guards.protected.contains_key(&atom) {
                            continue;
                        }
                        if let Some(value) = graph.prove_comparison(terms, atom) {
                            memo.insert(atom, terms.bool_val(value));
                            self.discharged += 1;
                            self.changes += 1;
                            rewrite = true;
                        } else if has_arm_guards {
                            if let Some(list) = cur_arms {
                                if let Some(value) =
                                    list.iter().find_map(|(ga, gb)| pair_comparison(ga, gb, terms, atom))
                                {
                                    memo.insert(atom, terms.bool_val(value));
                                    self.discharged += 1;
                                    self.changes += 1;
                                    rewrite = true;
                                }
                            } else {
                                need_arms_for_cmp = true;
                                unresolved.push(atom);
                            }
                        }
                    }
                    if need_arms_for_cmp && !unresolved.is_empty() {
                        match build_arms(terms, graph, guards, self.meter) {
                            Ok(Some(built)) => {
                                for atom in unresolved {
                                    if let Some(value) =
                                        built.iter().find_map(|(ga, gb)| pair_comparison(ga, gb, terms, atom))
                                    {
                                        memo.insert(atom, terms.bool_val(value));
                                        self.discharged += 1;
                                        self.changes += 1;
                                        rewrite = true;
                                    }
                                }
                                owned_arms = Some(built);
                            }
                            Ok(None) => {
                                self.discharged += 1;
                                self.changes += 1;
                                guards.rollback(guard_snap);
                                inherited.truncate(prefix);
                                return Some(vec![terms.ff()]);
                            }
                            Err(()) => return None,
                        }
                    }
                    if rewrite {
                        for (slot, t) in slots.into_iter().zip(residual) {
                            out[slot] = terms.substitute_one_metered::<true>(t, &mut memo, |ts, n| {
                                self.meter.charge(n) && !ts.over_limit()
                            })?;
                        }
                    }
                } else if self.hard_stop(terms) {
                    return None;
                }
            }
            let child_parent = active_graph.map(|g| (g, owned_arms.as_deref().or(usable_parent_arms)));
            for i in disjunctions {
                if self.equalities.protects(out[i]) {
                    continue;
                }
                let before = self.changes;
                let mut choices = split(terms, terms.args(out[i]), Kind::Or, self.meter)?;
                for child in &mut choices {
                    let start = self.changes;
                    let branch = self.scope(terms, &[*child], inherited, guards, child_parent, depth + 1)?;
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
        } else {
            for i in disjunctions {
                if self.equalities.protects(out[i]) {
                    continue;
                }
                let before = self.changes;
                let mut choices = split(terms, terms.args(out[i]), Kind::Or, self.meter)?;
                for child in &mut choices {
                    let start = self.changes;
                    let branch = self.scope(terms, &[*child], inherited, guards, parent, depth + 1)?;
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
        }
        guards.rollback(guard_snap);
        inherited.truncate(prefix);
        Some(out)
    }
}

/// Leave repeated uses of one free comparison in Boolean clauses to the
/// embedded-anchor pass. There is no second word relation to combine with
/// it, and building a child graph per occurrence duplicates that pass.
fn propositional_only(terms: &Terms, base: &[Term], targets: &[Term]) -> bool {
    let mut comparison = None;
    let mut left = MAX_ROOTS;
    for &root in base.iter().chain(targets) {
        let clause = if terms.kind(root) == Kind::Or { terms.args(root) } else { std::slice::from_ref(&root) };
        let Some(rest) = left.checked_sub(clause.len()) else { return false };
        left = rest;
        for &literal in clause {
            let atom = strip_not(terms, literal);
            match terms.kind(atom) {
                Kind::Var(_) | Kind::Bool(_) => {}
                Kind::BvSlt | Kind::BvUlt => {
                    if comparison.is_some_and(|prior| prior != atom)
                        || !Comparison::parse(terms, literal).is_some_and(|c| c.is_trivial_single(terms))
                    {
                        return false;
                    }
                    comparison = Some(atom);
                }
                _ => return false,
            }
        }
    }
    true
}

/// Cheap unmetered pre-filter (bounded by `MAX_ROOTS`). Skip starting the
/// scratch graph when there is no conjunction/disjunction, no residual target,
/// no other premise, and at most one distinct guard that cannot refute itself.
fn may_apply(terms: &Terms, base: &[Term], targets: &[Term]) -> bool {
    let mut guard: Option<(Term, Comparison)> = None;
    let mut has_other_premise = false;
    let mut has_residual = false;
    for (in_target, t) in base.iter().map(|&t| (false, t)).chain(targets.iter().map(|&t| (true, t))) {
        if matches!(terms.kind(t), Kind::And | Kind::Or) {
            return true;
        }
        let atom = strip_not(terms, t);
        if terms.kind(atom) == Kind::Eq {
            let args = terms.args(atom);
            // A lone constant binding beside pure parity obligations is
            // already handled by substitution. Do not spend the packed
            // algebraic pass's allowance traversing an unrelated XOR DAG.
            let shared = t == atom
                && base.len() + targets.len() > 1
                && (terms.has_stores || args.iter().all(|&a| !matches!(terms.kind(a), Kind::Const(_))));
            let consumer = args.iter().any(|&a| matches!(terms.kind(a), Kind::Apply(_) | Kind::Select));
            let sum_pair = t != atom && args.iter().all(|&a| matches!(terms.kind(a), Kind::BvAdd | Kind::BvSub));
            if shared || sum_pair || (consumer && base.len() + targets.len() > 1) {
                return true;
            }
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
    if !may_apply(terms, base, targets) || propositional_only(terms, base, targets) {
        return Ok(None);
    }
    let local = MAX_WORK - telemetry.bounds_work;
    let meter = Meter { limit: Some(ticks.min(local)), stop: stop.map(Arc::as_ref), ..Meter::default() };
    let mut effort = ForwardEffort::from_stats(telemetry.solve_forward);
    let committed_new_terms = telemetry.solve_forward.new_terms as usize;
    let mut pass = Pass {
        meter: &meter,
        stop,
        effort: &mut effort,
        outcome: ForwardOutcome::default(),
        committed_new_terms,
        overlays: 0,
        discharged: 0,
        collapsed: 0,
        local_caps: 0,
        changes: 0,
        equalities: equality::Equalities::default(),
    };
    let ceiling = terms.len().saturating_add(array::SOLVE_TERMS);
    let mut unchanged = false;
    let rewritten = terms.try_rewrite_bounded(ceiling, stop, |terms| {
        let mut facts = Vec::new();
        let base = split(terms, base, Kind::And, &meter)?;
        for &t in &base {
            if let Some(fact) = Comparison::premise(terms, t) {
                facts.push(fact);
            }
        }
        let mut guards = InheritedGuards::default();
        let targets = split(terms, targets, Kind::And, &meter)?;
        pass.equalities = equality::Equalities::build(terms, &base, &targets, &meter)?;
        let lemmas = pass.equalities.lemmas(terms, &meter)?;
        facts.extend(lemmas.iter().filter_map(|&lemma| Comparison::premise(terms, lemma)));
        let mut roots = pass.scope(terms, &targets, &mut facts, &mut guards, None, 0)?;
        if !lemmas.is_empty() && !roots.iter().any(|&r| terms.bool_value(r) == Some(false)) {
            pass.changes += lemmas.len();
            roots.extend(lemmas);
        }
        // A read-only query can decline after a hard stop, including inside
        // forwarding. Never commit even an earlier result in that case.
        if !meter.charge(0) || meter.exhausted.get() || meter.cancelled.get() || terms.over_limit() {
            return None;
        }
        // While inspecting conditional sources we may have interned a
        // negated guard. It belongs to the speculative rewrite, not to the
        // persistent family, unless a consequence was actually committed.
        unchanged = pass.changes == 0;
        (!unchanged).then_some(roots)
    });
    let (outcome, discharged, collapsed, local_caps) = (pass.outcome, pass.discharged, pass.collapsed, pass.local_caps);
    telemetry.bounds_work += meter.spent.get();
    // Irreversible effort always persists; staged rewrite outcomes commit only
    // when the enclosing transaction succeeds.
    effort.apply_to(&mut telemetry.solve_forward);
    if rewritten.is_some() {
        outcome.commit_to(&mut telemetry.solve_forward);
    }
    if meter.cancelled.get() || stop.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
        return Err(HardStop::Cancelled);
    }
    if meter.exhausted.get() && ticks <= local {
        return Err(HardStop::TickLimit);
    }
    if rewritten.is_none() && !unchanged {
        telemetry.bounds_cap_exits += 1;
        return Ok(None);
    }
    telemetry.bounds_discharged += discharged;
    telemetry.bounds_alias_collapsed += collapsed;
    telemetry.bounds_cap_exits += local_caps;
    Ok(rewritten)
}
