//! Dedicated incremental Boolean search with a trusted external theory.
//!
//! The theory owns the interpretation and validity of its clauses. In
//! particular every persistent lemma must include all guards, even when
//! derived under assumptions. CDCL checks the Boolean explanation, not
//! the semantic theorem. This session cannot export DRAT or unqualified
//! Boolean learnt clauses. Ordinary `Solver` searches have no callbacks.

use super::{ClauseRef, Config, CutSweep, Episode, Solver, insertion_ticks};
use sat_types::{Lit, Status, Var};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

#[cfg(test)]
mod tests;

// A bad proposal must not trigger unbounded allocations even when the
// caller passes u64::MAX. Counts include auxiliary variables and clauses.
const MAX_BATCH: usize = 1 << 16;

/// One oriented literal per atom. Slots are ordered by variable, stable for
/// the session, and extended only by a committed root expansion.
#[derive(Debug, Clone, Default)]
pub struct AtomRegistry {
    atoms: Vec<Lit>,
}

impl AtomRegistry {
    /// Reject duplicate variables, including opposite orientations.
    pub fn new(atoms: impl IntoIterator<Item = Lit>) -> Result<Self, Lit> {
        let mut atoms: Vec<_> = atoms.into_iter().collect();
        atoms.sort_unstable();
        for (i, &lit) in atoms.iter().enumerate() {
            if lit.var().index() > Var::MAX_INDEX as usize || (i > 0 && atoms[i - 1].var() == lit.var()) {
                return Err(lit);
            }
        }
        Ok(Self { atoms })
    }

    pub fn atoms(&self) -> &[Lit] {
        &self.atoms
    }

    /// `(atom slot, truth of the oriented atom when lit is true)`.
    pub fn lookup(&self, lit: Lit) -> Option<(usize, bool)> {
        let i = self.atoms.binary_search_by_key(&lit.var(), |a| a.var()).ok()?;
        Some((i, self.atoms[i] == lit))
    }
}

