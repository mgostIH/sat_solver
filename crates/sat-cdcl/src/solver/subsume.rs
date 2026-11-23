//! Root-level backward subsumption and self-subsuming resolution (SatELite,
//! Eén and Biere, 2005). Occurrence lists are append-only during a round;
//! deleted entries are skipped and rebuilt next round.

use super::{ClauseRef, Lit, Solver};
use std::sync::atomic::Ordering;
use std::time::Instant;

fn signature(lits: &[Lit]) -> u64 {
    lits.iter().fold(0, |bits, lit| bits | (1u64 << (lit.code() % 64)))
}

struct Occurrences {
    lists: Vec<Vec<u32>>,
    crefs: Vec<ClauseRef>,
    signatures: Vec<u64>,
    sizes: Vec<u32>,
    queue: Vec<u32>,
}

impl Occurrences {
    fn new(num_literals: usize) -> Self {
        Self {
            lists: vec![Vec::new(); num_literals],
            crefs: Vec::new(),
            signatures: Vec::new(),
            sizes: Vec::new(),
            queue: Vec::new(),
        }
    }

    fn insert(&mut self, cref: ClauseRef, lits: &[Lit]) -> u32 {
        let id = self.crefs.len() as u32;
        let size = lits.len() as u32;
        self.crefs.push(cref);
        self.signatures.push(signature(lits));
        self.sizes.push(size);
        for &lit in lits {
            self.lists[lit.code()].push(id);
        }
        id
    }

    /// Rotate the size-ordered initial candidates so repeated capped rounds
    /// resume where the previous round stopped. Replacements follow this sweep.
    fn start_sweep(&mut self, cursor: usize) -> usize {
        let count = self.crefs.len();
        if count == 0 {
            return 0;
        }
        let mut order: Vec<u32> = (0..count as u32).collect();
        order.sort_unstable_by_key(|&id| (self.sizes[id as usize], id));
        let start = cursor % count;
        order.rotate_left(start);
        // Initial ranks are 0..count; replacement IDs are appended in
        // increasing order starting at count, so a FIFO has the same order
        // as the former rank-ordered heap.
        self.queue = order;
        start
    }
}

impl Solver {
    /// Replaces a clause with a RUP strengthening, adding its proof before deletion.
    fn subsume_replace(&mut self, old: ClauseRef, lits: &[Lit]) -> Option<ClauseRef> {
        if lits.is_empty() {
            self.mark_unsat();
            return None;
        }
        if let Some(proof) = &mut self.proof {
            proof.add(lits);
        }
        self.delete_clause(old);
        self.stats.strengthened += 1;
        if lits.len() == 1 {
            match self.value(lits[0]) {
                0 => {
                    self.assign(lits[0], ClauseRef::NONE);
                    self.stats.subsume_units += 1;
                }
                -1 => self.mark_unsat(),
                _ => {}
            }
            None
        } else {
            let new = self.db.alloc(lits, false, 0);
            self.attach(new);
            Some(new)
        }
    }

