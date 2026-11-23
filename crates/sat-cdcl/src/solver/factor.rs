//! Bounded structured variable addition at the root.
//!
//! Kissat 4.0.4 `factor.c:211-235,325-497,607-643,822-839` grows
//! quotients by occurrence matches, retains the greatest clause reduction,
//! and installs divider and quotient clauses before removing the matrix.

use super::{ClauseRef, Lit, Solver};
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::sync::atomic::Ordering;
use std::time::Instant;

/// A quotient remainder has at most four literals. Zero padding compares
/// lexicographically like slices because literal code zero is the minimum;
/// the length breaks ties when the remaining literals are also zero.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Remainder {
    lits: [Lit; 4],
    len: usize,
}

impl Remainder {
    fn from_clause(clause: &[Lit], factor: Lit) -> Self {
        let mut result = Self { lits: [Lit::from_code(0); 4], len: 0 };
        for &lit in clause {
            if lit != factor {
                result.lits[result.len] = lit;
                result.len += 1;
            }
        }
        result.lits[..result.len].sort_unstable();
        result
    }

    fn as_slice(&self) -> &[Lit] {
        &self.lits[..self.len]
    }

    fn len(&self) -> usize {
        self.len
    }
}

struct FactorLimit {
    budget: u64,
    next_poll: u64,
    stopped: bool,
    terminate: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    terminate_callback: Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>,
    deadline: Option<Instant>,
}

impl FactorLimit {
    fn interrupted(&mut self, ticks: u64, force: bool) -> bool {
        ticks >= self.budget || self.cancelled(ticks, force)
    }

    fn cancelled(&mut self, ticks: u64, force: bool) -> bool {
        if self.stopped {
            return true;
        }
        if !force && ticks < self.next_poll {
            return false;
        }
        self.next_poll = ticks.saturating_add(1024);
        self.stopped = self.terminate.as_ref().is_some_and(|t| t.load(Ordering::Relaxed))
            || self.terminate_callback.as_ref().is_some_and(|callback| callback())
            || self.deadline.is_some_and(|d| Instant::now() >= d);
        self.stopped
    }

    fn allow_commit(&mut self, ticks: u64, user_budget: Option<u64>) -> bool {
        !self.cancelled(ticks, true) && user_budget.is_none_or(|n| ticks < n)
    }
}

fn snapshot_cost(factors: usize, quotient: &BTreeMap<Remainder, Vec<ClauseRef>>) -> u64 {
    quotient
        .iter()
        .fold(factors as u64, |cost, (remainder, row)| cost.saturating_add((remainder.len() + row.len() + 1) as u64))
}

fn commit_cost(factors: usize, quotient: &BTreeMap<Remainder, Vec<ClauseRef>>) -> u64 {
    quotient.iter().fold((factors as u64).saturating_mul(4), |cost, (remainder, row)| {
        let clause = remainder.len() as u64 + 1;
        cost.saturating_add(clause.saturating_mul(row.len() as u64 + 1)).saturating_add(row.len() as u64 + 4)
    })
}

/// Hard cap on one pass.
const PASS_TICKS: u64 = 5_000_000_000;
/// Work a pass may spend before its first profitable replacement. Reaching kissat's
/// reduction on reg-n takes 0.8 G ticks; a formula with nothing to factor (5.2M binary
/// clauses of an affine plane) would otherwise burn the whole pass cap, 34 s.
const IDLE_TICKS: u64 = 100_000_000;
/// Further work earned by each clause a replacement removes (reg-n needs about 1,750).
const TICKS_PER_REMOVED_CLAUSE: u64 = 10_000;

impl Solver {
    pub(super) fn factor(&mut self) {
        self.factor_with_budget(PASS_TICKS, IDLE_TICKS);
    }

