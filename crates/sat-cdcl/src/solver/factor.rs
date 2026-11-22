//! Bounded structured variable addition at the root.
//!
//! Kissat 4.0.4 `factor.c:211-235,325-497,607-643,822-839` grows
//! quotients by occurrence matches, retains the greatest clause reduction,
//! and installs divider and quotient clauses before removing the matrix.

use super::{ClauseRef, Lit, Solver};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::time::Instant;

impl Solver {
    pub(super) fn factor(&mut self) {
        // The setup and all candidate scans count towards the global work limit.
        let mut ticks = 1u64;
        let budget =
            100_000_000u64.min(self.work_limit.map_or(u64::MAX, |n| n.saturating_sub(self.stats.work_ticks())));
        let initial_lits = self.vals.len();
        let mut occurrences = vec![Vec::<ClauseRef>::new(); initial_lits];
        for cref in self.db.refs() {
            ticks = ticks.saturating_add(self.db.len(cref) as u64 + 1);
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
        for first in order {
            if ticks >= budget
                || self.terminate.as_ref().is_some_and(|t| t.load(Ordering::Relaxed))
                || self.deadline.is_some_and(|d| Instant::now() >= d)
            {
                break;
            }
            let first_lit = Lit::from_code(first as u32);
            let mut quotient = BTreeMap::<Vec<Lit>, Vec<ClauseRef>>::new();
            for &cref in &occurrences[first] {
                ticks = ticks.saturating_add(1);
                if self.db.is_deleted(cref) {
                    continue;
                }
                let mut remainder: Vec<_> = self.db.lits(cref).iter().copied().filter(|&l| l != first_lit).collect();
                remainder.sort_unstable();
                quotient.entry(remainder).or_insert_with(|| vec![cref]);
            }
            let mut factors = vec![first_lit];
            let mut best = None;
            loop {
                let mut matches = BTreeMap::<Lit, BTreeMap<Vec<Lit>, ClauseRef>>::new();
                for remainder in quotient.keys() {
                    let Some(&anchor) = remainder.iter().min_by_key(|l| occurrences[l.code()].len()) else { continue };
                    for &cref in &occurrences[anchor.code()] {
                        ticks = ticks.saturating_add(self.db.len(cref) as u64 + 1);
                        if ticks >= budget {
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
                            && !factors.contains(&lit)
                        {
                            matches.entry(lit).or_default().entry(remainder.clone()).or_insert(cref);
                        }
                    }
                    if ticks >= budget {
                        break;
                    }
                }
                if ticks >= budget {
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
                quotient = next_quotient;
                let before = factors.len().saturating_mul(quotient.len());
                let after = factors.len().saturating_add(quotient.len());
                let saving = before.saturating_sub(after);
                if saving > best.as_ref().map_or(0, |(saving, _, _)| *saving) {
                    best = Some((saving, factors.clone(), quotient.clone()));
                }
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
