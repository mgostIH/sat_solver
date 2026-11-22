//! Bounded structured variable addition at the root.
//!
//! Kissat 4.0.4 `factor.c:211-235,325-497,607-643,822-839` grows
//! quotients by occurrence matches, retains the greatest clause reduction,
//! and installs divider and quotient clauses before removing the matrix.

use super::{ClauseRef, Lit, Solver};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::time::Instant;

struct FactorLimit {
    budget: u64,
    next_poll: u64,
    stopped: bool,
    terminate: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    deadline: Option<Instant>,
}

impl FactorLimit {
    fn interrupted(&mut self, ticks: u64, force: bool) -> bool {
        if self.stopped || ticks >= self.budget {
            return true;
        }
        if !force && ticks < self.next_poll {
            return false;
        }
        self.next_poll = ticks.saturating_add(1024);
        self.stopped = self.terminate.as_ref().is_some_and(|t| t.load(Ordering::Relaxed))
            || self.deadline.is_some_and(|d| Instant::now() >= d);
        self.stopped
    }
}

fn snapshot_cost(factors: usize, quotient: &BTreeMap<Vec<Lit>, Vec<ClauseRef>>) -> u64 {
    quotient
        .iter()
        .fold(factors as u64, |cost, (remainder, row)| cost.saturating_add((remainder.len() + row.len() + 1) as u64))
}

