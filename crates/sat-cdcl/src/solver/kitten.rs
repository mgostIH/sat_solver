use super::Lit;
use sat_types::Status;

/// Small incremental CDCL solver. Assumptions are decisions, never clauses.
pub(super) struct Kitten {
    clauses: Vec<Vec<Lit>>,
    watches: Vec<Vec<usize>>,
    vals: Vec<i8>,
    levels: Vec<usize>,
    reasons: Vec<Option<usize>>,
    // Intrusive list of unassigned variables: picking a decision is O(1).
    next: Vec<usize>,
    prev: Vec<usize>,
    unassigned: usize,
    trail: Vec<Lit>,
    limits: Vec<usize>,
    head: usize,
    /// Decision phase per variable; see `randomize_phases`.
    phases: Vec<bool>,
    pub ticks: u64,
    pub lemmas: Vec<Vec<Lit>>,
    inconsistent: bool,
}

impl Kitten {
    pub fn new(vars: usize, clauses: &[Vec<Lit>]) -> Self {
        let mut s = Self {
            clauses: Vec::new(),
            watches: vec![Vec::new(); 2 * vars],
            vals: vec![0; 2 * vars],
            levels: vec![0; vars],
            reasons: vec![None; vars],
            next: (0..vars).map(|v| if v + 1 < vars { v + 1 } else { usize::MAX }).collect(),
            prev: (0..vars).map(|v| if v == 0 { usize::MAX } else { v - 1 }).collect(),
            unassigned: if vars == 0 { usize::MAX } else { 0 },
            trail: Vec::new(),
            limits: Vec::new(),
            head: 0,
            phases: vec![true; vars],
            ticks: vars as u64,
            lemmas: Vec::new(),
            inconsistent: false,
        };
        for clause in clauses {
            s.ticks = s.ticks.saturating_add(clause.len() as u64 + 1);
            let id = s.clauses.len();
            s.clauses.push(clause.clone());
            match clause.len() {
                0 => s.inconsistent = true,
                1 => {
                    if !s.assign(clause[0], Some(id)) {
                        s.inconsistent = true;
                    }
                }
                _ => {
                    s.watches[clause[0].code()].push(id);
                    s.watches[clause[1].code()].push(id);
                }
            }
        }
        s
    }

    fn assign(&mut self, lit: Lit, reason: Option<usize>) -> bool {
        match self.vals[lit.code()] {
            1 => true,
            -1 => false,
            _ => {
                let v = lit.var().index();
                let prev = self.prev[v];
                let next = self.next[v];
                if prev == usize::MAX {
                    self.unassigned = next;
                } else {
                    self.next[prev] = next;
                }
                if next != usize::MAX {
                    self.prev[next] = prev;
                }
                self.vals[lit.code()] = 1;
                self.vals[(!lit).code()] = -1;
                self.levels[lit.var().index()] = self.limits.len();
                self.reasons[lit.var().index()] = reason;
                self.trail.push(lit);
                true
            }
        }
    }

    fn backtrack(&mut self, level: usize) {
        if self.limits.len() <= level {
            return;
        }
        let end = self.limits[level];
        for lit in self.trail.drain(end..) {
            self.vals[lit.code()] = 0;
            self.vals[(!lit).code()] = 0;
            self.reasons[lit.var().index()] = None;
            let v = lit.var().index();
            self.prev[v] = usize::MAX;
            self.next[v] = self.unassigned;
            if self.unassigned != usize::MAX {
                self.prev[self.unassigned] = v;
            }
            self.unassigned = v;
        }
        self.head = self.head.min(end);
        self.limits.truncate(level);
    }

