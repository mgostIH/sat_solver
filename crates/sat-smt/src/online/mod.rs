//! Opt-in, query-scoped DPLL(T). Stable proxy variables separate the
//! frozen atom view from Tseitin sharing and signed/constant gate outputs.
//! All conclusions are conditional; no search clause enters a Boolean proof.

mod array;
mod diff;
mod euf;
mod ledger;
#[cfg(test)]
mod tests;

pub(crate) use array::link;
pub use ledger::{AtomBinding, FreshWitness, LedgerLemma, LemmaId, RawLiteral, Rule, TheoryLemmaLedger, TheoryLiteral};

use crate::blast::{Blaster, GateLimit, Sink};
use crate::solver::SearchSink;
use crate::term::FxMap;
use crate::{Config, Kind, Term, Terms};
use array::Arrays;
use diff::Graph;
use euf::Euf;
use sat_cdcl::theory::{
    AtomRegistry, ExternalTheory, FinalCheck, Propagation, RootExpansion, TheoryBudget, TheoryLemma, TheorySession,
};
use sat_types::{Lit, Status, Var};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

// A large query can still use the complete candidate loop. At a registration
// cap discard the entire optional view, never a partial term or definition.
const MAX_NODES: usize = 8192;
const MAX_OPERANDS: usize = 32768;
const MAX_ATOMS: usize = 4096;
const MAX_LEMMAS: usize = 4096;
pub(crate) const MAX_LITERALS: usize = 1 << 16;

type Node = usize;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OnlineStats {
    pub setup_ticks: u64,
    pub atoms: u64,
    pub registration_declined: bool,
    pub observations: u64,
    pub rollbacks: u64,
    pub merges: u64,
    pub relaxations: u64,
    pub guarded_edges: u64,
    pub integer_exchanges: u64,
    pub propagations: u64,
    pub conflicts: u64,
    pub root_expansions: u64,
    pub lemmas: u64,
    pub candidates: u64,
}

#[derive(Debug)]
enum Stop {
    Limit,
    Interrupted,
}

trait Charge {
    fn spend(&mut self, work: usize) -> Result<(), Stop>;
}

impl Charge for TheoryBudget {
    fn spend(&mut self, work: usize) -> Result<(), Stop> {
        self.charge(work as u64).then_some(()).ok_or(Stop::Limit)
    }
}

impl Charge for u64 {
    fn spend(&mut self, work: usize) -> Result<(), Stop> {
        if let Some(left) = self.checked_sub(work as u64) {
            *self = left;
            Ok(())
        } else {
            *self = 0;
            Err(Stop::Limit)
        }
    }
}

#[derive(Default)]
struct Plan {
    nodes: Vec<Term>,
    ids: FxMap<Term, Node>,
    operands: usize,
    atoms: Vec<Term>,
    slots: FxMap<Term, Lit>,
    equalities: Vec<(Node, Node, Lit)>,
}

impl Plan {
    fn atom(&mut self, t: Term) -> Result<Lit, Stop> {
        if let Some(&lit) = self.slots.get(&t) {
            return Ok(lit);
        }
        if self.atoms.len() == MAX_ATOMS {
            return Err(Stop::Limit);
        }
        let lit = Var::from_index(self.atoms.len() as u32).positive();
        self.atoms.push(t);
        self.slots.insert(t, lit);
        Ok(lit)
    }