    /// Attempts SatELite backward subsumption and self-subsuming resolution
    /// (Eén and Biere, 2005) at the root, before assumptions are assigned.
    ///
    /// Setup includes root shortening, arena scans, occurrence construction and
    /// watch cleanup. Reserve at least half the budget for candidate visits.
    /// The first attempt reserves one setup cost for candidate visits. Finding
    /// a reduction earns the former four-setup startup allowance; later rounds
    /// are paid from search ticks and skipped attempts retain that effort.
    pub(super) fn try_simplify_round(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        debug_assert_eq!(self.qhead, self.trail.len());
        let start = Instant::now();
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
            terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
                || terminate_callback.as_ref().is_some_and(|callback| callback())
                || deadline.is_some_and(|limit| Instant::now() >= limit)
                || remaining_work.is_some_and(|remaining| ticks >= remaining)
        };
        if interrupted(0) {
            return;
        }
        let setup = (self.db.arena_words() as u64)
            .saturating_mul(4)
            .saturating_add((self.db.irredundant_literals() as u64).saturating_mul(4))
            .saturating_add((self.vals.len() as u64).saturating_mul(2));
        let search_ticks = self.stats.ticks.saturating_sub(self.last_subsume_ticks);
        let mut budget =
            self.config.subsume_min_effort.max(search_ticks.saturating_mul(self.config.subsume_effort_permille) / 1000);
        let startup = self.stats.subsume_rounds == 0 && self.stats.subsume_skipped == 0;
        let productive_budget = if startup { budget.max(setup.saturating_mul(4)) } else { budget };
        if startup {
            budget = budget.max(setup.saturating_mul(2));
        }
        if budget < setup.saturating_mul(2) {
            self.stats.subsume_skipped += 1;
            self.stats.subsume_seconds += start.elapsed().as_secs_f64();
            return;
        }
        self.simplify();
        debug_assert!(self.trail.iter().all(|l| self.reason[l.var().index()].is_none()));
        self.stats.subsume_rounds += 1;
        self.last_subsume_ticks = self.stats.ticks;
        self.subsume_dirty = false;
        let initial_literals = self.db.irredundant_literals();
        let mut ticks = setup;
        let mut scratch = Vec::new();
        let refs: Vec<_> = self.db.refs().collect();
        for cref in refs {
            if self.db.is_deleted(cref) || self.db.is_learnt(cref) {
                continue;
            }
            scratch.clear();
            scratch.extend(self.db.lits(cref).iter().copied().filter(|l| self.vals[l.code()] >= 0));
            if scratch.len() != self.db.len(cref) {
                self.subsume_replace(cref, &scratch);
                // Shortening by root units is a reduction too: it earns the full allowance.
                budget = productive_budget;
                if !self.ok {
                    break;
                }
            }
        }
        let mut occurs = Occurrences::new(self.vals.len());
        if self.ok {
            for cref in self.db.refs() {
                if !self.db.is_deleted(cref) && !self.db.is_learnt(cref) {
                    occurs.insert(cref, self.db.lits(cref));
                }
            }
        }
        let initial_count = occurs.crefs.len();
        let start_cursor = occurs.start_sweep(self.subsume_cursor);
        let mut initial_popped = 0usize;
        let mut next_candidate = 0;
        let mut replacement_literals = 0usize;
        let mut marks = vec![0u32; self.vals.len()];
        let mut source = Vec::new();
        'candidates: while self.ok && ticks < budget && !interrupted(ticks) {
            let Some(&id) = occurs.queue.get(next_candidate) else { break };
            next_candidate += 1;
            ticks = ticks.saturating_add(1);
            if (id as usize) < initial_count {
                initial_popped += 1;
            }
            let cref = occurs.crefs[id as usize];
            if self.db.is_deleted(cref) {
                continue;
            }
            source.clear();
            source.extend_from_slice(self.db.lits(cref));
            ticks = ticks.saturating_add(2 * source.len() as u64);
            let stamp = id + 1;
            for lit in &source {
                marks[lit.code()] = stamp;
            }
            let sig = occurs.signatures[id as usize];
            // Every subsumed target occurs in the least frequent source literal.
            let Some(&least) = source.iter().min_by_key(|l| occurs.lists[l.code()].len()) else { continue };
            let mut index = 0;
            while index < occurs.lists[least.code()].len() && ticks < budget {
                let target_id = occurs.lists[least.code()][index] as usize;
                index += 1;
                ticks += 1;
                if interrupted(ticks) {
                    break 'candidates;
                }
                // Most candidates fail the cached signature. Check it before
                // touching their clause headers or the rest of their metadata.
                if sig & !occurs.signatures[target_id] != 0 {
                    continue;
                }
                let target = occurs.crefs[target_id];
                if target == cref || occurs.sizes[target_id] < source.len() as u32 || self.db.is_deleted(target) {
                    continue;
                }
                let target_lits = self.db.lits(target);
                ticks = ticks.saturating_add(target_lits.len() as u64);
                let matched = target_lits.iter().filter(|l| marks[l.code()] == stamp).count();
                if matched == source.len() {
                    self.delete_clause(target);
                    self.stats.subsumed += 1;
                    budget = productive_budget;
                }
            }
            // Resolve each pivot against targets containing its complement.
            // A single scan counts the marked source literals in the target.
            for &pivot in &source {
                let required_sig = sig & !(1u64 << (pivot.code() % 64));
                let mut index = 0;
                while index < occurs.lists[(!pivot).code()].len() && ticks < budget && self.ok {
                    let target_id = occurs.lists[(!pivot).code()][index] as usize;
                    index += 1;
                    ticks += 1;
                    if interrupted(ticks) {
                        break 'candidates;
                    }
                    if required_sig & !occurs.signatures[target_id] != 0 {
                        continue;
                    }
                    let target = occurs.crefs[target_id];
                    if target == cref || occurs.sizes[target_id] < source.len() as u32 || self.db.is_deleted(target) {
                        continue;
                    }
                    let target_lits = self.db.lits(target);
                    ticks = ticks.saturating_add(target_lits.len() as u64);
                    let matched = target_lits.iter().filter(|l| marks[l.code()] == stamp).count();
                    if matched + 1 == source.len() {
                        scratch.clear();
                        scratch.extend(target_lits.iter().copied().filter(|&l| l != !pivot));
                        ticks = ticks.saturating_add(4 * target_lits.len() as u64);
                        budget = productive_budget;
                        if let Some(new) = self.subsume_replace(target, &scratch) {
                            let id = occurs.insert(new, self.db.lits(new));
                            occurs.queue.push(id);
                            replacement_literals = replacement_literals.saturating_add(scratch.len());
                            // Old occurrence entries persist until this round ends;
                            // cap replacement storage at one initial database's literals.
                            if replacement_literals >= initial_literals {
                                break 'candidates;
                            }
                        }
                    }
                }
            }
        }
        if initial_count > 0 {
            self.subsume_cursor = (start_cursor + initial_popped) % initial_count;
        }
        self.stats.subsume_ticks = self.stats.subsume_ticks.saturating_add(ticks);
        self.remove_deleted_watches();
        self.maybe_collect_garbage();
        if self.ok && self.propagate().is_some() {
            self.mark_unsat();
        }
        if self.ok {
            self.simplify();
        }
        self.subsume_trail_len = self.trail.len();
        self.stats.subsume_seconds += start.elapsed().as_secs_f64();
    }
}

