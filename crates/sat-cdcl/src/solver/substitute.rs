//! Equivalent literal substitution using the binary implication graph
//! (Van Gelder, 2005; Heule, Järvisalo and Biere, SAT 2011).

use super::{ClauseRef, Lit, Solver};
use std::sync::atomic::Ordering;
use std::time::Instant;

/// Iterative Tarjan SCC decomposition. Stack frames hold a vertex and its next edge.
fn components(graph: &[Vec<usize>]) -> Vec<usize> {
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
    component
}

impl Solver {
    /// Substitution is safe for future clauses: each recorded equivalence is
    /// implied by the current formula and adding clauses cannot invalidate it.
    /// Map all future clauses and assumptions and reconstruct the original model.
    pub(super) fn substitute(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        debug_assert_eq!(self.qhead, self.trail.len());
        if self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
            || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
        {
            return;
        }
        let start = self.stats.ticks;
        self.stats.substitute_rounds += 1;
        self.simplify();
        let n = self.vals.len();
        let mut graph = vec![Vec::new(); n];
        let mut ticks = n as u64;
        for cref in self.db.refs() {
            if self.db.is_deleted(cref) {
                continue;
            }
            ticks = ticks.saturating_add(self.db.len(cref) as u64);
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
        let component = components(&graph);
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
                self.stats.substitute_ticks =
                    self.stats.substitute_ticks.saturating_add(self.stats.ticks.saturating_sub(start));
                return;
            }
        }
        let map: Vec<Lit> = (0..n).map(|code| Lit::from_code(minimum[component[code]] as u32)).collect();
        let mut changed = false;
        // Keep proof-only equivalence anchors until the proof ends. Each is RUP
        // by the original implication paths, even after their clauses are deleted.
        for v in 0..n / 2 {
            let lit = Lit::from_code((2 * v) as u32);
            let rep = map[2 * v];
            if lit == rep {
                continue;
            }
            debug_assert_eq!(map[2 * v + 1], !rep);
            changed = true;
            self.stats.substituted_vars += 1;
            if let Some(proof) = &mut self.proof {
                proof.add(&[!lit, rep]);
                proof.add(&[lit, !rep]);
            }
        }
        if changed {
            let refs: Vec<_> = self.db.refs().collect();
            for cref in refs {
                if self.db.is_deleted(cref) {
                    continue;
                }
                let old = self.db.lits(cref);
                if !old.iter().any(|lit| map[lit.code()] != *lit) {
                    continue;
                }
                let mut clause: Vec<_> = old.iter().map(|lit| map[lit.code()]).collect();
                clause.sort_unstable();
                clause.dedup();
                if clause.windows(2).any(|pair| pair[0].var() == pair[1].var())
                    || clause.iter().any(|&lit| self.value(lit) > 0)
                {
                    self.delete_clause(cref);
                    continue;
                }
                clause.retain(|&lit| self.value(lit) == 0);
                if clause.is_empty() {
                    self.mark_unsat();
                    break;
                }
                if let Some(proof) = &mut self.proof {
                    proof.add(&clause);
                }
                let learnt = self.db.is_learnt(cref);
                let lbd = self.db.lbd(cref);
                self.delete_clause(cref);
                if clause.len() == 1 {
                    self.assign(clause[0], ClauseRef::NONE);
                } else {
                    let replacement = self.db.alloc(&clause, learnt, lbd);
                    self.attach(replacement);
                    if learnt {
                        self.learnts.push(replacement);
                    }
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