/// Opaque identifier into the theory's own proof ledger, never a CDCL
/// clause reference. The latter can move at any garbage collection.
pub type LemmaId = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TheoryLemma {
    pub lemma_id: LemmaId,
    pub clause: Vec<Lit>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Propagation {
    None,
    Implication { antecedents: Vec<Lit>, conclusion: Lit, lemma_id: LemmaId },
    Conflict { antecedents: Vec<Lit>, lemma_id: LemmaId },
    NeedRootExpansion,
    Exhausted,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FinalCheck {
    Consistent,
    /// At least one lemma must cut off this candidate.
    Lemmas(Vec<TheoryLemma>),
    Incomplete,
}

/// A conservative extension: definitions may mention existing variables
/// and `[next_var, next_var + new_vars)`. Only fresh variables may become
/// new atoms. Other fresh variables are ordinary Boolean auxiliaries.
#[derive(Debug)]
pub struct RootExpansion {
    pub new_vars: u32,
    pub atoms: Vec<Lit>,
    pub definitions: Vec<TheoryLemma>,
}

/// Remaining shared work during a callback. Charge *before* work, including
/// reversible updates and their future undo. A failed charge is sticky: even
/// a subsequent `Consistent` cannot produce an answer.
pub struct TheoryBudget {
    remaining: u64,
    exhausted: bool,
}

impl TheoryBudget {
    pub fn remaining(&self) -> u64 {
        self.remaining
    }

    pub fn charge(&mut self, ticks: u64) -> bool {
        if let Some(left) = self.remaining.checked_sub(ticks)
            && !self.exhausted
        {
            self.remaining = left;
            true
        } else {
            self.remaining = 0;
            self.exhausted = true;
            false
        }
    }
}

pub trait ExternalTheory {
    /// Append the actual Boolean trail (including non-atoms) and the new
    /// absolute start offsets of decision levels. Equal offsets represent
    /// empty assumption levels. An empty initial observation is possible.
    fn observe(
        &mut self,
        registry: &AtomRegistry,
        trail_extension: &[Lit],
        level_boundaries: &[usize],
        budget: &mut TheoryBudget,
    );

    /// Antecedents are true registered literals. A conclusion must not
    /// already hold at or below their maximum decision level.
    fn propagate(&mut self, budget: &mut TheoryBudget) -> Propagation;

    /// Undo to the exact observed prefix. Rollback must always succeed,
    /// even after budget exhaustion; its work is prepaid at observation.
    /// Each solve releases its entire observation scope on exit.
    fn backtrack(&mut self, retained_trail_length: usize, retained_levels: usize);

    /// The full candidate in variable-index order, not just the atom view.
    fn final_check(&mut self, candidate: &[bool], budget: &mut TheoryBudget) -> FinalCheck;

    /// Called only at level zero. Propose, do not commit: the next observation
    /// sees the extended registry unless a definition already refuted the root.
    fn expand_root(&mut self, _next_var: u32, _budget: &mut TheoryBudget) -> Option<RootExpansion> {
        None
    }
}

/// Owns a fresh solver, never one whose variables may have been eliminated,
/// substituted or remapped. The solver is exposed read-only for models,
/// failed assumptions, statistics and variable counts.
pub struct TheorySession<T> {
    solver: Solver,
    registry: AtomRegistry,
    theory: T,
    installed: Vec<TheoryLemma>,
}

impl<T: ExternalTheory> TheorySession<T> {
    pub fn new(config: Config, registry: AtomRegistry, theory: T) -> Self {
        // Bypass preprocessing and special SAT routes. Keep regular CDCL,
        // restarts, reduction, garbage collection and phase scheduling.
        let mut solver = Solver::new(Config {
            lucky: false,
            eliminate: false,
            substitute: false,
            congruence: false,
            cut_sweep: CutSweep::Off,
            factor: false,
            sweep: false,
            probe: false,
            subsume: false,
            vivify_int: 0,
            walk_enabled: false,
            ..config
        });
        if let Some(last) = registry.atoms.last() {
            solver.ensure_vars(last.var().index() as u32 + 1);
        }
        Self { solver, registry, theory, installed: Vec::new() }
    }

    pub fn solver(&self) -> &Solver {
        &self.solver
    }

    pub fn theory(&self) -> &T {
        &self.theory
    }

    /// Retire the Boolean solver and recover the callback's owned evidence.
    pub fn into_theory(self) -> T {
        self.theory
    }

    pub fn registry(&self) -> &AtomRegistry {
        &self.registry
    }

    /// All fresh atoms commit together. Definitions are recorded in insertion
    /// order up to and including any definition that refutes the root.
    pub fn installed(&self) -> &[TheoryLemma] {
        &self.installed
    }

    pub fn ensure_vars(&mut self, count: u32) {
        self.solver.ensure_vars(count);
    }

    pub fn add_clause(&mut self, clause: &[Lit]) -> bool {
        self.solver.add_clause(clause)
    }

    /// As with [`Solver::add_clause_bounded`], discard this session on error.
    pub fn add_clause_bounded(&mut self, clause: &[Lit], ticks: u64) -> Result<bool, super::LoadStop> {
        self.solver.add_clause_bounded(clause, ticks)
    }

    pub fn set_terminate_flag(&mut self, flag: Arc<AtomicBool>) {
        self.solver.set_terminate_flag(flag);
    }

    pub fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.solver.set_deadline(deadline);
    }

    pub fn set_conflict_limit(&mut self, limit: Option<u64>) {
        self.solver.set_conflict_limit(limit);
    }

    pub fn solve(&mut self, ticks: u64) -> Status {
        self.solve_with_assumptions(&[], ticks)
    }

    /// `ticks` is relative to this call, shared by CDCL and the theory.
    pub fn solve_with_assumptions(&mut self, assumptions: &[Lit], ticks: u64) -> Status {
        let s = &mut self.solver;
        debug_assert_eq!(s.decision_level(), 0);
        s.stats.solves += 1;
        s.model = None;
        s.failed.clear();
        s.limit_polls = 0;
        s.set_tick_limit(Some(s.stats.work_ticks().saturating_add(ticks)));
        if !s.ok {
            return Status::Unsat;
        }
        let start = s.stats.conflicts;
        if s.limit_reached(start, true) || !charge(s, assumptions.len() as u64) {
            return Status::Unknown;
        }
        if let Some(max) = assumptions.iter().map(|lit| lit.var().index() as u32).max() {
            if max > Var::MAX_INDEX || !charge(s, u64::from((max + 1).saturating_sub(s.num_vars()))) {
                return Status::Unknown;
            }
            s.ensure_vars(max + 1);
        }
        s.assumptions.extend_from_slice(assumptions);
        let mut driver = Driver {
            registry: &mut self.registry,
            theory: &mut self.theory,
            installed: &mut self.installed,
            observed: 0,
            levels: 0,
            refresh: true,
            started: false,
        };
        let status = loop {
            match s.search_core::<true>(start, Some(&mut driver)) {
                Episode::Restart => continue,
                Episode::Done(status) => break status,
            }
        };
        s.cancel_until(0);
        if driver.started {
            driver.theory.backtrack(0, 0);
        }
        s.assumptions.clear();
        s.stats.learnt_live = s.learnts.iter().filter(|&&c| !s.db.is_deleted(c)).count() as u64;
        if status != Status::Sat {
            s.model = None;
        }
        status
    }
}

fn remaining(s: &Solver) -> u64 {
    s.work_limit.expect("theory session work limit").saturating_sub(s.stats.work_ticks())
}

fn charge(s: &mut Solver, cost: u64) -> bool {
    let left = remaining(s);
    s.stats.work_extra = s.stats.work_extra.saturating_add(cost.min(left));
    cost <= left
}

/// A callback cannot borrow mutable solver state. Its own charges and the
/// fixed dispatch cost are committed even on an inconclusive return.
fn invoke<R>(s: &mut Solver, call: impl FnOnce(&Solver, &mut TheoryBudget) -> R) -> Result<R, ()> {
    if !charge(s, 1) || s.cancelled() {
        return Err(());
    }
    let left = remaining(s);
    let mut budget = TheoryBudget { remaining: left, exhausted: false };
    let result = call(s, &mut budget);
    s.stats.work_extra += left - budget.remaining;
    if budget.exhausted || s.cancelled() { Err(()) } else { Ok(result) }
}

pub(super) enum Step {
    Ready,
    Changed,
    Conflict(ClauseRef),
    Refuted,
}

pub(super) struct Driver<'a> {
    registry: &'a mut AtomRegistry,
    theory: &'a mut dyn ExternalTheory,
    installed: &'a mut Vec<TheoryLemma>,
    observed: usize,
    levels: usize,
    refresh: bool,
    started: bool,
}

