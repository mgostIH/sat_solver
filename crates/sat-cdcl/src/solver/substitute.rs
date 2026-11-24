//! Equivalent literal substitution using the binary implication graph
//! (Van Gelder, 2005; Heule, Järvisalo and Biere, SAT 2011).

use super::{ClauseRef, Lit, Solver};
use std::sync::atomic::Ordering;
use std::time::Instant;

/// Iterative Tarjan SCC decomposition. Stack frames hold a vertex and its next edge.
pub(super) fn components(graph: &[Vec<usize>], interrupted: &mut impl FnMut() -> bool) -> Option<Vec<usize>> {
    let n = graph.len();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0; n];
    let mut component = vec![usize::MAX; n];
    let mut active = vec![false; n];
    let mut stack = Vec::new();
    let mut frames: Vec<(usize, usize)> = Vec::new();
    let mut clock = 0;
    let mut count = 0;
    for start in 0..n {
        if interrupted() {
            return None;
        }
        if index[start] != usize::MAX {
            continue;
        }
        index[start] = clock;
        low[start] = clock;
        clock += 1;
        active[start] = true;
        stack.push(start);
        frames.push((start, 0));
        while let Some((v, next)) = frames.last_mut() {
            if interrupted() {
                return None;
            }
            let v = *v;
            if *next < graph[v].len() {
                let w = graph[v][*next];
                *next += 1;
                if index[w] == usize::MAX {
                    index[w] = clock;
                    low[w] = clock;
                    clock += 1;
                    active[w] = true;
                    stack.push(w);
                    frames.push((w, 0));
                } else if active[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                frames.pop();
                if let Some(&(parent, _)) = frames.last() {
                    low[parent] = low[parent].min(low[v]);
                }
                if low[v] == index[v] {
                    loop {
                        if interrupted() {
                            return None;
                        }
                        let w = stack.pop().expect("active SCC vertex");
                        active[w] = false;
                        component[w] = count;
                        if w == v {
                            break;
                        }
                    }
                    count += 1;
                }
            }
        }
    }
    Some(component)
}

impl Solver {
    /// Rewrite one clause, adding its RUP replacement before deleting the old clause.
    /// The supplied mapping must be justified by proof-visible binary equivalences.
    pub(super) fn rewrite_substitution_clause(
        &mut self,
        cref: ClauseRef,
        map: impl Fn(Lit) -> Lit,
    ) -> Option<ClauseRef> {
        if self.db.is_deleted(cref) {
            return None;
        }
        let old = self.db.lits(cref);
        if !old.iter().any(|&lit| map(lit) != lit) {
            return Some(cref);
        }
        // A root reason can be deleted by an immediate sweeping rewrite.
        // Record the propagated fact before detaching its reason.
        for &lit in old {
            let v = lit.var().index();
            if self.level[v] == 0 && self.reason[v] == cref && self.vals[lit.code()] > 0 {
                if let Some(proof) = &mut self.proof {
                    proof.add(&[lit]);
                }
                self.reason[v] = ClauseRef::NONE;
            }
        }
        let mut clause: Vec<_> = old.iter().map(|&lit| map(lit)).collect();
        clause.sort_unstable();
        clause.dedup();
        if clause.windows(2).any(|pair| pair[0].var() == pair[1].var()) || clause.iter().any(|&lit| self.value(lit) > 0)
        {
            self.delete_clause(cref);
            return None;
        }
        clause.retain(|&lit| self.value(lit) == 0);
        if clause.is_empty() {
            self.mark_unsat();
            return None;
        }
        if let Some(proof) = &mut self.proof {
            proof.add(&clause);
        }
        let learnt = self.db.is_learnt(cref);
        let lbd = self.db.lbd(cref);
        let used = self.db.used(cref);
        self.delete_clause(cref);
        if clause.len() == 1 {
            self.assign(clause[0], ClauseRef::NONE);
            None
        } else {
            let replacement = self.db.alloc(&clause, learnt, lbd);
            if learnt && self.config.reduce_kissat_used {
                // Kissat rewrites surviving clauses in place and keeps their use counter.
                self.db.set_used(replacement, used);
            }
            self.attach(replacement);
            if learnt {
                self.learnts.push(replacement);
            }
            Some(replacement)
        }
    }