    fn factor_with_budget(&mut self, pass_budget: u64, idle_budget: u64) {
        // Candidate selection stops once the work exceeds what progress has earned.
        let mut allowance = idle_budget;
        // The setup and all candidate scans count towards the global work limit.
        let mut ticks = 1u64;
        let user_budget = self.work_limit.map(|n| n.saturating_sub(self.stats.work_ticks()));
        let budget = pass_budget.min(user_budget.unwrap_or(u64::MAX));
        let mut limit = FactorLimit {
            budget,
            next_poll: 0,
            stopped: false,
            terminate: self.terminate.clone(),
            terminate_callback: self.terminate_callback.clone(),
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
        // Substitution can turn different binary clauses into duplicates.
        // Remove those before building matrices, just as dense-mode entry does.
        if index_cost < budget.saturating_sub(ticks) {
            ticks += index_cost;
            let mut seen = vec![usize::MAX; initial_lits];
            let mut duplicates = Vec::new();
            for (first, refs) in occurrences.iter().enumerate() {
                for &cref in refs {
                    ticks = ticks.saturating_add(1).min(budget);
                    if limit.interrupted(ticks, false) {
                        self.stats.factor_ticks = self.stats.factor_ticks.saturating_add(ticks);
                        return;
                    }
                    if self.db.len(cref) != 2 {
                        continue;
                    }
                    let a = self.db.lit(cref, 0).code();
                    let b = self.db.lit(cref, 1).code();
                    if first != a.min(b) {
                        continue;
                    }
                    let other = a.max(b);
                    if seen[other] == first {
                        duplicates.push(cref);
                    } else {
                        seen[other] = first;
                    }
                }
            }
            if !duplicates.is_empty() {
                let cleanup = occurrences.iter().fold(0u64, |sum, refs| sum.saturating_add(refs.len() as u64));
                let cost = cleanup.saturating_add((duplicates.len() as u64).saturating_mul(3));
                if cost < budget.saturating_sub(ticks) && limit.allow_commit(ticks, user_budget) {
                    ticks += cost;
                    self.stats.factor_clauses_removed += duplicates.len() as u64;
                    self.stats.factor_literals_removed += 2 * duplicates.len() as u64;
                    for cref in duplicates {
                        self.delete_clause(cref);
                    }
                    for refs in &mut occurrences {
                        refs.retain(|&cref| !self.db.is_deleted(cref));
                    }
                    self.subsume_dirty = true;
                }
            }
        }
        // Keep live occurrence counts separate from the lazy occurrence lists.
        // Reinsert changed literals, including previously processed candidates.
        let mut counts: Vec<_> = occurrences.iter().map(Vec::len).collect();
        let mut versions = vec![0u64; initial_lits];
        let mut order = BinaryHeap::new();
        for (lit, &count) in counts.iter().enumerate() {
            if count >= 2 {
                order.push((count, std::cmp::Reverse(lit), 0u64));
            }
        }
        let mut touched = vec![false; initial_lits];
        let mut changed = Vec::new();
        let mut remainder_marks = vec![0u8; initial_lits];
        let mut factor_marks = vec![false; initial_lits];
        // Count matches without allocating a tree entry for every matching row.
        // Only the selected factor needs its clause references recovered.
        let mut match_counts = vec![0usize; initial_lits];
        let mut matched_lits = Vec::new();
        let mut match_seen = vec![0u64; initial_lits];
        let mut match_stamp = 0u64;
        'candidates: while let Some((_, std::cmp::Reverse(first), version)) = order.pop() {
            if versions[first] != version {
                continue;
            }
            if limit.interrupted(ticks, false) || ticks >= allowance {
                break;
            }
            // Scans inside one candidate stop at the allowance too; a matrix saved before
            // that point can still be committed.
            limit.budget = budget.min(allowance);
            let first_lit = Lit::from_code(first as u32);
            let mut quotient = BTreeMap::<Remainder, Vec<ClauseRef>>::new();
            for &cref in &occurrences[first] {
                ticks = ticks.saturating_add(1);
                if limit.interrupted(ticks, false) {
                    break 'candidates;
                }
                if self.db.is_deleted(cref) {
                    continue;
                }
                let remainder = Remainder::from_clause(self.db.lits(cref), first_lit);
                quotient.entry(remainder).or_insert_with(|| vec![cref]);
            }
            let mut factors = vec![first_lit];
            factor_marks[first] = true;
            let mut best = None;
            let mut reserved = 0u64;
            loop {
                for remainder in quotient.keys() {
                    let Some(&anchor) = remainder.as_slice().iter().min_by_key(|l| occurrences[l.code()].len()) else {
                        continue;
                    };
                    match_stamp += 1;
                    for lit in remainder.as_slice() {
                        remainder_marks[lit.code()] = 1;
                    }
                    for &cref in &occurrences[anchor.code()] {
                        ticks = ticks.saturating_add(self.db.len(cref) as u64 + 1).min(limit.budget);
                        if limit.interrupted(ticks, false) {
                            break;
                        }
                        if self.db.is_deleted(cref) || self.db.len(cref) != remainder.len() + 1 {
                            continue;
                        }
                        let mut extra = None;
                        let mut valid = true;
                        for &lit in self.db.lits(cref) {
                            if remainder_marks[lit.code()] == 0 && extra.replace(lit).is_some() {
                                valid = false;
                                break;
                            }
                        }
                        if valid
                            && let Some(lit) = extra
                            && lit.code() < initial_lits
                            && !factor_marks[lit.code()]
                        {
                            let index = lit.code();
                            if match_seen[index] != match_stamp {
                                match_seen[index] = match_stamp;
                                if match_counts[index] == 0 {
                                    matched_lits.push(index);
                                }
                                match_counts[index] += 1;
                            }
                        }
                    }
                    for lit in remainder.as_slice() {
                        remainder_marks[lit.code()] = 0;
                    }
                    if limit.interrupted(ticks, false) {
                        break;
                    }
                }
                let next = matched_lits
                    .iter()
                    .copied()
                    .filter(|&lit| match_counts[lit] >= 2)
                    .max_by_key(|&lit| (match_counts[lit], occurrences[lit].len(), std::cmp::Reverse(lit)));
                // Every counted row is one clause to recover below; the scan can stop there.
                let wanted = next.map_or(0, |lit| match_counts[lit]);
                for lit in matched_lits.drain(..) {
                    match_counts[lit] = 0;
                }
                if limit.interrupted(ticks, false) {
                    break;
                }
                let Some(next) = next else { break };
                let next = Lit::from_code(next as u32);
                let mut next_quotient = BTreeMap::new();
                for &cref in &occurrences[next.code()] {
                    ticks = ticks.saturating_add(self.db.len(cref) as u64 + 1).min(limit.budget);
                    if limit.interrupted(ticks, false) {
                        break;
                    }
                    if self.db.is_deleted(cref) || self.db.len(cref) > 5 {
                        continue;
                    }
                    let remainder = Remainder::from_clause(self.db.lits(cref), next);
                    if let Some((remainder, mut row)) = quotient.remove_entry(&remainder) {
                        row.push(cref);
                        next_quotient.insert(remainder, row);
                        if next_quotient.len() == wanted {
                            break;
                        }
                    }
                }
                if limit.interrupted(ticks, false) {
                    break;
                }
                factors.push(next);
                factor_marks[next.code()] = true;
                quotient = next_quotient;
                let before = factors.len().saturating_mul(quotient.len());
                let after = factors.len().saturating_add(quotient.len());
                let saving = before.saturating_sub(after);
                if saving > best.as_ref().map_or(0, |(saving, _, _)| *saving) {
                    let cost = snapshot_cost(factors.len(), &quotient);
                    let new_reserve = commit_cost(factors.len(), &quotient);
                    if cost.saturating_add(new_reserve) > budget.saturating_sub(ticks) {
                        break;
                    }
                    ticks += cost;
                    reserved = new_reserve;
                    limit.budget = (budget - reserved).min(allowance);
                    best = Some((saving, factors.clone(), quotient.clone()));
                }
            }
            for factor in &factors {
                factor_marks[factor.code()] = false;
            }
            // The scan cap leaves room to install the best snapshot. External
            // interruption still aborts before any proof or database edit.
            if !limit.allow_commit(ticks, user_budget) {
                break;
            }
            let Some((_, factors, quotient)) = best else { continue };
            ticks = ticks.saturating_add(reserved);
            limit.budget = budget;
            if self.internal_num_vars() > sat_types::Var::MAX_INDEX {
                break;
            }
            if self.external_to_internal.is_none() {
                self.external_to_internal = Some((0..self.external_vars).collect());
            }
            let fresh = sat_types::Var::from_index(self.internal_num_vars()).positive();
            self.ensure_internal_vars(self.internal_num_vars() + 1);
            occurrences.resize_with(self.vals.len(), Vec::new);
            remainder_marks.resize(self.vals.len(), 0);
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
                    if lit.code() < initial_lits {
                        counts[lit.code()] += 1;
                        if !touched[lit.code()] {
                            touched[lit.code()] = true;
                            changed.push(lit.code());
                        }
                    }
                }
                added_literals += 2;
            }
            let mut removed = BTreeSet::new();
            let quotient_count = quotient.len() as u64;
            for (remainder, row) in quotient {
                let mut clause = Vec::with_capacity(remainder.len() + 1);
                clause.push(!fresh);
                clause.extend_from_slice(remainder.as_slice());
                if let Some(proof) = &mut self.proof {
                    proof.add(&clause);
                }
                let cref = self.db.alloc(&clause, false, 0);
                self.attach(cref);
                for &lit in &clause {
                    occurrences[lit.code()].push(cref);
                    if lit.code() < initial_lits {
                        counts[lit.code()] += 1;
                        if !touched[lit.code()] {
                            touched[lit.code()] = true;
                            changed.push(lit.code());
                        }
                    }
                }
                added_literals += clause.len() as u64;
                removed.extend(row.into_iter().map(ClauseRef::raw));
            }
            let mut removed_literals = 0u64;
            let removed_count = removed.len() as u64;
            for raw in removed {
                let cref = ClauseRef::from_raw(raw);
                removed_literals += self.db.len(cref) as u64;
                for &lit in self.db.lits(cref) {
                    if lit.code() < initial_lits {
                        counts[lit.code()] -= 1;
                        if !touched[lit.code()] {
                            touched[lit.code()] = true;
                            changed.push(lit.code());
                        }
                    }
                }
                self.delete_clause(cref);
            }
            for lit in changed.drain(..) {
                let cleanup_cost = occurrences[lit].len() as u64;
                if cleanup_cost <= budget.saturating_sub(ticks) {
                    ticks += cleanup_cost;
                    occurrences[lit].retain(|&cref| !self.db.is_deleted(cref));
                }
                touched[lit] = false;
                versions[lit] += 1;
                if counts[lit] >= 2 {
                    order.push((counts[lit], std::cmp::Reverse(lit), versions[lit]));
                }
            }
            self.stats.factor_variables += 1;
            let net_removed = removed_count - factors.len() as u64 - quotient_count;
            self.stats.factor_clauses_removed += net_removed;
            allowance = allowance.saturating_add(net_removed.saturating_mul(TICKS_PER_REMOVED_CLAUSE));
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