#[cfg(test)]
mod tests {
    use super::signature;

    #[test]
    fn sweep_orders_replacements_after_rotated_initial_candidates() {
        use super::{ClauseRef, Occurrences};

        let mut occurrences = Occurrences::new(6);
        let a = Lit::from_code(0);
        let b = Lit::from_code(2);
        let c = Lit::from_code(4);
        occurrences.insert(ClauseRef::NONE, &[a, b, c]);
        occurrences.insert(ClauseRef::NONE, &[a, b]);
        occurrences.insert(ClauseRef::NONE, &[b, c]);
        assert_eq!(occurrences.start_sweep(1), 1);
        let first = occurrences.insert(ClauseRef::NONE, &[a, c]);
        occurrences.queue.push(first);
        let second = occurrences.insert(ClauseRef::NONE, &[a, b]);
        occurrences.queue.push(second);
        assert_eq!(occurrences.queue, [2, 0, 1, 3, 4]);
    }

    #[test]
    fn unproductive_first_round_stops_at_two_setup_costs() {
        use super::Solver;
        use crate::Config;
        use sat_types::Var;

        let mut solver = Solver::new(Config::baseline());
        for a in 0..12 {
            for b in a + 1..12 {
                for c in b + 1..12 {
                    for d in c + 1..12 {
                        solver.add_clause(&[a, b, c, d].map(|v| Var::from_index(v).positive()));
                    }
                }
            }
        }
        let setup = (solver.db.arena_words() as u64) * 4
            + (solver.db.irredundant_literals() as u64) * 4
            + (solver.vals.len() as u64) * 2;
        solver.try_simplify_round();
        assert_eq!(solver.stats.subsumed + solver.stats.strengthened, 0);
        assert!(solver.stats.subsume_ticks >= 2 * setup);
        assert!(solver.stats.subsume_ticks <= 2 * setup + 16);
    }

