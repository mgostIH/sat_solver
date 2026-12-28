//! Bounded, decision-and-propagation-only attempts before search.
//!
//! Propagation moves watches and changes clause literal order. Run on private
//! copies of those structures so even a failed attempt cannot perturb search.

use super::{ClauseRef, LoadStop, Solver};
use sat_types::Var;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

const LUCKY_WORK_LIMIT: u64 = 20_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PropagationStop {
    TickLimit,
    Interrupted,
}

/// Budget for propagation on disposable state: lucky restores its snapshot;
/// a failed bounded load discards its fresh solver.
pub(super) struct LuckyBudget {
    limit: u64,
    remaining: u64,
    next_poll: u64,
    deadline: Option<Instant>,
    terminate: Option<Arc<AtomicBool>>,
    callback: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
}

impl LuckyBudget {
    pub(super) fn new(solver: &Solver, limit: u64) -> Self {
        Self {
            limit,
            remaining: limit,
            next_poll: limit,
            deadline: solver.deadline,
            terminate: solver.terminate.clone(),
            callback: solver.terminate_callback.clone(),
        }
    }

    fn alive(&self) -> bool {
        !self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
            && !self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
            && !self.callback.as_ref().is_some_and(|callback| callback())
    }

    pub(super) fn spent(&self) -> u64 {
        self.limit - self.remaining
    }

    pub(super) fn load_stop(&self, stop: PropagationStop) -> LoadStop {
        // Watch costs may still be local to the interrupted loop.
        match stop {
            PropagationStop::TickLimit => LoadStop::TickLimit(self.spent()),
            PropagationStop::Interrupted => LoadStop::Interrupted(self.spent()),
        }
    }

    fn debit(&mut self, amount: u64) -> Result<(), PropagationStop> {
        self.remaining = self.remaining.checked_sub(amount).ok_or(PropagationStop::TickLimit)?;
        Ok(())
    }

    /// The loader polls before every clause scan and allocation.
    pub(super) fn reserve(&mut self, amount: u64) -> Result<(), LoadStop> {
        if !self.alive() {
            return Err(LoadStop::Interrupted(self.spent()));
        }
        self.debit(amount).map_err(|stop| self.load_stop(stop))
    }

    /// Within propagation and lucky attempts, poll periodically after charging.
    pub(super) fn spend(&mut self, amount: u64) -> Result<(), PropagationStop> {
        self.debit(amount)?;
        if self.remaining <= self.next_poll {
            self.next_poll = self.remaining.saturating_sub(1024);
            if !self.alive() {
                return Err(PropagationStop::Interrupted);
            }
        }
        Ok(())
    }
}

impl Solver {
    pub(super) fn try_lucky(&mut self) -> bool {
        self.try_lucky_with_limit(LUCKY_WORK_LIMIT)
    }