impl Driver<'_> {
    pub(super) fn rollback(&mut self, s: &Solver) {
        if self.observed > s.trail.len() || self.levels > s.trail_lim.len() {
            self.observed = self.observed.min(s.trail.len());
            self.levels = self.levels.min(s.trail_lim.len());
            self.theory.backtrack(self.observed, self.levels);
        }
    }

    fn relevel(&mut self, s: &mut Solver, level: u32) {
        s.cancel_until(level);
        self.rollback(s);
    }

    pub(super) fn step(&mut self, s: &mut Solver, conflict: Option<ClauseRef>) -> Result<Step, ()> {
        let extra = s.trail.len() - self.observed;
        let levels = s.trail_lim.len() - self.levels;
        if self.refresh || extra + levels > 0 {
            // Prepay rollback: no failure is allowed between a backjump
            // and the new asserting assignment at the retained level.
            if !charge(s, 1 + 2 * (extra + levels) as u64) {
                return Err(());
            }
            invoke(s, |s, budget| {
                self.started = true;
                self.theory.observe(self.registry, &s.trail[self.observed..], &s.trail_lim[self.levels..], budget);
            })?;
            self.observed = s.trail.len();
            self.levels = s.trail_lim.len();
            self.refresh = false;
        }
        if let Some(c) = conflict {
            return Ok(Step::Conflict(c));
        }
        match invoke(s, |_, budget| self.theory.propagate(budget))? {
            Propagation::None => Ok(Step::Ready),
            Propagation::Exhausted => Err(()),
            Propagation::Implication { antecedents, conclusion, lemma_id } => {
                self.explain(s, antecedents, Some(conclusion), lemma_id)
            }
            Propagation::Conflict { antecedents, lemma_id } => self.explain(s, antecedents, None, lemma_id),
            Propagation::NeedRootExpansion => {
                self.restart(s);
                let proposal = invoke(s, |s, budget| self.theory.expand_root(s.num_vars(), budget))?.ok_or(())?;
                self.install_root(s, proposal, true)
            }
        }
    }

    fn explain(
        &mut self,
        s: &mut Solver,
        mut clause: Vec<Lit>,
        conclusion: Option<Lit>,
        lemma_id: LemmaId,
    ) -> Result<Step, ()> {
        let n = clause.len() + usize::from(conclusion.is_some());
        // Registry lookups, normalization, watch selection and installation.
        let per_lit = 6 + n.max(1).ilog2() + self.registry.atoms.len().max(1).ilog2();
        if n > MAX_BATCH || !charge(s, 1 + n as u64 * u64::from(per_lit)) {
            return Err(());
        }
        let mut highest = 0;
        for a in &mut clause {
            if self.registry.lookup(*a).is_none() || s.value(*a) != 1 || Some(*a) == conclusion {
                return Err(());
            }
            highest = highest.max(s.level[a.var().index()]);
            *a = !*a;
        }
        if let Some(q) = conclusion {
            self.registry.lookup(q).ok_or(())?;
            clause.push(q);
        }
        clause.sort_unstable();
        clause.dedup();
        self.relevel(s, highest);
        let implied = if let Some(q) = conclusion {
            match s.value(q) {
                1 => return Err(()), // no progress
                0 => Some(q),
                _ => None, // opposite already true: a conflict at `highest`
            }
        } else {
            None
        };
        if clause.len() < 2 {
            // Units are permanent root facts, never short arena references.
            self.relevel(s, 0);
            let unit = clause.first().copied();
            self.installed.push(TheoryLemma { lemma_id, clause });
            if let Some(lit) = unit
                && s.value(lit) == 0
            {
                s.assign(lit, ClauseRef::NONE);
                return Ok(Step::Changed);
            }
            s.mark_unsat();
            return Ok(Step::Refuted);
        }
        // A conflict watches the two highest levels. For an implication
        // watch the conclusion first, then a highest falsified antecedent.
        for pos in 0..2 {
            let best = (pos..clause.len())
                .max_by_key(|&i| {
                    let lit = clause[i];
                    (Some(lit) == implied, s.level[lit.var().index()])
                })
                .expect("two watches");
            clause.swap(pos, best);
        }
        let reason = s.db.alloc(&clause, false, 0);
        s.attach(reason);
        self.installed.push(TheoryLemma { lemma_id, clause });
        if let Some(q) = implied {
            s.assign(q, reason);
            Ok(Step::Changed)
        } else {
            debug_assert_eq!(s.level[s.db.lit(reason, 0).var().index()], s.decision_level());
            Ok(Step::Conflict(reason))
        }
    }

    fn restart(&mut self, s: &mut Solver) {
        self.relevel(s, 0);
        s.conflicts_since_restart = 0;
        s.target_assigned = 0;
        s.stats.restarts += 1;
        s.stats.mode_restarts[usize::from(s.stable)] += 1;
        s.model = None;
        self.refresh = true;
    }

    /// Validate and reserve the complete batch before changing the registry.
    /// `insert_clause` charges insertion itself and queues units for the
    /// ordinary propagation loop; no nested search or callback occurs here.
    fn install_root(&mut self, s: &mut Solver, batch: RootExpansion, fresh: bool) -> Result<Step, ()> {
        debug_assert_eq!(s.decision_level(), 0);
        let first = s.num_vars();
        let end = first.checked_add(batch.new_vars).filter(|&n| n <= Var::MAX_INDEX + 1).ok_or(())?;
        let mut size = batch.new_vars as usize + batch.atoms.len() + batch.definitions.len();
        if size > MAX_BATCH
            || (fresh && (batch.new_vars == 0 || batch.definitions.is_empty()))
            || !charge(s, size as u64 + (batch.atoms.len() as u64 * u64::from(batch.atoms.len().max(1).ilog2())))
        {
            return Err(());
        }
        let added = AtomRegistry::new(batch.atoms).map_err(|_| ())?;
        if added.atoms.iter().any(|a| !(first..end).contains(&(a.var().index() as u32))) {
            return Err(());
        }
        let mut insertion = 0u64;
        for lemma in &batch.definitions {
            let lits = &lemma.clause;
            size += lits.len();
            if size > MAX_BATCH
                || !charge(s, lits.len() as u64 * u64::from(1 + lits.len().max(1).ilog2()))
                || lits.iter().any(|a| a.var().index() >= end as usize)
            {
                return Err(());
            }
            insertion = insertion.checked_add(insertion_ticks(lits)).ok_or(())?;
        }
        if insertion > remaining(s) {
            return Err(());
        }
        s.ensure_vars(end);
        self.registry.atoms.extend(added.atoms);
        for lemma in batch.definitions {
            s.insert_clause(&lemma.clause);
            self.installed.push(lemma);
            if !s.ok {
                return Ok(Step::Refuted);
            }
        }
        Ok(Step::Changed)
    }

    pub(super) fn finish(&mut self, s: &mut Solver, start_conflicts: u64) -> Result<Option<Status>, ()> {
        if !charge(s, u64::from(s.num_vars())) {
            return Err(());
        }
        s.save_model();
        match invoke(s, |s, budget| self.theory.final_check(s.model.as_deref().expect("candidate"), budget))? {
            FinalCheck::Consistent if s.limit_reached(start_conflicts, true) => Err(()),
            FinalCheck::Consistent => Ok(Some(Status::Sat)),
            FinalCheck::Incomplete => Err(()),
            FinalCheck::Lemmas(lemmas) => {
                let mut violated = false;
                let mut size = lemmas.len();
                let lookup = u64::from(2 + self.registry.atoms.len().max(1).ilog2());
                for lemma in &lemmas {
                    size += lemma.clause.len();
                    if size > MAX_BATCH
                        || !charge(s, 1 + lemma.clause.len() as u64 * lookup)
                        || lemma.clause.iter().any(|&a| self.registry.lookup(a).is_none())
                    {
                        return Err(());
                    }
                    violated |= lemma.clause.iter().all(|&a| s.value(a) < 0);
                }
                if !violated {
                    return Err(());
                }
                self.restart(s);
                if s.cancelled() {
                    return Err(());
                }
                let batch = RootExpansion { new_vars: 0, atoms: Vec::new(), definitions: lemmas };
                let installed = self.install_root(s, batch, false)?;
                Ok(matches!(installed, Step::Refuted).then_some(Status::Unsat))
            }
        }
    }
}
