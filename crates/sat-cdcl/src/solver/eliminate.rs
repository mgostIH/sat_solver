//! Bounded variable elimination (Eén and Biere, SatELite 2005) and model
//! extension (Järvisalo, Heule and Biere, 2012). Incremental restoration
//! follows Fazekas, Biere and Scholl, 2019. See also kissat's `eliminate.c`,
//! `resolve.c`, `weaken.c` and `extend.c`.

use super::{ClauseRef, Lit, Solver};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::sync::atomic::Ordering;
use std::time::Instant;

#[inline(never)]
fn poll_interrupt(
    terminate: &Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    deadline: Option<Instant>,
    remaining_work: Option<u64>,
    ticks: u64,
    callback: &Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>,
) -> bool {
    terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
        || deadline.is_some_and(|limit| Instant::now() >= limit)
        || remaining_work.is_some_and(|remaining| ticks >= remaining)
        || callback.as_ref().is_some_and(|callback| callback())
}

pub(super) struct Elimination {
    variable: usize,
    clauses: Vec<(Lit, Vec<Lit>)>,
}

impl Solver {
    /// Eliminate at the root. Occurrences are append-only until the round ends;
    /// deleted entries are ignored, as in the subsumption pass.
    pub(super) fn eliminate(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        debug_assert_eq!(self.qhead, self.trail.len());
        if self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
            || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
            || self.callback_terminated()
            || self.work_limit_reached()
        {
            return;
        }
        let setup = (self.db.arena_words() as u64)
            .saturating_add(self.db.irredundant_literals() as u64)
            .saturating_add(self.vals.len() as u64);
        let search_ticks = self.search_ticks();
        let mut budget = self.config.eliminate_min_effort.max(
            search_ticks
                .saturating_sub(self.last_eliminate_search_ticks)
                .saturating_mul(self.config.eliminate_effort_permille)
                / 1000,
        );
        if self.stats.eliminate_rounds == 0 {
            budget = budget.max(setup.saturating_mul(20));
        } else if budget < setup.saturating_mul(2) {
            return;
        }
        let terminate = self.terminate.clone();
        let terminate_callback = self.terminate_callback.clone();
        let deadline = self.deadline;
        let remaining_work = self.work_limit.map(|limit| limit.saturating_sub(self.stats.work_ticks()));
        let mut next_poll = 0u64;
        let mut interrupted = |ticks: u64| {
            if ticks < next_poll {
                return false;
            }
            next_poll = ticks.saturating_add(4096);
            poll_interrupt(&terminate, deadline, remaining_work, ticks, &terminate_callback)
        };
        let mut work = 0u64;
        self.simplify();
        // Root-false literals must be removed before attaching resolvents:
        // their watch events have already been consumed.
        let refs: Vec<_> = self.db.refs().collect();
        for cref in refs {
            work = work.saturating_add(self.db.len(cref) as u64 + 1);
            if interrupted(work) {
                self.remove_deleted_watches();
                self.stats.eliminate_ticks = self.stats.eliminate_ticks.saturating_add(work);
                return;
            }
            if self.db.is_deleted(cref) || self.db.is_learnt(cref) {
                continue;
            }
            if self.db.lits(cref).iter().all(|lit| self.value(*lit) == 0) {
                continue;
            }
            let shortened: Vec<_> = self.db.lits(cref).iter().copied().filter(|lit| self.value(*lit) == 0).collect();
            debug_assert!(shortened.len() >= 2);
            if let Some(proof) = &mut self.proof {
                proof.add(&shortened);
            }
            self.delete_clause(cref);
            let replacement = self.db.alloc(&shortened, false, 0);
            self.attach(replacement);
            self.subsume_dirty = true;
        }
        self.remove_deleted_watches();
        let mut ticks = setup;
        let mut occurrences = vec![Vec::<ClauseRef>::new(); self.vals.len()];
        let mut clause_count = 0u64;
        for cref in self.db.refs() {
            work = work.saturating_add(self.db.len(cref) as u64 + 1);
            if interrupted(work) {
                self.stats.eliminate_ticks = self.stats.eliminate_ticks.saturating_add(work);
                return;
            }
            if !self.db.is_deleted(cref) && !self.db.is_learnt(cref) {
                clause_count += 1;
                for lit in self.db.lits(cref) {
                    occurrences[lit.code()].push(cref);
                }
            }
        }
        ticks = ticks.max(work);
        self.last_eliminate_search_ticks = search_ticks;
        self.stats.eliminate_rounds += 1;
        let mut protected = vec![false; self.internal_num_vars() as usize];
        for &lit in &self.assumptions {
            protected[lit.var().index()] = true;
        }
        let mut queue = BinaryHeap::new();
        for v in 0..protected.len() {
            let pos = occurrences[2 * v].len();
            let neg = occurrences[2 * v + 1].len();
            if pos + neg > 0 {
                queue.push(Reverse((pos.saturating_mul(neg), v)));
            }
        }
        if self.stats.eliminate_rounds == 1 {
            self.stats.eliminate_initial_vars = queue.len() as u64;
            self.stats.eliminate_initial_clauses = clause_count;
            self.stats.eliminate_initial_literals = self.db.irredundant_literals() as u64;
        }
        let bound = self.config.eliminate_bound.saturating_add((self.stats.eliminate_rounds - 1).min(16) as usize);
        let mut units = Vec::new();
        let mut marks = vec![0u32; self.vals.len()];
        let mut stamp = 0u32;
        let mut pos = Vec::new();
        let mut neg = Vec::new();
        let mut batch_lits = Vec::new();
        let mut resolvents = Vec::<std::ops::Range<usize>>::new();
        'candidates: while let Some(Reverse((_, v))) = queue.pop() {
            ticks = ticks.saturating_add(1);
            if ticks >= budget || interrupted(ticks) {
                break;
            }
            if self.eliminated[v]
                || protected[v]
                || self.vals[2 * v] != 0
                || self.representatives[2 * v].var().index() != v
            {
                continue;
            }
            pos.clear();
            neg.clear();
            for (code, collected) in [(2 * v, &mut pos), (2 * v + 1, &mut neg)] {
                for &cref in &occurrences[code] {
                    ticks = ticks.saturating_add(1);
                    if ticks >= budget || interrupted(ticks) {
                        break 'candidates;
                    }
                    if !self.db.is_deleted(cref) {
                        collected.push(cref);
                        if collected.len() > self.config.eliminate_occ_limit {
                            continue 'candidates;
                        }
                    }
                }
            }
            if pos.len() + neg.len() == 0
                || (!pos.is_empty()
                    && !neg.is_empty()
                    && pos.len().saturating_add(neg.len()) > self.config.eliminate_occ_limit)
            {
                continue;
            }
            let max_resolvents = (pos.len() + neg.len()).saturating_add(bound);
            resolvents.clear();
            let mut accepted_lits = 0;
            let mut resolvent_hashes = HashSet::new();
            for &a in &pos {
                for &b in &neg {
                    ticks = ticks.saturating_add((self.db.len(a) + self.db.len(b)) as u64);
                    if ticks >= budget || interrupted(ticks) {
                        break 'candidates;
                    }
                    stamp = stamp.wrapping_add(1);
                    if stamp == 0 {
                        marks.fill(0);
                        stamp = 1;
                    }
                    // Only accepted ranges survive. Reuse the tail for the next
                    // pair even when the previous pair was discarded mid-clause.
                    batch_lits.truncate(accepted_lits);
                    for &lit in self.db.lits(a) {
                        if lit.var().index() != v {
                            marks[lit.code()] = stamp;
                            batch_lits.push(lit);
                        }
                    }
                    let mut tautology = false;
                    for &lit in self.db.lits(b) {
                        if lit.var().index() == v {
                            continue;
                        }
                        if marks[(!lit).code()] == stamp {
                            tautology = true;
                            break;
                        }
                        if marks[lit.code()] != stamp {
                            marks[lit.code()] = stamp;
                            batch_lits.push(lit);
                        }
                    }
                    if tautology {
                        continue;
                    }
                    let (accepted, resolvent) = batch_lits.split_at_mut(accepted_lits);
                    resolvent.sort_unstable();
                    if let Some(least) = resolvent.iter().min_by_key(|lit| occurrences[lit.code()].len()) {
                        let mut already_present = false;
                        for &cref in &occurrences[least.code()] {
                            ticks = ticks.saturating_add(1);
                            if ticks >= budget || interrupted(ticks) {
                                break 'candidates;
                            }
                            if self.db.is_deleted(cref) || self.db.len(cref) != resolvent.len() {
                                continue;
                            }
                            ticks = ticks.saturating_add(self.db.len(cref) as u64);
                            if self.db.lits(cref).iter().all(|lit| marks[lit.code()] == stamp) {
                                already_present = true;
                                break;
                            }
                        }
                        if already_present {
                            continue;
                        }
                    }
                    let mut hasher = DefaultHasher::new();
                    resolvent.hash(&mut hasher);
                    let hash = hasher.finish();
                    if !resolvent_hashes.insert(hash) {
                        ticks = ticks.saturating_add((resolvents.len() as u64).saturating_mul(resolvent.len() as u64));
                        if ticks >= budget || interrupted(ticks) {
                            break 'candidates;
                        }
                        if resolvents.iter().any(|r| accepted[r.clone()] == *resolvent) {
                            continue;
                        }
                    }
                    if resolvent.len() > self.config.eliminate_clause_limit || resolvents.len() >= max_resolvents {
                        continue 'candidates;
                    }
                    resolvents.push(accepted_lits..batch_lits.len());
                    accepted_lits = batch_lits.len();
                }
            }
            // Account for copying extension clauses, proof/deletion and
            // occurrence insertion before beginning the atomic commit.
            let commit_ticks = pos
                .iter()
                .chain(&neg)
                .fold(0u64, |sum, &cref| sum.saturating_add((self.db.len(cref) as u64).saturating_mul(2)))
                .saturating_add((accepted_lits as u64).saturating_mul(2));
            if ticks.saturating_add(commit_ticks) > budget {
                continue;
            }
            if interrupted(ticks) {
                break;
            }
            ticks = ticks.saturating_add(commit_ticks);
            // Emit all RUP resolvents while both antecedents still exist.
            for range in &resolvents {
                let clause = &batch_lits[range.clone()];
                if clause.is_empty() {
                    self.mark_unsat();
                    break 'candidates;
                }
                if let Some(proof) = &mut self.proof {
                    proof.add(clause);
                }
                self.stats.eliminate_resolvents += 1;
                if self.stats.eliminate_rounds == 1 {
                    self.stats.eliminate_initial_resolvents += 1;
                    self.stats.eliminate_initial_resolvent_literals += clause.len() as u64;
                    self.stats.eliminate_initial_resolvent_max =
                        self.stats.eliminate_initial_resolvent_max.max(clause.len() as u64);
                }
                if clause.len() == 1 {
                    units.push(clause[0]);
                } else {
                    let cref = self.db.alloc(clause, false, 0);
                    self.attach(cref);
                    for lit in clause {
                        occurrences[lit.code()].push(cref);
                    }
                    clause_count += 1;
                    self.subsume_dirty = true;
                }
            }
            let mut removed = Vec::with_capacity(pos.len() + neg.len());
            for (code, refs) in [(2 * v, &pos), (2 * v + 1, &neg)] {
                let witness = Lit::from_code(code as u32);
                for &cref in refs {
                    removed.push((witness, self.db.lits(cref).to_vec()));
                    self.delete_clause(cref);
                    clause_count -= 1;
                    self.stats.eliminate_removed += 1;
                }
            }
            self.eliminated[v] = true;
            self.elimination_index[v] = self.extension.len();
            self.extension.push(Some(Elimination { variable: v, clauses: removed }));
            self.stats.eliminated_vars += 1;
            // Propagate newly derived units before examining further candidates.
            if !units.is_empty() {
                break;
            }
        }
        // Release the largest pivot's scratch before cleanup can allocate a replacement arena.
        drop((pos, neg, batch_lits, resolvents));
        // Learnt clauses mentioning an eliminated variable cannot constrain the
        // projected formula or model extension.
        let learnts = std::mem::take(&mut self.learnts);
        for cref in learnts {
            if self.db.is_deleted(cref) {
                continue;
            }
            ticks = ticks.saturating_add(self.db.len(cref) as u64);
            if self.db.lits(cref).iter().any(|lit| self.eliminated[lit.var().index()]) {
                self.delete_clause(cref);
                self.stats.deleted_learnts += 1;
            } else {
                self.learnts.push(cref);
            }
        }
        if self.stats.eliminate_rounds == 1 {
            self.stats.eliminate_remaining_vars = (0..self.eliminated.len())
                .filter(|&v| {
                    !self.eliminated[v]
                        && occurrences[2 * v].iter().chain(&occurrences[2 * v + 1]).any(|&c| !self.db.is_deleted(c))
                })
                .count() as u64;
            self.stats.eliminate_remaining_clauses = clause_count;
            self.stats.eliminate_remaining_literals = self.db.irredundant_literals() as u64;
        }
        self.remove_deleted_watches();
        self.maybe_collect_garbage();
        for lit in units {
            match self.value(lit) {
                0 => self.assign(lit, ClauseRef::NONE),
                -1 => self.mark_unsat(),
                _ => {}
            }
        }
        if self.ok && self.propagate().is_some() {
            self.mark_unsat();
        }
        self.stats.eliminate_ticks = self.stats.eliminate_ticks.saturating_add(ticks);
    }

    /// Restore the transitive dependency closure before accepting a clause or
    /// assumptions, so no restored clause contains an eliminated variable.
    pub(super) fn restore_literals(&mut self, lits: &[Lit]) {
        if self.stats.eliminated_vars == self.stats.eliminate_restored
            || !lits.iter().any(|lit| self.eliminated[self.representatives[lit.code()].var().index()])
        {
            return;
        }
        let mut pending: Vec<_> = lits.iter().map(|lit| self.representatives[lit.code()].var().index()).collect();
        let mut clauses = Vec::new();
        while let Some(v) = pending.pop() {
            if !self.eliminated[v] {
                continue;
            }
            if let Some(budget) = &mut self.insertion_budget
                && let Err(stop) = budget.reserve(1)
            {
                self.insertion_stop = Some(stop);
                return;
            }
            self.eliminated[v] = false;
            let record = self.extension[self.elimination_index[v]].take().expect("elimination record");
            self.elimination_index[v] = usize::MAX;
            self.stats.eliminate_restored += 1;
            // The focused queue drops eliminated variables when it meets them.
            if self.config.focused_vmtf {
                self.vmtf.relink(v, self.vals[2 * v] == 0);
            }
            if !self.heap.contains(v as u32) {
                self.heap.insert(v as u32, &self.activity);
            }
            for (_, clause) in record.clauses {
                if let Some(budget) = &mut self.insertion_budget
                    && let Err(stop) = budget.reserve(clause.len() as u64 + 1)
                {
                    self.insertion_stop = Some(stop);
                    return;
                }
                for lit in &clause {
                    pending.push(self.representatives[lit.code()].var().index());
                }
                clauses.push(clause);
            }
        }
        if self.stats.eliminated_vars == self.stats.eliminate_restored {
            self.extension.clear();
        } else {
            let live = (self.stats.eliminated_vars - self.stats.eliminate_restored) as usize;
            let dead = self.extension.len() - live;
            if dead >= 64 && dead >= live {
                if let Some(budget) = &mut self.insertion_budget
                    && let Err(stop) = budget.reserve(self.extension.len() as u64)
                {
                    self.insertion_stop = Some(stop);
                    return;
                }
                let mut next = 0;
                self.extension.retain(|record| {
                    if let Some(record) = record {
                        self.elimination_index[record.variable] = next;
                        next += 1;
                        true
                    } else {
                        false
                    }
                });
            }
        }
        for clause in clauses {
            if !self.add_internal_clause(&clause) {
                break;
            }
        }
    }

    /// Reverse elimination order reconstructs witnesses. Substitutions after an
    /// elimination only involve active variables: their final representative is
    /// still active or was eliminated later and has already been reconstructed.
    pub(super) fn extend_model(&self) -> Vec<bool> {
        if self.stats.eliminated_vars == self.stats.eliminate_restored {
            return (0..self.internal_num_vars() as usize)
                .map(|v| self.vals[self.representatives[2 * v].code()] > 0)
                .collect();
        }
        let mut values: Vec<_> = (0..self.internal_num_vars() as usize).map(|v| self.vals[2 * v] > 0).collect();
        for record in self.extension.iter().rev().flatten() {
            for (witness, clause) in &record.clauses {
                if !clause.iter().any(|lit| {
                    let rep = self.representatives[lit.code()];
                    values[rep.var().index()] != rep.is_negative()
                }) {
                    values[record.variable] = witness.is_positive();
                }
            }
        }
        (0..values.len())
            .map(|v| {
                let rep = self.representatives[2 * v];
                values[rep.var().index()] != rep.is_negative()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::{Config, ModePolicy, Solver};
    use sat_types::{Cnf, Status, Var, check_model};

    #[test]
    fn restored_variables_remain_reachable_by_focused_vmtf() {
        let [x, y, z] = [0, 1, 2].map(|v| Var::from_index(v).positive());
        for (switch_after_restore, repeat_assumption) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut solver = Solver::new(Config {
                focused_vmtf: true,
                mode: ModePolicy::Focused,
                eliminate: true,
                subsume: false,
                ..Config::baseline()
            });
            solver.add_clause(&[!x, z]);
            solver.add_clause(&[y, z]);
            assert_eq!(solver.solve_with_assumptions(&[!x]), Status::Sat);
            assert!(solver.eliminated[1] && solver.eliminated[2]);
            if switch_after_restore {
                solver.stable = true;
            }
            for clause in [[y, !z], [!y, z], [!y, !z]] {
                solver.add_clause(&clause);
            }
            assert!(!solver.eliminated[1] && !solver.eliminated[2]);
            if switch_after_restore {
                solver.switch_mode();
                assert!(!solver.stable);
            }
            let status = if repeat_assumption { solver.solve_with_assumptions(&[!x]) } else { solver.solve() };
            assert_eq!(status, Status::Unsat);
        }
    }

    #[test]
    fn restoring_transitive_dependencies_reactivates_vmtf() {
        let [x, y, z, w] = [0, 1, 2, 3].map(|v| Var::from_index(v).positive());
        let mut solver =
            Solver::new(Config { focused_vmtf: true, eliminate: true, subsume: false, ..Config::baseline() });
        for clause in [[x, y], [!x, z], [!y, w]] {
            solver.add_clause(&clause);
        }
        solver.assumptions = vec![z, w];
        solver.eliminate();
        solver.assumptions.clear();
        assert!(solver.eliminated[0] && solver.eliminated[1]);
        // Exhaust the cursor past the eliminated variables before restoring x.
        let mut occupied = solver.vals.clone();
        occupied[2 * z.var().index()] = 1;
        occupied[2 * w.var().index()] = 1;
        assert!(solver.vmtf.pick(&occupied, &solver.eliminated, &solver.representatives).is_none());
        solver.restore_literals(&[x]);
        assert!(!solver.eliminated[0] && !solver.eliminated[1]);
        let mut picked = Vec::new();
        while let Some(v) = solver.vmtf.pick(&solver.vals, &solver.eliminated, &solver.representatives) {
            picked.push(v);
            solver.new_decision_level();
            solver.assign(Var::from_index(v as u32).positive(), crate::clause_db::ClauseRef::NONE);
        }
        assert!(picked.contains(&0) && picked.contains(&1));
    }

    #[test]
    fn substitution_and_elimination_interleave() {
        let x = Var::from_index(0).positive();
        let y = Var::from_index(1).positive();
        let z = Var::from_index(2).positive();
        for substitute_first in [false, true] {
            let mut solver = Solver::new(Config { eliminate: true, subsume: false, ..Config::baseline() });
            let mut cnf = Cnf::with_vars(3);
            for clause in [&[x, y][..], &[!x, z][..]] {
                cnf.add_clause(clause);
                solver.add_clause(clause);
            }
            if !substitute_first {
                solver.assumptions = vec![y, z];
                solver.eliminate();
                assert!(solver.eliminated[0]);
                solver.phase[0] = true;
                solver.rephase();
                assert!(solver.phase[0]);
                solver.assumptions.clear();
            }
            for clause in [&[!y, z][..], &[y, !z][..]] {
                cnf.add_clause(clause);
                solver.add_clause(clause);
            }
            solver.substitute();
            assert!(solver.stats.substituted_vars > 0);
            if substitute_first {
                solver.eliminate();
                assert!(solver.stats.eliminated_vars > 0);
            }
            assert_eq!(solver.solve(), Status::Sat);
            check_model(&cnf, &solver.model().unwrap()).unwrap();
        }
    }

    #[test]
    fn restoring_a_variable_restores_later_dependencies() {
        let x = Var::from_index(0).positive();
        let y = Var::from_index(1).positive();
        let z = Var::from_index(2).positive();
        let w = Var::from_index(3).positive();
        let mut solver = Solver::new(Config { eliminate: true, subsume: false, ..Config::baseline() });
        let mut cnf = Cnf::with_vars(4);
        for clause in [&[x, y][..], &[!x, z][..], &[!y, w][..]] {
            cnf.add_clause(clause);
            solver.add_clause(clause);
        }
        solver.assumptions = vec![z, w];
        solver.eliminate();
        solver.assumptions.clear();
        assert!(solver.eliminated[0] && solver.eliminated[1]);
        assert_eq!(solver.solve_with_assumptions(&[!x]), Status::Sat);
        assert!(!solver.eliminated[0] && !solver.eliminated[1]);
        check_model(&cnf, &solver.model().unwrap()).unwrap();
        assert_eq!(solver.model_value(!x), Some(true));
    }

    #[test]
    fn re_elimination_deduplicates_and_compacts_extension() {
        let lits: Vec<_> = (0..6).map(|v| Var::from_index(v).positive()).collect();
        let [x, y, z, t, w, u] = lits[..] else { unreachable!() };
        let mut solver = Solver::new(Config {
            eliminate: true,
            eliminate_min_effort: 1_000_000,
            subsume: false,
            ..Config::baseline()
        });
        let mut cnf = Cnf::with_vars(6);
        for clause in [&[x, y][..], &[!x, z][..], &[t, w][..], &[!t, u][..]] {
            cnf.add_clause(clause);
            solver.add_clause(clause);
        }
        solver.assumptions = vec![y, z, w, u];
        solver.eliminate();
        assert!(solver.eliminated[0] && solver.eliminated[3]);
        assert_eq!(solver.stats.eliminate_resolvents, 2);
        for _ in 0..160 {
            solver.restore_literals(&[x]);
            assert!(solver.eliminated[3]);
            solver.eliminate();
            assert_eq!(solver.stats.eliminate_resolvents, 2);
            assert!(solver.extension.len() <= 65);
        }
        let live = solver.db.refs().filter(|&c| !solver.db.is_deleted(c) && !solver.db.is_learnt(c)).count();
        assert_eq!(live, 2);
        solver.restore_literals(&[x, t]);
        assert!(solver.extension.is_empty());
        solver.assumptions.clear();
        assert_eq!(solver.solve(), Status::Sat);
        check_model(&cnf, &solver.model().unwrap()).unwrap();
    }

    #[test]
    fn duplicate_resolvents_in_one_batch_are_added_once() {
        let x = Var::from_index(0).positive();
        let a = Var::from_index(1).positive();
        let b = Var::from_index(2).positive();
        let mut solver = Solver::new(Config { eliminate: true, subsume: false, ..Config::baseline() });
        for clause in [&[x, a, b][..], &[x, a][..], &[!x, b][..]] {
            solver.add_clause(clause);
        }
        solver.assumptions = vec![a, b];
        solver.eliminate();
        assert!(solver.eliminated[0]);
        assert_eq!(solver.stats.eliminate_resolvents, 1);
    }

    #[test]
    fn occurrence_limit_counts_both_polarities() {
        let x = Var::from_index(0).positive();
        let a = Var::from_index(1).positive();
        let b = Var::from_index(2).positive();
        let mut solver =
            Solver::new(Config { eliminate: true, eliminate_occ_limit: 3, subsume: false, ..Config::baseline() });
        for clause in [&[x, a][..], &[x, b][..], &[!x, a][..], &[!x, b][..]] {
            solver.add_clause(clause);
        }
        solver.assumptions = vec![a, b];
        solver.eliminate();
        assert!(!solver.eliminated[0]);
    }
}