    fn propagate(&mut self) -> Option<usize> {
        while self.head < self.trail.len() {
            let false_lit = !self.trail[self.head];
            self.head += 1;
            let mut pending = std::mem::take(&mut self.watches[false_lit.code()]);
            while let Some(id) = pending.pop() {
                self.ticks = self.ticks.saturating_add(1);
                let clause = &mut self.clauses[id];
                if clause[0] == false_lit {
                    clause.swap(0, 1);
                }
                let other = clause[0];
                if self.vals[other.code()] > 0 {
                    self.watches[false_lit.code()].push(id);
                    continue;
                }
                let mut replacement = None;
                for (i, lit) in clause.iter().enumerate().skip(2) {
                    self.ticks = self.ticks.saturating_add(1);
                    if self.vals[lit.code()] >= 0 {
                        replacement = Some(i);
                        break;
                    }
                }
                if let Some(i) = replacement {
                    clause.swap(1, i);
                    self.watches[clause[1].code()].push(id);
                } else {
                    self.watches[false_lit.code()].push(id);
                    if !self.assign(other, Some(id)) {
                        self.watches[false_lit.code()].extend(pending);
                        return Some(id);
                    }
                }
            }
        }
        None
    }

    fn learn(&mut self, conflict: usize) {
        let mut seen = vec![false; self.levels.len()];
        let mut learnt = Vec::new();
        let mut path = 0usize;
        let mut cursor = self.trail.len();
        let mut reason = conflict;
        let mut resolved = None;
        loop {
            for &lit in &self.clauses[reason] {
                self.ticks = self.ticks.saturating_add(1);
                let v = lit.var().index();
                if Some(v) == resolved || seen[v] || self.levels[v] == 0 {
                    continue;
                }
                seen[v] = true;
                if self.levels[v] == self.limits.len() {
                    path += 1;
                } else {
                    learnt.push(lit);
                }
            }
            let lit = loop {
                cursor -= 1;
                let lit = self.trail[cursor];
                if seen[lit.var().index()] {
                    break lit;
                }
            };
            let v = lit.var().index();
            seen[v] = false;
            path -= 1;
            if path == 0 {
                learnt.insert(0, !lit);
                break;
            }
            resolved = Some(v);
            reason = self.reasons[v].expect("non-UIP assignment has a reason");
        }
        let back = learnt.iter().skip(1).map(|lit| self.levels[lit.var().index()]).max().unwrap_or(0);
        if learnt.len() > 1 {
            let i = (1..learnt.len()).max_by_key(|&i| self.levels[learnt[i].var().index()]).unwrap();
            learnt.swap(1, i);
        }
        self.backtrack(back);
        let id = self.clauses.len();
        self.clauses.push(learnt.clone());
        self.lemmas.push(learnt.clone());
        if learnt.len() > 1 {
            self.watches[learnt[0].code()].push(id);
            self.watches[learnt[1].code()].push(id);
        }
        assert!(self.assign(learnt[0], Some(id)));
    }

    pub fn solve(
        &mut self,
        assumptions: &[Lit],
        ticks: u64,
        conflict_limit: u64,
        mut stopped: impl FnMut(u64) -> bool,
    ) -> Status {
        self.backtrack(0);
        let end = self.ticks.saturating_add(ticks);
        let mut conflicts = 0;
        if conflict_limit == 0 {
            return Status::Unknown;
        }
        loop {
            if self.ticks >= end || stopped(self.ticks) {
                return Status::Unknown;
            }
            if self.inconsistent {
                return Status::Unsat;
            }
            if let Some(conflict) = self.propagate() {
                if self.limits.is_empty() {
                    self.inconsistent = true;
                    return Status::Unsat;
                }
                if conflicts >= conflict_limit {
                    return Status::Unknown;
                }
                conflicts += 1;
                self.learn(conflict);
                continue;
            }
            if self.limits.len() < assumptions.len() {
                let lit = assumptions[self.limits.len()];
                if self.vals[lit.code()] < 0 {
                    return Status::Unsat;
                }
                if conflicts >= conflict_limit {
                    return Status::Unknown;
                }
                self.limits.push(self.trail.len());
                self.assign(lit, None);
                continue;
            }
            if conflicts >= conflict_limit {
                return Status::Unknown;
            }
            if self.unassigned != usize::MAX {
                let v = self.unassigned;
                self.ticks = self.ticks.saturating_add(1);
                self.limits.push(self.trail.len());
                self.assign(Lit::from_code((2 * v + usize::from(!self.phases[v])) as u32), None);
            } else {
                return Status::Sat;
            }
        }
    }

