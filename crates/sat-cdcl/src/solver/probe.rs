//! Root-level failed-literal probing and common implications (Lynce and
//! Marques-Silva, 2003; Heule, Järvisalo and Biere, SAT 2011).

use super::{ClauseRef, Lit, Solver};
use std::sync::atomic::Ordering;
use std::time::Instant;

impl Solver {
    pub(super) fn probe_due(&self) -> bool {
        self.config.probe && self.config.probe_int > 0 && self.stats.conflicts >= self.next_probe
    }

    pub(super) fn probe(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        debug_assert_eq!(self.qhead, self.trail.len());
        self.probe_interval = self.probe_interval.saturating_add(self.config.probe_int);
        self.next_probe = self.stats.conflicts.saturating_add(self.probe_interval);
        let search_ticks = self.search_ticks();
        let mut budget = self.config.probe_min_effort.max(
            search_ticks.saturating_sub(self.last_probe_search_ticks).saturating_mul(self.config.probe_effort_permille)
                / 1000,
        );
        let setup = (self.db.arena_words() as u64).saturating_add(self.vals.len() as u64);
        if self.stats.probe_rounds == 0 {
            budget = budget.max(setup.saturating_mul(4));
        } else if budget < setup.saturating_mul(2) {
            // Preserve unspent search effort for a later attempt.
            return;
        }
        self.last_probe_search_ticks = search_ticks;
        let start = self.stats.ticks;
        self.stats.probe_rounds += 1;

        // A binary clause (a | b) gives edges !a -> b and !b -> a.
        let mut outgoing = vec![false; self.vals.len()];
        let mut incoming = vec![false; self.vals.len()];
        for cref in self.db.refs() {
            if self.db.is_deleted(cref) || self.db.len(cref) != 2 {
                continue;
            }
            let a = self.db.lit(cref, 0);
            let b = self.db.lit(cref, 1);
            outgoing[(!a).code()] = true;
            outgoing[(!b).code()] = true;
            incoming[a.code()] = true;
            incoming[b.code()] = true;
        }
        self.stats.ticks = self.stats.ticks.saturating_add(setup);
        let mut candidates: Vec<_> =
            (0..self.vals.len()).filter(|&i| outgoing[i] && !incoming[i]).map(|i| Lit::from_code(i as u32)).collect();
        if !candidates.is_empty() {
            let offset = self.probe_cursor % candidates.len();
            candidates.rotate_left(offset);
        }
        let mut visited = 0;
        let mut first = vec![0usize; self.vals.len()];
        for lit in candidates {
            if self.stats.ticks.saturating_sub(start) >= budget
                || !self.ok
                || self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
                || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
                || self.callback_terminated()
                || self.work_limit_reached()
            {
                break;
            }
            visited += 1;
            if self.value(lit) != 0 {
                continue;
            }
            self.stats.probe_candidates += 1;
            let root = self.trail.len();
            self.new_decision_level();
            self.assign(lit, ClauseRef::NONE);
            let failed = self.probe_propagate().is_some();
            if !failed {
                for implied in &self.trail[root + 1..] {
                    first[implied.code()] = visited;
                }
            }
            self.cancel_until(0);
            if failed {
                self.probe_unit(!lit);
                continue;
            }
            self.new_decision_level();
            self.assign(!lit, ClauseRef::NONE);
            let failed = self.probe_propagate().is_some();
            let common: Vec<_> = if failed {
                Vec::new()
            } else {
                self.trail[root + 1..].iter().copied().filter(|l| first[l.code()] == visited).collect()
            };
            self.cancel_until(0);
            if failed {
                self.probe_unit(lit);
                continue;
            }
            for implied in common {
                if self.value(implied) != 0 {
                    continue;
                }
                // Both implications are RUP. Their resolvent is the necessary unit.
                if let Some(proof) = &mut self.proof {
                    proof.add(&[!lit, implied]);
                    proof.add(&[lit, implied]);
                }
                self.probe_unit(implied);
                if let Some(proof) = &mut self.proof {
                    proof.delete(&[!lit, implied]);
                    proof.delete(&[lit, implied]);
                }
                if !self.ok {
                    break;
                }
            }
        }
        self.probe_cursor = self.probe_cursor.saturating_add(visited);
        self.stats.probe_ticks = self.stats.probe_ticks.saturating_add(self.stats.ticks.saturating_sub(start));
    }
    /// Charge watch lists for the propagated trail segment in addition to the
    /// ordinary propagation ticks. Binary watches do not move; long watches
    /// that remain are conservatively charged again.
    fn probe_propagate(&mut self) -> Option<ClauseRef> {
        let start = self.qhead;
        let conflict = self.propagate();
        let scans = self.trail[start..]
            .iter()
            .fold(0u64, |sum, lit| sum.saturating_add(self.watches[(!*lit).code()].len() as u64));
        self.stats.ticks = self.stats.ticks.saturating_add(scans);
        conflict
    }

    fn probe_unit(&mut self, lit: Lit) {
        if let Some(proof) = &mut self.proof {
            proof.add(&[lit]);
        }
        self.stats.probe_units += 1;
        self.assign(lit, ClauseRef::NONE);
        if self.probe_propagate().is_some() {
            self.mark_unsat();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;
    use sat_types::Var;

    #[test]
    fn charges_true_binary_watch_blockers() {
        let mut solver = Solver::default();
        let hub = Var::from_index(0).positive();
        for v in 1..=100 {
            let other = Var::from_index(v).positive();
            solver.add_clause(&[!hub, other]);
        }
        for v in 1..=100 {
            solver.add_clause(&[Var::from_index(v).positive()]);
        }
        let start = solver.stats.ticks;
        solver.new_decision_level();
        solver.assign(hub, ClauseRef::NONE);
        assert!(solver.probe_propagate().is_none());
        assert!(solver.stats.ticks - start >= 100);
        solver.cancel_until(0);
    }

    #[test]
    fn skips_setup_when_budget_is_insufficient() {
        let config = Config { probe: true, probe_min_effort: 1, probe_effort_permille: 0, ..Config::baseline() };
        let mut solver = Solver::new(config);
        solver.ensure_vars(100);
        solver.stats.probe_rounds = 1;
        solver.probe();
        assert_eq!(solver.stats.probe_rounds, 1);
        assert_eq!(solver.stats.probe_ticks, 0);
    }
}