    #[test]
    fn interrupted_round_stops_before_candidate_work() {
        use super::Solver;
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;

        let mut solver = Solver::default();
        solver.set_terminate_flag(Arc::new(AtomicBool::new(true)));
        solver.try_simplify_round();
        assert_eq!(solver.stats().subsume_ticks, 0);
        assert_eq!(solver.stats().subsume_rounds, 0);
    }

    #[test]
    fn capped_rounds_resume_later_candidates() {
        use super::Solver;
        use crate::Config;
        use sat_types::Var;

        let config = Config { subsume_min_effort: 100_000, subsume_effort_permille: 0, ..Config::baseline() };
        let mut solver = Solver::new(config);
        let a = Var::from_index(0).lit(true);
        for i in 1..=1000 {
            let lit = Var::from_index(i).lit(true);
            solver.add_clause(&[if i % 2 == 0 { a } else { !a }, lit]);
        }
        let b = Var::from_index(1001).lit(true);
        let c = Var::from_index(1002).lit(true);
        solver.add_clause(&[b, c]);
        solver.add_clause(&[b, c]);
        // Avoid the larger one-time startup allowance so every sweep is capped.
        solver.stats.subsume_skipped = 1;
        for _ in 0..50 {
            solver.try_simplify_round();
            if solver.stats().subsumed > 0 {
                break;
            }
        }
        assert!(solver.stats().subsume_rounds > 1);
        assert!(solver.stats().subsumed > 0);
    }

    #[test]
    fn subsumption_and_resolution_derive_root_unit() {
        use super::Solver;
        use sat_types::{Status, Var};

        let mut solver = Solver::new(crate::Config::baseline());
        let a = Var::from_index(0).lit(true);
        let b = Var::from_index(1).lit(true);
        let c = Var::from_index(2).lit(true);
        solver.add_clause(&[a, b]);
        solver.add_clause(&[a, b, c]);
        solver.add_clause(&[!a, b]);
        assert_eq!(solver.solve(), Status::Sat);
        assert!(solver.stats().subsumed > 0);
        assert!(solver.stats().strengthened > 0);
        assert!(solver.stats().subsume_units > 0);
        assert_eq!(solver.model_value(b), Some(true));
    }

    #[test]
    fn opposing_strengthened_units_derive_empty() {
        use super::Solver;
        use sat_types::{Status, Var};

        let mut solver = Solver::default();
        let a = Var::from_index(0).lit(true);
        let b = Var::from_index(1).lit(true);
        for clause in [[a, b], [!a, b], [a, !b], [!a, !b]] {
            assert!(solver.add_clause(&clause));
        }
        assert_eq!(solver.solve(), Status::Unsat);
        assert!(solver.stats().strengthened > 0);
    }
    use sat_types::Lit;

    #[test]
    fn signatures_preserve_subset_bits() {
        let a = [Lit::from_code(0), Lit::from_code(65)];
        let b = [a[0], a[1], Lit::from_code(7)];
        assert_eq!(signature(&a) & !signature(&b), 0);
        assert_eq!(signature(&[Lit::from_code(1)]), signature(&[Lit::from_code(65)]));
    }
}