    #[test]
    fn remainder_order_matches_literal_slice_order() {
        let a = Var::from_index(0).positive();
        let b = Var::from_index(1).positive();
        let c = Var::from_index(2).positive();
        let factor = Var::from_index(3).positive();
        let rows = [&[a][..], &[a, b], &[a, c], &[b], &[b, c]];
        let keys: Vec<_> = rows
            .iter()
            .map(|row| {
                let mut clause = row.to_vec();
                clause.push(factor);
                Remainder::from_clause(&clause, factor)
            })
            .collect();
        for (i, left) in keys.iter().enumerate() {
            for (j, right) in keys.iter().enumerate() {
                assert_eq!(left.cmp(right), rows[i].cmp(rows[j]));
            }
        }
    }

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
        let mut limit = FactorLimit {
            budget: 10_000,
            next_poll: 0,
            stopped: false,
            terminate: Some(stop.clone()),
            terminate_callback: None,
            deadline: None,
        };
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
        let mut solver = Solver::new(Config { factor: true, subsume: false, ..Config::baseline() });
        clique(&mut solver, 30);
        let before = solver.stats.work_ticks();
        solver.set_tick_limit(Some(before + 80));
        solver.factor();
        assert!(solver.stats.factor_ticks <= 83);
        assert_eq!(solver.stats.factor_variables, 0);
        assert!(solver.stats.factor_ticks >= 60);
    }

    #[test]
    fn scan_cap_commits_best_but_external_interrupt_does_not() {
        let mut solver = Solver::new(Config { factor: true, subsume: false, ..Config::baseline() });
        clique(&mut solver, 30);
        // Include the charged duplicate-index scan before matrix growth.
        solver.factor_with_budget(6_000, u64::MAX);
        assert_eq!(solver.stats.factor_ticks, 6_000);
        assert!(solver.stats.factor_variables > 0);
        assert!(solver.stats.factor_clauses_removed > 0);

        let mut limit = FactorLimit {
            budget: 10,
            next_poll: 0,
            stopped: false,
            terminate: None,
            terminate_callback: None,
            deadline: None,
        };
        assert!(limit.interrupted(10, false));
        assert!(limit.allow_commit(10, None));
        assert!(!limit.allow_commit(10, Some(10)));
        limit.deadline = Some(Instant::now());
        assert!(!limit.allow_commit(10, None));
    }

    #[test]
    fn pass_without_progress_stops_at_the_idle_allowance() {
        // A long cycle of binary clauses: every literal is a candidate, no matrix exists.
        let run = |idle_budget: u64| {
            let mut solver = Solver::new(Config { factor: true, subsume: false, ..Config::baseline() });
            let n = 20_000;
            for a in 0..n {
                solver.add_clause(&[Var::from_index(a).negative(), Var::from_index((a + 1) % n).negative()]);
            }
            solver.factor_with_budget(u64::MAX, idle_budget);
            assert_eq!(solver.stats.factor_variables, 0);
            solver.stats.factor_ticks
        };
        let unbounded = run(u64::MAX);
        let idle_budget = unbounded / 2;
        let bounded = run(idle_budget);
        assert!(bounded >= idle_budget);
        assert!(bounded < idle_budget + 1_000);
    }

    #[test]
    fn clique_growth_charges_snapshot_copies() {
        let mut quotient = BTreeMap::new();
        let a = Var::from_index(0).positive();
        let b = Var::from_index(1).positive();
        let c = Var::from_index(2).positive();
        quotient.insert(Remainder::from_clause(&[a, b], b), vec![ClauseRef::NONE; 3]);
        quotient.insert(Remainder::from_clause(&[b, c, a], a), vec![ClauseRef::NONE; 3]);
        assert_eq!(snapshot_cost(3, &quotient), 14);
        let mut solver = Solver::new(Config { factor: true, subsume: false, ..Config::baseline() });
        clique(&mut solver, 30);
        solver.factor();
        assert!(solver.stats.factor_variables > 0);
        assert!(solver.stats.factor_ticks > 30 * 29 / 2 * 3);
    }
}
