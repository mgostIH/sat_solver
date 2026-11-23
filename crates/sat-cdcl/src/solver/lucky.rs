//! Bounded, decision-and-propagation-only attempts before search.
//!
//! Propagation moves watches and changes clause literal order. Run on private
//! copies of those structures so even a failed attempt cannot perturb search.

use super::{ClauseRef, Solver};
use sat_types::Var;

const LUCKY_WORK_LIMIT: u64 = 20_000_000;

impl Solver {
    pub(super) fn try_lucky(&mut self) -> bool {
        debug_assert_eq!(self.decision_level(), 0);
        debug_assert_eq!(self.qhead, self.trail.len());

        // A satisfied root clause need not contain a remaining literal of either sign.
        let mut pure_true = true;
        let mut pure_false = true;
        let mut scan_work = 0u64;
        for (index, cref) in self.db.refs().enumerate() {
            if self.db.is_deleted(cref) {
                continue;
            }
            let clause = self.db.lits(cref);
            scan_work = scan_work.saturating_add(clause.len() as u64 + 1);
            if index.is_multiple_of(1024) && self.limit_reached(self.stats.conflicts, true) {
                return false;
            }
            if scan_work >= LUCKY_WORK_LIMIT {
                return false;
            }
            if clause.iter().any(|&lit| self.value(lit) > 0) {
                continue;
            }
            pure_true &= clause.iter().any(|&lit| self.value(lit) == 0 && lit.is_positive());
            pure_false &= clause.iter().any(|&lit| self.value(lit) == 0 && lit.is_negative());
            if !pure_true && !pure_false {
                break;
            }
        }

        let original_db = self.db.clone();
        let original_watches = self.watches.clone();
        let original_level = self.level.clone();
        let original_reason = self.reason.clone();
        let original_stats = self.stats.clone();
        let root_len = self.trail.len();
        let original_qhead = self.qhead;
        let original_stamps = self.level_stamp.len();
        let start_work = self.stats.work_ticks();
        let mut success = None;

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
                scan_work = scan_work.saturating_add(1);
                let v = if backwards { n - i - 1 } else { i };
                if i.is_multiple_of(64)
                    && (self.limit_reached(self.stats.conflicts, true)
                        || scan_work.saturating_add(self.stats.work_ticks().saturating_sub(start_work))
                            >= LUCKY_WORK_LIMIT)
                {
                    complete = false;
                    break;
                }
                if self.vals[2 * v] != 0 || self.eliminated[v] || self.representatives[2 * v].var().index() != v {
                    continue;
                }
                self.new_decision_level();
                self.assign(Var::from_index(v as u32).lit(positive), ClauseRef::NONE);
                if self.propagate().is_some() {
                    complete = false;
                    break;
                }
            }
            if complete {
                self.save_model();
                success = Some(strategy);
            }
            for &lit in &self.trail[root_len..] {
                self.vals[lit.code()] = 0;
                self.vals[(!lit).code()] = 0;
                self.reason[lit.var().index()] = ClauseRef::NONE;
            }
            self.trail.truncate(root_len);
            self.trail_lim.clear();
            self.qhead = original_qhead;
            if success.is_some() {
                break;
            }
        }

        self.db = original_db;
        self.watches = original_watches;
        self.level = original_level;
        self.reason = original_reason;
        self.level_stamp.truncate(original_stamps);
        self.stats = original_stats;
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