    fn try_lucky_with_limit(&mut self, limit: u64) -> bool {
        debug_assert_eq!(self.decision_level(), 0);
        debug_assert_eq!(self.qhead, self.trail.len());
        let mut budget = LuckyBudget::new(self, limit);

        // A satisfied root clause need not contain a remaining literal of either sign.
        let mut pure_true = true;
        let mut pure_false = true;
        for cref in self.db.refs() {
            if budget.spend(1).is_err() {
                return false;
            }
            if self.db.is_deleted(cref) {
                continue;
            }
            let mut satisfied = false;
            let mut positive = false;
            let mut negative = false;
            for &lit in self.db.lits(cref) {
                if budget.spend(1).is_err() {
                    return false;
                }
                match self.value(lit) {
                    1 => {
                        satisfied = true;
                        break;
                    }
                    0 => {
                        positive |= lit.is_positive();
                        negative |= lit.is_negative();
                    }
                    _ => {}
                }
            }
            if !satisfied {
                pure_true &= positive;
                pure_false &= negative;
                if !pure_true && !pure_false {
                    break;
                }
            }
        }

        // Charge the snapshot in four-byte words before allocating it. The
        // arena and watches dominate, including each watch vector's metadata.
        let fixed_words = (self.db.arena_words() as u64)
            .saturating_add((self.level.len() as u64).saturating_mul(2))
            .saturating_add((self.watches.len() as u64).saturating_mul(6));
        if budget.spend(fixed_words).is_err() {
            return false;
        }
        for watches in &self.watches {
            if budget.spend((watches.len() as u64).saturating_mul(2)).is_err() {
                return false;
            }
        }
        let original_db = self.db.clone();
        let original_watches = self.watches.clone();
        let original_level = self.level.clone();
        let original_reason = self.reason.clone();
        if !budget.alive() {
            return false;
        }
        let original_counters =
            (self.stats.propagations, self.stats.ticks, self.stats.work_extra, self.stats.watch_replacement_probes);
        let root_len = self.trail.len();
        let original_qhead = self.qhead;
        let original_stamps = self.level_stamp.len();
        let mut success = None;
        let mut aborted = false;

        for (strategy, positive, backwards, enabled) in [
            (0, true, false, pure_true),
            (1, false, false, pure_false),
            (2, false, false, true),
            (3, true, false, true),
            (4, false, true, true),
            (5, true, true, true),
        ] {
            if !enabled {
                continue;
            }
            let mut complete = true;
            let n = self.level.len();
            for i in 0..n {
                if budget.spend(1).is_err() {
                    complete = false;
                    aborted = true;
                    break;
                }
                let v = if backwards { n - i - 1 } else { i };
                if self.vals[2 * v] != 0 || self.eliminated[v] || self.representatives[2 * v].var().index() != v {
                    continue;
                }
                self.new_decision_level();
                self.assign(Var::from_index(v as u32).lit(positive), ClauseRef::NONE);
                match self.propagate_limited::<false>(&mut budget) {
                    Ok(None) => continue,
                    Ok(Some(_)) => complete = false,
                    Err(_) => {
                        complete = false;
                        aborted = true;
                    }
                }
                break;
            }
            if complete && budget.spend((n as u64).saturating_mul(3).saturating_add(1)).is_ok() && budget.alive() {
                self.save_model();
                if budget.alive() {
                    success = Some(strategy);
                } else {
                    self.model = None;
                    aborted = true;
                }
            } else if complete {
                aborted = true;
            }
            for &lit in &self.trail[root_len..] {
                self.vals[lit.code()] = 0;
                self.vals[(!lit).code()] = 0;
                self.reason[lit.var().index()] = ClauseRef::NONE;
            }
            self.trail.truncate(root_len);
            self.trail_lim.clear();
            self.qhead = original_qhead;
            if success.is_some() || aborted {
                break;
            }
        }

        self.db = original_db;
        self.watches = original_watches;
        self.level = original_level;
        self.reason = original_reason;
        self.level_stamp.truncate(original_stamps);
        (self.stats.propagations, self.stats.ticks, self.stats.work_extra, self.stats.watch_replacement_probes) =
            original_counters;
        if !budget.alive() {
            self.model = None;
            return false;
        }
        if let Some(strategy) = success {
            self.stats.lucky_success[strategy] += 1;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    #[test]
    fn failed_attempt_restores_watches_and_search_state() {
        let mut solver = Solver::new(Config { lucky: true, focused_vmtf: true, ..Config::baseline() });
        let x = Var::from_index(0).positive();
        let y = Var::from_index(1).positive();
        for clause in [[x, y], [x, !y], [!x, y], [!x, !y]] {
            solver.add_clause(&clause);
        }
        let watches = || {
            solver
                .watches
                .iter()
                .map(|list| list.iter().map(|w| (w.blocker, w.tagged)).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        let before_watches = watches();
        let before_clauses = solver.db.refs().map(|c| solver.db.lits(c).to_vec()).collect::<Vec<_>>();
        let before_stats = solver.stats.to_string();
        let before_level = solver.level.clone();
        let before_phase = solver.phase.clone();
        assert!(!solver.try_lucky());
        let after_watches = solver
            .watches
            .iter()
            .map(|list| list.iter().map(|w| (w.blocker, w.tagged)).collect::<Vec<_>>())
            .collect::<Vec<_>>();
        assert_eq!(after_watches, before_watches);
        assert_eq!(solver.db.refs().map(|c| solver.db.lits(c).to_vec()).collect::<Vec<_>>(), before_clauses);
        assert_eq!(solver.stats.to_string(), before_stats);
        assert_eq!(solver.level, before_level);
        assert_eq!(solver.phase, before_phase);
        assert!(solver.trail.is_empty());
        assert!(solver.trail_lim.is_empty());
        assert_eq!(solver.qhead, 0);
    }

    #[test]
    fn resumes_with_unpropagated_root_unit() {
        let mut solver = Solver::new(Config { lucky: true, subsume: false, ..Config::baseline() });
        let x = Var::from_index(0).positive();
        let y = Var::from_index(1).positive();
        for clause in [[x, y], [x, !y], [!x, y], [!x, !y]] {
            solver.add_clause(&clause);
        }
        solver.set_conflict_limit(Some(1));
        assert_eq!(solver.solve(), sat_types::Status::Unknown);
        assert!(solver.qhead < solver.trail.len());
        assert_eq!(solver.solve(), sat_types::Status::Unsat);
    }

    #[test]
    fn lucky_budget_interrupts_inside_propagation_and_restores_state() {
        let mut solver = Solver::new(Config { lucky: true, ..Config::baseline() });
        let x = Var::from_index(0).positive();
        let y = Var::from_index(1).positive();
        let z = Var::from_index(2).positive();
        for _ in 0..50 {
            solver.add_clause(&[x, y, z]);
        }
        solver.add_clause(&[!x, !y, !z]);
        let before_stats = solver.stats.to_string();
        let before_clauses = solver.db.refs().map(|c| solver.db.lits(c).to_vec()).collect::<Vec<_>>();
        assert!(!solver.try_lucky_with_limit(730));
        assert!(solver.model.is_none());
        assert_eq!(solver.stats.to_string(), before_stats);
        assert_eq!(solver.db.refs().map(|c| solver.db.lits(c).to_vec()).collect::<Vec<_>>(), before_clauses);
        assert!(solver.trail.is_empty());
        assert_eq!(solver.qhead, 0);
        solver.set_deadline(Some(Instant::now()));
        assert!(!solver.try_lucky());
        assert!(solver.model.is_none());
        solver.set_deadline(None);
        solver.new_decision_level();
        solver.assign(!x, ClauseRef::NONE);
        let mut budget = LuckyBudget::new(&solver, 5);
        assert_eq!(solver.propagate_limited::<false>(&mut budget), Err(PropagationStop::TickLimit));
        assert_eq!(budget.spent(), 5);
    }

    #[test]
    fn limited_propagation_distinguishes_cancellation_from_a_real_conflict() {
        let x = Var::from_index(0).positive();
        let y = Var::from_index(1).positive();
        for interrupted in [true, false] {
            let mut solver = Solver::new(Config::baseline());
            solver.add_clause(&[x, y]);
            solver.new_decision_level();
            solver.assign(!x, ClauseRef::NONE);
            solver.assign(!y, ClauseRef::NONE);
            solver.set_terminate_flag(Arc::new(AtomicBool::new(interrupted)));
            let mut budget = LuckyBudget::new(&solver, 2);
            let result = solver.propagate_limited::<true>(&mut budget);
            if interrupted {
                assert_eq!(result, Err(PropagationStop::Interrupted));
                assert_eq!(budget.spent(), 1);
            } else {
                let conflict = result.unwrap().expect("falsified binary clause");
                assert_eq!(solver.db.lits(conflict), &[x, y]);
                assert_eq!(budget.spent(), 2);
            }
        }
    }

    #[test]
    fn threshold_sequence_waits_for_root_decision() {
        let mut solver = Solver::new(Config { randec: true, focused_vmtf: true, ..Config::baseline() });
        solver.ensure_vars(2);
        solver.stats.conflicts = 500;
        solver.new_decision_level();
        solver.assign(Var::from_index(0).positive(), ClauseRef::NONE);
        assert!(solver.pick_branch_lit().is_some());
        assert_eq!(solver.stats.random_sequences, 0);
        solver.cancel_until(0);
        assert!(solver.pick_branch_lit().is_some());
        assert_eq!(solver.stats.random_sequences, 1);
    }

    #[test]
    fn random_sequence_starts_at_limit_and_uses_kissat_rng() {
        let mut solver = Solver::new(Config { randec: true, focused_vmtf: true, ..Config::baseline() });
        solver.ensure_vars(64);
        solver.stats.conflicts = 500;
        let lit = solver.pick_branch_lit().unwrap();
        assert_eq!(lit.var().index(), 62);
        assert_eq!(solver.stats.random_sequences, 1);
        assert_eq!(solver.stats.random_decisions, 1);
        assert_eq!(solver.randec_remaining, 10);
        assert_eq!(solver.randec_next, 1000);
        solver.start_randec();
        assert_eq!(solver.stats.random_sequences, 1);
        solver.randec_remaining = 0;
        solver.stable = true;
        solver.start_randec();
        assert_eq!(solver.stats.random_sequences, 1);
        solver.stable = false;
        solver.start_randec();
        assert_eq!(solver.stats.random_sequences, 2);
        assert_eq!(solver.randec_remaining, (10.0 * 11.0_f64.log10()) as u64);
    }

    #[test]
    fn random_sequence_runs_during_conflicting_search() {
        let mut solver = Solver::new(Config {
            randec: true,
            focused_vmtf: true,
            mode: crate::ModePolicy::Focused,
            ..Config::baseline()
        });
        solver.add_cnf(&sat_testkit::generate::pigeonhole(5, 4));
        solver.stats.conflicts = 500;
        assert_eq!(solver.solve(), sat_types::Status::Unsat);
        assert!(solver.stats.random_sequences > 0);
        assert!(solver.stats.random_decisions > 0);
    }
}
