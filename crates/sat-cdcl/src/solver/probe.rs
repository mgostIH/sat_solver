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
        let budget = self.config.probe_min_effort.max(
            search_ticks.saturating_sub(self.last_probe_search_ticks).saturating_mul(self.config.probe_effort_permille)
                / 1000,
        );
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
        self.stats.ticks = self.stats.ticks.saturating_add(self.db.arena_words() as u64 + self.vals.len() as u64);
        let mut candidates: Vec<_> =
            (0..self.vals.len()).filter(|&i| outgoing[i] && !incoming[i]).map(|i| Lit::from_code(i as u32)).collect();
        if !candidates.is_empty() {
            let offset = self.probe_cursor % candidates.len();
            candidates.rotate_left(offset);
        }
        // As in subsumption, preprocessing receives linear effort even before search.
        let setup = self.stats.ticks.saturating_sub(start);
        let budget = if self.stats.probe_rounds == 1 { budget.max(setup.saturating_mul(4)) } else { budget };
        let mut visited = 0;
        let mut first = vec![0usize; self.vals.len()];
        for lit in candidates {
            if self.stats.ticks.saturating_sub(start) >= budget
                || !self.ok
                || self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
                || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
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
            let failed = self.propagate().is_some();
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
            let failed = self.propagate().is_some();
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

    fn probe_unit(&mut self, lit: Lit) {
        if let Some(proof) = &mut self.proof {
            proof.add(&[lit]);
        }
        self.stats.probe_units += 1;
        self.assign(lit, ClauseRef::NONE);
        if self.propagate().is_some() {
            self.mark_unsat();
        }
    }
}