    /// Draws new decision phases from `seed` (Kissat's `kitten_randomize_phases`). With fixed
    /// phases successive models of one environment are nearly identical and each refutes few
    /// candidates; independent models refute about half of the remaining ones.
    pub fn randomize_phases(&mut self, seed: u64) {
        let mut state = seed;
        let mut bits = 0;
        for (v, phase) in self.phases.iter_mut().enumerate() {
            if v % 64 == 0 {
                // SplitMix64.
                state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
                let mut z = state;
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                bits = z ^ (z >> 31);
            }
            *phase = bits & 1 != 0;
            bits >>= 1;
        }
        self.ticks = self.ticks.saturating_add(self.phases.len() as u64 / 64 + 1);
    }

    pub fn model(&self) -> Vec<bool> {
        (0..self.levels.len()).map(|v| self.vals[2 * v] > 0).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_incremental_assumptions_match_enumeration() {
        let mut rng = 123456789u64;
        for _ in 0..500 {
            let vars = 5;
            let mut clauses = Vec::new();
            for _ in 0..15 {
                let mut clause = Vec::new();
                for v in 0..vars {
                    rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                    if rng >> 62 == 0 {
                        clause.push(Lit::from_code((2 * v + ((rng >> 61) & 1) as usize) as u32));
                    }
                }
                if !clause.is_empty() {
                    clauses.push(clause);
                }
            }
            let mut kitten = Kitten::new(vars, &clauses);
            for code in 0..(2 * vars + 1) {
                for second in 0..(2 * vars + 1) {
                    let assumptions: Vec<_> = [code, second]
                        .into_iter()
                        .filter(|&c| c < 2 * vars)
                        .map(|c| Lit::from_code(c as u32))
                        .collect();
                    let valid = |mask: usize, lit: Lit| ((mask >> lit.var().index()) & 1 != 0) != lit.is_negative();
                    let expected = (0..1 << vars).any(|mask| {
                        assumptions.iter().all(|&l| valid(mask, l))
                            && clauses.iter().all(|c| c.iter().any(|&l| valid(mask, l)))
                    });
                    // Redrawn phases must change neither the answer nor the validity of models.
                    if (code + second) % 2 == 1 {
                        kitten.randomize_phases(rng ^ (code * 31 + second) as u64);
                    }
                    let result = kitten.solve(&assumptions, 1_000_000, 1_000_000, |_| false);
                    assert_eq!(result == Status::Sat, expected, "clauses={clauses:?}, assumption={assumptions:?}");
                    if result == Status::Sat {
                        let model = kitten.model();
                        assert!(clauses.iter().all(|c| c.iter().any(|l| model[l.var().index()] != l.is_negative())));
                    }
                }
            }
        }
    }

    #[test]
    fn redrawn_phases_give_different_models() {
        // Six unconstrained variables: with fixed phases every model is all-true; redrawn
        // phases must reach other models, which is what lets one model refute many candidates.
        let mut kitten = Kitten::new(6, &[]);
        assert_eq!(kitten.solve(&[], 1000, 1000, |_| false), Status::Sat);
        assert_eq!(kitten.model(), vec![true; 6]);
        let mut distinct = std::collections::HashSet::new();
        for seed in 0..16 {
            kitten.randomize_phases(seed);
            assert_eq!(kitten.solve(&[], 1000, 1000, |_| false), Status::Sat);
            distinct.insert(kitten.model());
        }
        assert!(distinct.len() >= 8, "{distinct:?}");
    }
}