impl Solver {
    pub(super) fn factor(&mut self) {
        // The setup and all candidate scans count towards the global work limit.
        let mut ticks = 1u64;
        let budget =
            100_000_000u64.min(self.work_limit.map_or(u64::MAX, |n| n.saturating_sub(self.stats.work_ticks())));
        let mut limit = FactorLimit {
            budget,
            next_poll: 0,
            stopped: false,
            terminate: self.terminate.clone(),
            deadline: self.deadline,
        };
        let initial_lits = self.vals.len();
        // Account for the per-literal index before allocating it.
        let index_cost = initial_lits as u64;
        if limit.interrupted(ticks, true) || index_cost >= budget.saturating_sub(ticks) {
            self.stats.factor_ticks = self.stats.factor_ticks.saturating_add(ticks.min(budget));
            return;
        }
        ticks += index_cost;
        let mut occurrences = vec![Vec::<ClauseRef>::new(); initial_lits];
        for cref in self.db.refs() {
            if limit.interrupted(ticks, false) {
                self.stats.factor_ticks = self.stats.factor_ticks.saturating_add(ticks);
                return;
            }
            let cost = self.db.len(cref) as u64 + 1;
            if cost >= budget.saturating_sub(ticks) {
                self.stats.factor_ticks = self.stats.factor_ticks.saturating_add(budget);
                return;
            }
            ticks += cost;
            if self.db.is_deleted(cref)
                || self.db.is_learnt(cref)
                || self.db.len(cref) > 5
                || self.db.lits(cref).iter().any(|&l| self.value(l) != 0)
            {
                continue;
            }
            for lit in self.db.lits(cref) {
                occurrences[lit.code()].push(cref);
            }
        }
        let mut order: Vec<_> = (0..initial_lits).filter(|&l| occurrences[l].len() >= 2).collect();
        order.sort_unstable_by_key(|&l| (std::cmp::Reverse(occurrences[l].len()), l));
        let mut factor_marks = vec![false; initial_lits];
        'candidates: for first in order {
            if limit.interrupted(ticks, false) {
                break;
            }
            let first_lit = Lit::from_code(first as u32);
            let mut quotient = BTreeMap::<Vec<Lit>, Vec<ClauseRef>>::new();
            for &cref in &occurrences[first] {
                ticks = ticks.saturating_add(1);
                if limit.interrupted(ticks, false) {
                    break 'candidates;
                }
                if self.db.is_deleted(cref) {
                    continue;
                }
                let mut remainder: Vec<_> = self.db.lits(cref).iter().copied().filter(|&l| l != first_lit).collect();
                remainder.sort_unstable();
                quotient.entry(remainder).or_insert_with(|| vec![cref]);
            }
            let mut factors = vec![first_lit];
            factor_marks[first] = true;
            let mut best = None;
            loop {
                let mut matches = BTreeMap::<Lit, BTreeMap<Vec<Lit>, ClauseRef>>::new();
                for remainder in quotient.keys() {
                    let Some(&anchor) = remainder.iter().min_by_key(|l| occurrences[l.code()].len()) else { continue };
                    for &cref in &occurrences[anchor.code()] {
                        ticks = ticks.saturating_add(self.db.len(cref) as u64 + 1);
                        if limit.interrupted(ticks, false) {
                            break;
                        }
                        if self.db.is_deleted(cref) || self.db.len(cref) != remainder.len() + 1 {
                            continue;
                        }
                        let mut extra = None;
                        let mut valid = true;
                        for &lit in self.db.lits(cref) {
                            if remainder.binary_search(&lit).is_err() && extra.replace(lit).is_some() {
                                valid = false;
                                break;
                            }
                        }
                        if valid
                            && let Some(lit) = extra
                            && lit.code() < initial_lits
                            && !factor_marks[lit.code()]
                        {
                            matches.entry(lit).or_default().entry(remainder.clone()).or_insert(cref);
                        }
                    }
                    if limit.interrupted(ticks, false) {
                        break;
                    }
                }
                if limit.interrupted(ticks, false) {
                    break;
                }
                let Some((next, matching)) = matches
                    .into_iter()
                    .filter(|(_, m)| m.len() >= 2)
                    .max_by_key(|(lit, m)| (m.len(), occurrences[lit.code()].len(), std::cmp::Reverse(lit.code())))
                else {
                    break;
                };
                let mut next_quotient = BTreeMap::new();
                for (remainder, cref) in matching {
                    let mut row = quotient.remove(&remainder).expect("matched remainder");
                    row.push(cref);
                    next_quotient.insert(remainder, row);
                }
                factors.push(next);
                factor_marks[next.code()] = true;
                quotient = next_quotient;
                let before = factors.len().saturating_mul(quotient.len());
                let after = factors.len().saturating_add(quotient.len());
                let saving = before.saturating_sub(after);
                if saving > best.as_ref().map_or(0, |(saving, _, _)| *saving) {
                    let cost = snapshot_cost(factors.len(), &quotient);
                    if cost >= budget.saturating_sub(ticks) {
                        ticks = budget;
                        break;
                    }
                    ticks += cost;
                    best = Some((saving, factors.clone(), quotient.clone()));
                }
            }
            for factor in &factors {
                factor_marks[factor.code()] = false;
            }
            // A replacement is atomic: no proof or database edits after interruption.
            if limit.interrupted(ticks, true) {
                break;
            }
            let Some((_, factors, quotient)) = best else { continue };
            if self.internal_num_vars() > sat_types::Var::MAX_INDEX {
                break;
            }
            if self.external_to_internal.is_none() {
                self.external_to_internal = Some((0..self.external_vars).collect());
            }
            let fresh = sat_types::Var::from_index(self.internal_num_vars()).positive();
            self.ensure_internal_vars(self.internal_num_vars() + 1);
            occurrences.resize_with(self.vals.len(), Vec::new);
            let mut added_literals = 0u64;
            // The first literal is the RAT pivot and must stay first in the proof.
            for &factor in &factors {
                let clause = [fresh, factor];
                if let Some(proof) = &mut self.proof {
                    proof.add(&clause);
                }
                let cref = self.db.alloc(&clause, false, 0);
                self.attach(cref);
                for lit in clause {
                    occurrences[lit.code()].push(cref);
                }
                added_literals += 2;
            }
            let mut removed = BTreeSet::new();
            let quotient_count = quotient.len() as u64;
            for (remainder, row) in quotient {
                let mut clause = Vec::with_capacity(remainder.len() + 1);
                clause.push(!fresh);
                clause.extend(remainder);
                if let Some(proof) = &mut self.proof {
                    proof.add(&clause);
                }
                let cref = self.db.alloc(&clause, false, 0);
                self.attach(cref);
                for &lit in &clause {
                    occurrences[lit.code()].push(cref);
                }
                added_literals += clause.len() as u64;
                removed.extend(row.into_iter().map(ClauseRef::raw));
            }
            let mut removed_literals = 0u64;
            let removed_count = removed.len() as u64;
            for raw in removed {
                let cref = ClauseRef::from_raw(raw);
                removed_literals += self.db.len(cref) as u64;
                self.delete_clause(cref);
            }
            self.stats.factor_variables += 1;
            self.stats.factor_clauses_removed += removed_count - factors.len() as u64 - quotient_count;
            self.stats.factor_literals_removed += removed_literals.saturating_sub(added_literals);
            self.subsume_dirty = true;
        }
        self.remove_deleted_watches();
        self.stats.factor_ticks = self.stats.factor_ticks.saturating_add(ticks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;
    use sat_types::Var;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    fn clique(solver: &mut Solver, n: u32) {
        for a in 0..n {
            for b in a + 1..n {
                solver.add_clause(&[Var::from_index(a).negative(), Var::from_index(b).negative()]);
            }
        }
    }

    #[test]
    fn factor_limit_polls_during_growth_and_before_commit() {
        let stop = Arc::new(AtomicBool::new(false));
        let mut limit =
            FactorLimit { budget: 10_000, next_poll: 0, stopped: false, terminate: Some(stop.clone()), deadline: None };
        assert!(!limit.interrupted(1, false));
        stop.store(true, Ordering::Relaxed);
        assert!(!limit.interrupted(2, false));
        assert!(limit.interrupted(1025, false));
        assert!(limit.interrupted(1025, false));
        limit.stopped = false;
        limit.next_poll = u64::MAX;
        assert!(limit.interrupted(1026, true));
        stop.store(false, Ordering::Relaxed);
        limit.stopped = false;
        limit.deadline = Some(Instant::now());
        assert!(limit.interrupted(1027, true));
    }

    #[test]
    fn factor_setup_obeys_remaining_work() {
        let mut solver = Solver::new(Config { factor: true, subsume: false, ..Config::default() });
        clique(&mut solver, 30);
        let before = solver.stats.work_ticks();
        solver.set_tick_limit(Some(before + 80));
        solver.factor();
        assert!(solver.stats.factor_ticks <= 83);
        assert_eq!(solver.stats.factor_variables, 0);
        assert!(solver.stats.factor_ticks >= 60);
    }

    #[test]
    fn clique_growth_charges_snapshot_copies() {
        let mut quotient = BTreeMap::new();
        quotient.insert(vec![Var::from_index(0).positive()], vec![ClauseRef::NONE; 3]);
        quotient.insert(vec![Var::from_index(1).positive(), Var::from_index(2).positive()], vec![ClauseRef::NONE; 3]);
        assert_eq!(snapshot_cost(3, &quotient), 14);
        let mut solver = Solver::new(Config { factor: true, subsume: false, ..Config::default() });
        clique(&mut solver, 30);
        solver.factor();
        assert!(solver.stats.factor_variables > 0);
        assert!(solver.stats.factor_ticks > 30 * 29 / 2 * 3);
    }
}