    /// Substitution is safe for future clauses: each recorded equivalence is
    /// implied by the current formula and adding clauses cannot invalidate it.
    /// Map all future clauses and assumptions and reconstruct the original model.
    pub(super) fn substitute(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        debug_assert_eq!(self.qhead, self.trail.len());
        if self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
            || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
            || self.callback_terminated()
            || self.work_limit_reached()
        {
            return;
        }
        let start = self.stats.ticks;
        self.stats.substitute_rounds += 1;
        self.simplify();
        let terminate = self.terminate.clone();
        let terminate_callback = self.terminate_callback.clone();
        let deadline = self.deadline;
        let remaining_work = self.work_limit.map(|limit| limit.saturating_sub(self.stats.work_ticks()));
        let local_ticks = std::cell::Cell::new(0u64);
        let poll_work = std::cell::Cell::new(0u64);
        let mut polls = 0u64;
        let mut interrupted = || {
            poll_work.set(poll_work.get().saturating_add(1));
            polls = polls.wrapping_add(1);
            if !polls.is_multiple_of(4096) {
                return false;
            }
            terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
                || terminate_callback.as_ref().is_some_and(|callback| callback())
                || remaining_work
                    .is_some_and(|remaining| local_ticks.get().saturating_add(poll_work.get()) >= remaining)
                || deadline.is_some_and(|limit| Instant::now() >= limit)
        };
        let n = self.vals.len();
        let mut graph = vec![Vec::new(); n];
        let mut ticks = n as u64;
        local_ticks.set(ticks);
        for cref in self.db.refs() {
            if interrupted() {
                self.stats.work_extra = self.stats.work_extra.saturating_add(poll_work.get());
                self.stats.ticks = self.stats.ticks.saturating_add(ticks);
                self.stats.substitute_ticks =
                    self.stats.substitute_ticks.saturating_add(self.stats.ticks.saturating_sub(start));
                return;
            }
            if self.db.is_deleted(cref) {
                continue;
            }
            ticks = ticks.saturating_add(self.db.len(cref) as u64);
            local_ticks.set(ticks);
            if self.db.len(cref) == 2 {
                let a = self.db.lit(cref, 0);
                let b = self.db.lit(cref, 1);
                if self.value(a) == 0 && self.value(b) == 0 {
                    graph[(!a).code()].push(b.code());
                    graph[(!b).code()].push(a.code());
                }
            }
        }
        self.stats.ticks = self.stats.ticks.saturating_add(ticks);
        let Some(component) = components(&graph, &mut interrupted) else {
            self.stats.work_extra = self.stats.work_extra.saturating_add(poll_work.get());
            self.stats.substitute_ticks =
                self.stats.substitute_ticks.saturating_add(self.stats.ticks.saturating_sub(start));
            return;
        };
        let mut minimum = vec![usize::MAX; n];
        for code in 0..n {
            minimum[component[code]] = minimum[component[code]].min(code);
        }
        for v in 0..n / 2 {
            if component[2 * v] == component[2 * v + 1] {
                let lit = Lit::from_code((2 * v) as u32);
                if let Some(proof) = &mut self.proof {
                    proof.add(&[lit]);
                }
                self.assign(lit, ClauseRef::NONE);
                if self.propagate().is_some() {
                    self.mark_unsat();
                }
                self.stats.work_extra = self.stats.work_extra.saturating_add(poll_work.get());
                self.stats.substitute_ticks =
                    self.stats.substitute_ticks.saturating_add(self.stats.ticks.saturating_sub(start));
                return;
            }
        }
        let map: Vec<Lit> = (0..n).map(|code| Lit::from_code(minimum[component[code]] as u32)).collect();
        let changed = (0..n / 2).any(|v| map[2 * v].var().index() != v);
        let mut anchors = Vec::new();
        if changed && self.proof.is_some() {
            let mut forward_seen = vec![false; n];
            let mut reverse_seen = vec![false; n];
            let mut queue = Vec::new();
            for v in 0..n / 2 {
                let root = 2 * v;
                if map[root].code() != root {
                    continue;
                }
                for reverse in [false, true] {
                    let seen = if reverse { &mut reverse_seen } else { &mut forward_seen };
                    seen[root] = true;
                    queue.clear();
                    queue.push(root);
                    let mut head = 0;
                    while head < queue.len() {
                        if interrupted() {
                            self.stats.work_extra = self.stats.work_extra.saturating_add(poll_work.get());
                            self.stats.substitute_ticks =
                                self.stats.substitute_ticks.saturating_add(self.stats.ticks.saturating_sub(start));
                            return;
                        }
                        let node = queue[head];
                        head += 1;
                        // Contraposition supplies reverse edges without a second graph.
                        let edges = if reverse { &graph[node ^ 1] } else { &graph[node] };
                        for &edge in edges {
                            if interrupted() {
                                self.stats.work_extra = self.stats.work_extra.saturating_add(poll_work.get());
                                self.stats.substitute_ticks =
                                    self.stats.substitute_ticks.saturating_add(self.stats.ticks.saturating_sub(start));
                                return;
                            }
                            let next = if reverse { edge ^ 1 } else { edge };
                            if component[next] != component[root] || seen[next] {
                                continue;
                            }
                            seen[next] = true;
                            queue.push(next);
                            let member = Lit::from_code(next as u32);
                            let representative = Lit::from_code(root as u32);
                            anchors.push(if reverse { [!member, representative] } else { [member, !representative] });
                        }
                    }
                }
            }
        }
        self.stats.work_extra = self.stats.work_extra.saturating_add(poll_work.get());
        if self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
            || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
            || self.work_limit_reached()
        {
            self.stats.substitute_ticks =
                self.stats.substitute_ticks.saturating_add(self.stats.ticks.saturating_sub(start));
            return;
        }
        // Once proof emission begins, complete the rewrite atomically. The tree
        // orders make each anchor RUP through an already-emitted parent shortcut.
        if let Some(proof) = &mut self.proof {
            for anchor in &anchors {
                proof.add(anchor);
            }
        }
        self.stats.substituted_vars += (0..n / 2).filter(|&v| map[2 * v].var().index() != v).count() as u64;
        if changed {
            let refs: Vec<_> = self.db.refs().collect();
            for cref in refs {
                self.rewrite_substitution_clause(cref, |lit| map[lit.code()]);
                if !self.ok {
                    break;
                }
            }
            for rep in &mut self.representatives {
                *rep = map[rep.code()];
            }
            for lit in &mut self.assumptions {
                *lit = map[lit.code()];
            }
            self.learnts.retain(|&cref| !self.db.is_deleted(cref));
            self.remove_deleted_watches();
            self.maybe_collect_garbage();
            if self.ok && self.propagate().is_some() {
                self.mark_unsat();
            }
        }
        self.stats.substitute_ticks =
            self.stats.substitute_ticks.saturating_add(self.stats.ticks.saturating_sub(start));
    }
}

#[cfg(test)]
mod tests {
    use super::components;

    #[test]
    fn scc_discovery_honours_cancellation() {
        let graph: Vec<_> = (0..100).map(|i| vec![(i + 1) % 100]).collect();
        let mut visits = 0;
        assert!(
            components(&graph, &mut || {
                visits += 1;
                visits == 50
            })
            .is_none()
        );
        let result = components(&graph, &mut || false).unwrap();
        assert!(result.iter().all(|&component| component == result[0]));
    }
}