    fn add(&mut self, ts: &Terms, root: Term, meter: &mut impl Charge) -> Result<(), Stop> {
        let mut stack = vec![root];
        while let Some(t) = stack.pop() {
            meter.spend(1)?;
            if self.ids.contains_key(&t) {
                continue;
            }
            let args = ts.eval_args(t);
            self.operands += args.len();
            if self.nodes.len() >= MAX_NODES || self.operands > MAX_OPERANDS {
                return Err(Stop::Limit);
            }
            meter.spend(4 + args.len())?;
            self.ids.insert(t, self.nodes.len());
            self.nodes.push(t);
            stack.extend(args.iter().rev().copied());
            match ts.kind(t) {
                Kind::Eq if ts.sort(args[0]).is_bv() || ts.sort(args[0]).is_array() => {
                    self.atom(t)?;
                }
                Kind::BvUlt | Kind::BvSlt => {
                    self.atom(t)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn value(values: &[i8], lit: Lit) -> i8 {
    let v = values[lit.var().index()];
    if lit.is_negative() { -v } else { v }
}

#[derive(Debug)]
struct Explanation {
    rule: Rule,
    premises: Vec<Lit>,
    conclusion: Option<Lit>,
}

impl Explanation {
    fn new(rule: Rule) -> Self {
        Self { rule, premises: Vec::new(), conclusion: None }
    }
}

struct Mark {
    position: usize,
    atom: usize,
    euf: usize,
    graph: usize,
}

struct Adapter {
    ledger: TheoryLemmaLedger,
    stats: OnlineStats,
    euf: Euf,
    graph: Graph,
    arrays: Arrays,
    equations: Vec<Option<(Node, Node)>>,
    values: Vec<i8>,
    trail: Vec<Mark>,
    observed: usize,
    dirty: bool,
    conflict: Option<(usize, Explanation)>,
    stopped: bool,
}

impl Adapter {
    fn prepare(
        ts: &mut Terms,
        roots: &[Term],
        assumptions: &[Term],
        terminate: Option<&Arc<AtomicBool>>,
        meter: &mut impl Charge,
    ) -> Result<Self, Stop> {
        let poll = || {
            if terminate.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err(Stop::Interrupted);
            }
            Ok(())
        };
        let mut plan = Plan::default();
        for &root in roots {
            poll()?;
            plan.add(ts, root, meter)?;
        }
        poll()?;
        let arrays = Arrays::register(ts, &mut plan, meter)?;
        let n = plan.atoms.len();
        meter.spend(n * (10 + n.max(1).ilog2() as usize) + assumptions.len())?;
        let mut equations = vec![None; n];
        for (slot, &t) in plan.atoms.iter().enumerate() {
            poll()?;
            if ts.kind(t) == Kind::Eq {
                let a = ts.arg(t, 0);
                if ts.sort(a).is_bv() || ts.sort(a).is_array() {
                    let (x, y) = (plan.ids[&a], plan.ids[&ts.arg(t, 1)]);
                    equations[slot] = Some((x, y));
                    plan.equalities.push((x, y, plan.slots[&t]));
                }
            }
        }
        let adapter = Self {
            ledger: TheoryLemmaLedger::new(ts, &plan, assumptions, poll)?,
            stats: OnlineStats { atoms: n as u64, ..OnlineStats::default() },
            euf: Euf::new(ts, &plan, meter)?,
            graph: Graph::new(ts, &plan, meter)?,
            arrays,
            equations,
            values: vec![0; n],
            trail: Vec::new(),
            observed: 0,
            dirty: true,
            conflict: None,
            stopped: false,
        };
        poll()?;
        Ok(adapter)
    }

    fn fallback(ts: &mut Terms, terminate: Option<&Arc<AtomicBool>>, ticks: &mut u64) -> Result<Self, GateLimit> {
        let mut empty = Self::prepare(ts, &[], &[], terminate, ticks).map_err(|stop| match stop {
            Stop::Interrupted => GateLimit::Interrupted,
            Stop::Limit => GateLimit::Ticks,
        })?;
        empty.stats.registration_declined = true;
        Ok(empty)
    }

    fn push(&mut self, lit: Lit, meter: &mut impl Charge) -> Result<(), Stop> {
        let atom = lit.var().index();
        meter.spend(8)?;
        self.trail.push(Mark { position: self.observed, atom, euf: self.euf.mark(), graph: self.graph.mark() });
        self.values[atom] = if lit.is_negative() { -1 } else { 1 };
        self.stats.observations += 1;
        self.dirty = true;
        if self.conflict.is_some() {
            return Ok(());
        }
        let mut clash = None;
        if let Some((a, b)) = self.equations[atom] {
            clash = if lit.is_negative() {
                self.euf.disequal(a, b, lit, meter)?
            } else {
                self.euf.merge(a, b, euf::Reason::Literal(lit), meter)?
            };
        }
        if clash.is_none() {
            clash = self.graph.observe(lit, &self.values, &mut self.euf, meter)?;
        }
        if let Some(why) = clash {
            self.conflict = Some((self.observed, why));
        }
        Ok(())
    }

    fn next(&mut self, meter: &mut impl Charge) -> Result<Propagation, Stop> {
        if self.stopped {
            return Err(Stop::Limit);
        }
        if !self.dirty {
            return Ok(Propagation::None);
        }
        if let Some((_, why)) = &self.conflict {
            meter.spend(why.premises.len())?;
            let copy = Explanation { premises: why.premises.clone(), rule: why.rule, conclusion: None };
            return self.emit(copy, meter);
        }
        if self.arrays.demand(&self.values, meter)? {
            return Ok(Propagation::NeedRootExpansion);
        }
        if let Some(why) = self.arrays.implication(&self.values, &self.euf, meter)? {
            return self.emit(why, meter);
        }
        if let Some(why) = self.graph.implication(&self.values, meter)? {
            return self.emit(why, meter);
        }
        for (i, &pair) in self.equations.iter().enumerate() {
            meter.spend(1)?;
            if self.values[i] == 0
                && let Some((a, b)) = pair
                && let Some((same, mut why)) = self.euf.relation(a, b, meter)?
            {
                let lit = self.ledger.atoms[i].boolean;
                why.conclusion = Some(if same { lit } else { !lit });
                return self.emit(why, meter);
            }
        }
        self.dirty = false;
        Ok(Propagation::None)
    }

    fn emit(&mut self, mut why: Explanation, meter: &mut impl Charge) -> Result<Propagation, Stop> {
        let n = why.premises.len();
        meter.spend(3 + n * (6 + n.max(1).ilog2() as usize))?;
        why.premises.sort_unstable();
        why.premises.dedup();
        if self.ledger.entries.len() >= MAX_LEMMAS || self.ledger.literals + why.premises.len() + 1 > MAX_LITERALS {
            return Err(Stop::Limit);
        }
        let lemma_id = self.ledger.record(why.rule, &why.premises, why.conclusion, None);
        Ok(match why.conclusion {
            Some(conclusion) => Propagation::Implication { antecedents: why.premises, conclusion, lemma_id },
            None => Propagation::Conflict { antecedents: why.premises, lemma_id },
        })
    }
}

impl ExternalTheory for Adapter {
    fn observe(&mut self, registry: &AtomRegistry, trail: &[Lit], _: &[usize], budget: &mut TheoryBudget) {
        if !budget.charge(trail.len() as u64) {
            return;
        }
        for &lit in trail {
            self.observed += 1;
            let i = lit.var().index();
            if i < self.values.len()
                && (registry.atoms().get(i) != Some(&self.ledger.atoms[i].boolean) || self.push(lit, budget).is_err())
            {
                self.stopped = true;
                return;
            }
        }
    }

    fn propagate(&mut self, budget: &mut TheoryBudget) -> Propagation {
        self.next(budget).unwrap_or(Propagation::Exhausted)
    }

    fn backtrack(&mut self, retained: usize, _: usize) {
        self.observed = retained;
        self.dirty = true;
        if self.conflict.as_ref().is_some_and(|(at, _)| *at > retained) {
            self.conflict = None;
        }
        while self.trail.last().is_some_and(|m| m.position > retained) {
            let mark = self.trail.pop().unwrap();
            self.values[mark.atom] = 0;
            self.graph.rollback(mark.graph);
            self.euf.rollback(mark.euf);
            self.stats.rollbacks += 1;
        }
    }

    fn expand_root(&mut self, next_var: u32, budget: &mut TheoryBudget) -> Option<RootExpansion> {
        if self.ledger.entries.len() >= MAX_LEMMAS || self.ledger.literals + 2 > MAX_LITERALS {
            return None;
        }
        let (eq, fresh) = self.arrays.expand(next_var, budget)?;
        let q = fresh.read_equal;
        let id = self.ledger.record(Rule::Extensionality, &[!eq], Some(!q), Some(fresh));
        Some(RootExpansion {
            new_vars: fresh.width + 1,
            atoms: vec![q],
            definitions: vec![TheoryLemma { lemma_id: id, clause: vec![eq, !q] }],
        })
    }

    fn final_check(&mut self, candidate: &[bool], budget: &mut TheoryBudget) -> FinalCheck {
        // Consistent only for the watched fragment. SearchSession still has
        // to link fresh definitions, refine, reconstruct and validate.
        if candidate.len() < self.values.len()
            || !budget.charge(self.values.len() as u64)
            || self.stopped
            || self.conflict.is_some()
            || self.dirty
            || self.values.iter().zip(candidate).any(|(&v, &b)| v != if b { 1 } else { -1 })
        {
            return FinalCheck::Incomplete;
        }
        self.stats.candidates += 1;
        FinalCheck::Consistent
    }
}

pub(crate) struct OnlineSink {
    session: TheorySession<Adapter>,
    linked: usize,
}

impl OnlineSink {
    pub fn new(
        ts: &mut Terms,
        roots: &[Term],
        assumptions: &[Term],
        config: &Config,
        terminate: Option<&Arc<AtomicBool>>,
        ticks: &mut u64,
    ) -> Result<Self, GateLimit> {
        let start = *ticks;
        let mut adapter = match Adapter::prepare(ts, roots, assumptions, terminate, ticks) {
            Ok(adapter) => adapter,
            Err(Stop::Interrupted) => return Err(GateLimit::Interrupted),
            Err(Stop::Limit) if *ticks == 0 => return Err(GateLimit::Ticks),
            Err(Stop::Limit) => Adapter::fallback(ts, terminate, ticks)?,
        };
        adapter.stats.setup_ticks = start - *ticks;
        let registry =
            AtomRegistry::new(adapter.ledger.atoms.iter().map(|a| a.boolean)).expect("one stable atom per proxy");
        let mut session = TheorySession::new(config.cdcl.clone(), registry, adapter);
        if let Some(flag) = terminate {
            session.set_terminate_flag(flag.clone());
            if flag.load(Ordering::Relaxed) {
                return Err(GateLimit::Interrupted);
            }
        }
        Ok(Self { session, linked: 0 })
    }

    pub fn bind(ts: &Terms, b: &mut Blaster<Self>) -> Result<(), GateLimit> {
        for i in 0..b.sink.session.theory().ledger.atoms.len() {
            let binding = &b.sink.session.theory().ledger.atoms[i];
            let (atom, t) = (binding.boolean, binding.term);
            b.blast(ts, t)?;
            let lit = b.lit(t);
            b.add_batch_clause([!atom, lit], 2)?;
            b.add_batch_clause([atom, !lit], 1)?;
        }
        Ok(())
    }

    pub fn finish(self) -> (OnlineStats, TheoryLemmaLedger) {
        // Each proposal here has exactly one clause. A rejected or cancelled
        // proposal did not enter CDCL and must not enter the published ledger.
        let installed = self.session.installed().len();
        let Adapter { mut ledger, mut stats, euf, graph, .. } = self.session.into_theory();
        ledger.entries.truncate(installed);
        stats.merges = euf.merges;
        stats.relaxations = graph.relaxations;
        stats.integer_exchanges = graph.exchanges;
        stats.guarded_edges = graph.guarded;
        stats.lemmas = installed as u64;
        for lemma in &ledger.entries {
            if lemma.fresh.is_some() {
                stats.root_expansions += 1;
            } else if lemma.conclusion.is_some() {
                stats.propagations += 1;
            } else {
                stats.conflicts += 1;
            }
        }
        (stats, ledger)
    }
}

impl Sink for OnlineSink {
    fn new_var(&mut self) -> Var {
        // Root expansions also consume variable numbers.
        let next = self.session.solver().num_vars();
        self.session.ensure_vars(next + 1);
        Var::from_index(next)
    }

    fn add_clause(&mut self, lits: &[Lit]) {
        self.session.add_clause(lits);
    }

    fn add_clause_bounded(&mut self, lits: &[Lit], ticks: u64) -> Result<(), GateLimit> {
        self.session.add_clause_bounded(lits, ticks).map(|_| ()).map_err(|_| GateLimit::Ticks)
    }

    fn work_ticks(&self) -> u64 {
        self.session.solver().stats().work_ticks()
    }
}

impl SearchSink for OnlineSink {
    fn solver(&self) -> &sat_cdcl::Solver {
        self.session.solver()
    }

    fn solve(&mut self, assumptions: &[Lit], remaining: Option<u64>) -> Status {
        self.session.solve_with_assumptions(assumptions, remaining.unwrap_or(u64::MAX))
    }

    fn deferred(&self, eq: Term) -> bool {
        self.session.theory().arrays.deferred.contains_key(&eq)
    }

    fn pending(&mut self) -> Option<(Term, FreshWitness)> {
        let expansion = self.session.theory().arrays.expanded(self.linked)?;
        self.linked += 1;
        Some(expansion)
    }
}
