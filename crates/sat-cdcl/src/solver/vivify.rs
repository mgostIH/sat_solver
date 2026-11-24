//! Root-level learnt-clause vivification.

use super::{ClauseRef, Solver};
use std::sync::atomic::Ordering;
use std::time::Instant;

impl Solver {
    pub(super) fn vivify_due(&self) -> bool {
        self.config.vivify_int > 0 && self.stats.conflicts >= self.next_vivify
    }

    /// Propagation-based vivification (Luo, Li, Xiao, Manyà and Lü, IJCAI 2017;
    /// Li et al., 2020). Conflict-analysis-based shortening is left for future work.
    pub(super) fn vivify(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        debug_assert_eq!(self.qhead, self.trail.len());
        self.vivify_interval = self.vivify_interval.saturating_add(self.config.vivify_int);
        self.next_vivify = self.stats.conflicts.saturating_add(self.vivify_interval);
        if self.vivify_interrupted() {
            return;
        }
        self.stats.vivify_rounds += 1;
        let search_ticks = self.search_ticks();
        let budget = search_ticks
            .saturating_sub(self.last_vivify_search_ticks)
            .saturating_mul(self.config.vivify_effort_permille)
            / 1000;
        let budget = budget.max(self.config.vivify_min_effort);
        self.last_vivify_search_ticks = search_ticks;
        let start = self.stats.ticks;

        // Simplification clears and proof-logs root reasons when the trail grew.
        // Reasons produced by a unit during this round are skipped below.
        if self.trail.len() > self.simplified_trail_len {
            self.simplify();
        }
        let mut candidates = std::mem::take(&mut self.vivify_candidates);
        candidates.clear();
        candidates.extend(self.learnts.iter().copied().filter(|&c| {
            !self.db.is_deleted(c)
                && self.db.len(c) >= 3
                && self.db.lbd(c) <= self.config.vivify_lbd
                && !self.db.is_vivified(c)
        }));
        if candidates.is_empty() {
            self.vivify_candidates = candidates;
            return;
        }
        candidates.sort_unstable_by_key(|&c| (self.db.lbd(c), self.db.len(c)));
        let mut clause = std::mem::take(&mut self.vivify_clause);
        let mut shortened = false;
        for &cref in &candidates {
            if self.stats.ticks.saturating_sub(start) >= budget || !self.ok || self.vivify_interrupted() {
                break;
            }
            if self.is_reason(cref) {
                continue;
            }
            self.stats.vivify_candidates += 1;
            let len = self.db.len(cref);
            let a = self.db.lit(cref, 0);
            let b = self.db.lit(cref, 1);
            // Each retain visits the complete watch list; account for that work
            // before starting the candidate, even if it exhausts the budget.
            self.stats.ticks += (self.watches[a.code()].len() + self.watches[b.code()].len()) as u64;
            self.watches[a.code()].retain(|w| w.cref() != cref);
            self.watches[b.code()].retain(|w| w.cref() != cref);
            clause.clear();
            for i in 0..len {
                let lit = self.db.lit(cref, i);
                match self.value(lit) {
                    1 => {
                        clause.push(lit);
                        break;
                    }
                    -1 => {}
                    _ => {
                        clause.push(lit);
                        self.new_decision_level();
                        self.assign(!lit, ClauseRef::NONE);
                        if self.propagate().is_some() {
                            break;
                        }
                    }
                }
            }
            self.cancel_vivification();
            if clause.len() >= len {
                self.attach(cref);
                self.db.set_vivified(cref);
                continue;
            }
            shortened = true;
            self.stats.vivify_shortened += 1;
            self.stats.vivify_literals_removed += (len - clause.len()) as u64;
            if clause.is_empty() {
                self.attach(cref);
                self.mark_unsat();
                break;
            }
            if let Some(p) = &mut self.proof {
                p.add(&clause);
            }
            if clause.len() == 1 {
                self.stats.vivify_units += 1;
                self.delete_clause(cref);
                if self.value(clause[0]) < 0 {
                    self.mark_unsat();
                } else if self.value(clause[0]) == 0 {
                    self.assign(clause[0], ClauseRef::NONE);
                    if self.propagate().is_some() {
                        self.mark_unsat();
                    }
                }
            } else {
                let lbd = self.db.lbd(cref).min((clause.len() - 1) as u32);
                let replacement = self.db.alloc(&clause, true, lbd);
                if self.config.reduce_kissat_used {
                    // Kissat shortens the clause in place and keeps its use counter.
                    self.db.set_used(replacement, self.db.used(cref));
                }
                self.db.set_vivified(replacement);
                self.attach(replacement);
                self.learnts.push(replacement);
                self.delete_clause(cref);
            }
        }
        if shortened {
            self.learnts.retain(|&c| !self.db.is_deleted(c));
        }
        self.stats.vivify_ticks += self.stats.ticks - start;
        self.vivify_candidates = candidates;
        self.vivify_clause = clause;
        if shortened {
            self.remove_deleted_watches();
            self.maybe_collect_garbage();
        }
    }

    fn vivify_interrupted(&self) -> bool {
        self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
            || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
            || self.work_limit_reached()
            || self.callback_terminated()
    }

    /// Whether long clause `cref` is the reason of an assignment. `propagate` moves the
    /// implied literal of a long clause to position 0, so checking that literal suffices.
    pub(super) fn is_reason(&self, cref: ClauseRef) -> bool {
        debug_assert!(self.db.len(cref) > 2);
        let first = self.db.lit(cref, 0);
        self.value(first) > 0 && self.reason[first.var().index()] == cref
    }

    /// Undo temporary decisions without contaminating the saved search phases.
    fn cancel_vivification(&mut self) {
        if self.trail_lim.is_empty() {
            return;
        }
        let lim = self.trail_lim[0];
        for i in (lim..self.trail.len()).rev() {
            let lit = self.trail[i];
            let v = lit.var().index();
            self.vals[lit.code()] = 0;
            self.vals[(!lit).code()] = 0;
            self.reason[v] = ClauseRef::NONE;
            if !self.heap.contains(v as u32) {
                self.heap.insert(v as u32, &self.activity);
            }
        }
        self.trail.truncate(lim);
        self.trail_lim.clear();
        self.qhead = lim;
    }
}
