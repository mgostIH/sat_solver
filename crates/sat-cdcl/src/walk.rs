//! Break-only ProbSAT (Balint & Schöning 2012) used solely as a source of phase hints.
//!
//! The solver feeds in its irredundant clauses; the walker simplifies them against
//! the root-level assignment, walks from the saved phases and writes back the best
//! assignment it saw. The result is a hint for branching, never a solver verdict.

use sat_types::Lit;

/// Flips between polls of the caller's stop condition (deadline, termination flag).
const STOP_POLL_INTERVAL: u64 = 1024;

/// Summary of one walk.
#[derive(Clone, Debug)]
pub(crate) struct WalkOutcome {
    /// Unsatisfied clauses under the initial assignment.
    pub initial_unsat: usize,
    /// Unsatisfied clauses under the best (returned) assignment.
    pub best_unsat: usize,
    pub flips: u64,
    /// Work spent, including setup; compared against the budget.
    pub ticks: u64,
}

/// ProbSAT state over a flat clause list. Literal and clause indices are `u32`.
pub(crate) struct Walker<'a> {
    /// Root-level values per literal code (`1` true, `-1` false, `0` unassigned).
    fixed: &'a [i8],
    num_vars: usize,
    /// Clause `i` is `lits[starts[i]..starts[i + 1]]`; root-false literals removed.
    lits: Vec<Lit>,
    starts: Vec<u32>,
    /// Clauses falsified by the root assignment alone; no flip can satisfy them.
    unavoidable: usize,
}

impl<'a> Walker<'a> {
    /// `fixed` holds root-level literal values, indexed by `Lit::code`.
    pub fn new(num_vars: u32, fixed: &'a [i8]) -> Walker<'a> {
        let num_vars = num_vars as usize;
        debug_assert_eq!(fixed.len(), 2 * num_vars);
        Walker { fixed, num_vars, lits: Vec::new(), starts: vec![0], unavoidable: 0 }
    }

    /// Adds a clause without duplicate literals or complementary pairs (the solver's invariant).
    /// Root-satisfied clauses are skipped and root-false literals dropped.
    pub fn add_clause(&mut self, clause: &[Lit]) {
        if clause.iter().any(|&lit| self.fixed[lit.code()] > 0) {
            return;
        }
        let start = self.lits.len();
        self.lits.extend(clause.iter().copied().filter(|&lit| self.fixed[lit.code()] == 0));
        if self.lits.len() == start {
            self.unavoidable += 1;
            return;
        }
        self.starts.push(self.lits.len() as u32);
    }

    /// Walks from `phases` (root-fixed variables are taken from the root assignment)
    /// for about `budget` ticks and overwrites `phases` with the best assignment found.
    /// `stop` is polled every `STOP_POLL_INTERVAL` flips; when it returns true the walk
    /// ends early, still returning its best assignment so far.
    pub fn run(self, phases: &mut [bool], seed: u64, budget: u64, stop: &mut dyn FnMut() -> bool) -> WalkOutcome {
        debug_assert_eq!(phases.len(), self.num_vars);
        for (v, phase) in phases.iter_mut().enumerate() {
            match self.fixed[2 * v] {
                1 => *phase = true,
                -1 => *phase = false,
                _ => {}
            }
        }
        let mut search = Search::new(&self, phases, seed);
        let initial_unsat = self.unavoidable + search.unsat.len();
        let mut best_unsat = initial_unsat;
        while search.ticks < budget && !search.unsat.is_empty() {
            if search.flips.is_multiple_of(STOP_POLL_INTERVAL) && stop() {
                break;
            }
            search.step(&self);
            let unsat = self.unavoidable + search.unsat.len();
            if unsat < best_unsat {
                best_unsat = unsat;
                search.save_best();
            }
        }
        phases.copy_from_slice(&search.best);
        WalkOutcome { initial_unsat, best_unsat, flips: search.flips, ticks: search.ticks }
    }

    fn num_clauses(&self) -> usize {
        self.starts.len() - 1
    }

    fn clause(&self, index: u32) -> &[Lit] {
        let index = index as usize;
        &self.lits[self.starts[index] as usize..self.starts[index + 1] as usize]
    }
}

/// Mutable walk state, kept separate from the immutable clause storage.
struct Search {
    /// Current assignment per variable.
    values: Vec<bool>,
    /// Assignment at the last improvement. Flipping every variable listed in
    /// `pending` (with repetition) turns it into `values`.
    best: Vec<bool>,
    /// Variables flipped since the last improvement, compacted to the set of
    /// differences whenever it outgrows the variable count.
    pending: Vec<u32>,
    /// Occurrence lists in CSR form: clauses containing literal `l` are
    /// `occurrences[occ_starts[l]..occ_starts[l + 1]]`.
    occ_starts: Vec<u32>,
    occurrences: Vec<u32>,
    true_counts: Vec<u32>,
    unsat: Vec<u32>,
    /// Position of each clause in `unsat`, or `u32::MAX`.
    unsat_pos: Vec<u32>,
    /// ProbSAT weights `cb^-break`, indexed by break count.
    weights: Vec<f64>,
    /// Break counts of the literals of the clause being repaired.
    candidate_breaks: Vec<u32>,
    rng: u64,
    flips: u64,
    ticks: u64,
}

impl Search {
    fn new(walker: &Walker, phases: &[bool], seed: u64) -> Search {
        let num_lits = 2 * walker.num_vars;
        let num_clauses = walker.num_clauses();

        let mut occ_starts = vec![0u32; num_lits + 1];
        for &lit in &walker.lits {
            occ_starts[lit.code() + 1] += 1;
        }
        for i in 0..num_lits {
            occ_starts[i + 1] += occ_starts[i];
        }
        let mut fill = occ_starts.clone();
        let mut occurrences = vec![0u32; walker.lits.len()];
        let mut true_counts = vec![0u32; num_clauses];
        let mut unsat = Vec::new();
        let mut unsat_pos = vec![u32::MAX; num_clauses];
        for index in 0..num_clauses as u32 {
            for &lit in walker.clause(index) {
                occurrences[fill[lit.code()] as usize] = index;
                fill[lit.code()] += 1;
                if phases[lit.var().index()] == lit.is_positive() {
                    true_counts[index as usize] += 1;
                }
            }
            if true_counts[index as usize] == 0 {
                unsat_pos[index as usize] = unsat.len() as u32;
                unsat.push(index);
            }
        }

        let average_len = if num_clauses == 0 { 3.0 } else { walker.lits.len() as f64 / num_clauses as f64 };
        let cb = break_base(average_len);
        let max_break = (0..num_lits).map(|l| occ_starts[l + 1] - occ_starts[l]).max().unwrap_or(0);
        let mut weights = Vec::with_capacity(max_break as usize + 1);
        let mut weight = 1.0;
        for _ in 0..=max_break {
            weights.push(weight);
            weight /= cb;
        }

        Search {
            values: phases.to_vec(),
            best: phases.to_vec(),
            pending: Vec::new(),
            occ_starts,
            occurrences,
            true_counts,
            unsat,
            unsat_pos,
            weights,
            candidate_breaks: Vec::new(),
            rng: seed,
            flips: 0,
            // Setup touches every literal about twice; charge it so that huge
            // formulas cannot exceed the budget before the first flip.
            ticks: 2 * walker.lits.len() as u64,
        }
    }

    fn occurrences(&self, lit: Lit) -> std::ops::Range<usize> {
        self.occ_starts[lit.code()] as usize..self.occ_starts[lit.code() + 1] as usize
    }

    /// One ProbSAT step: pick a random unsatisfied clause and flip one of its
    /// literals with probability proportional to `cb^-break`.
    fn step(&mut self, walker: &Walker) {
        let pick = self.random() % self.unsat.len() as u64;
        let clause = walker.clause(self.unsat[pick as usize]);
        self.candidate_breaks.clear();
        for &lit in clause {
            // `lit` is false, so `!lit` is true: flipping breaks the clauses where
            // `!lit` is the only true literal.
            let mut breaks = 0;
            for i in self.occurrences(!lit) {
                breaks += u32::from(self.true_counts[self.occurrences[i] as usize] == 1);
            }
            self.ticks += 1 + self.occurrences(!lit).len() as u64;
            self.candidate_breaks.push(breaks);
        }
        // Weights relative to the smallest break count: `cb^-break` itself underflows
        // to zero for large counts, which would make the choice deterministic.
        let min_breaks = *self.candidate_breaks.iter().min().expect("unsatisfied clauses are non-empty");
        let mut sum = 0.0;
        for &breaks in &self.candidate_breaks {
            sum += self.weights[(breaks - min_breaks) as usize];
        }
        let mut draw = self.random_unit() * sum;
        let mut chosen = clause[clause.len() - 1];
        for (&lit, &breaks) in clause.iter().zip(&self.candidate_breaks) {
            let weight = self.weights[(breaks - min_breaks) as usize];
            if draw < weight {
                chosen = lit;
                break;
            }
            draw -= weight;
        }
        self.flip(chosen);
    }

    /// Makes `lit` true.
    fn flip(&mut self, lit: Lit) {
        let v = lit.var().index();
        debug_assert_ne!(self.values[v], lit.is_positive());
        self.values[v] = lit.is_positive();
        self.flips += 1;
        self.pending.push(v as u32);

        for i in self.occurrences(lit) {
            let clause = self.occurrences[i];
            if self.true_counts[clause as usize] == 0 {
                self.remove_unsat(clause);
            }
            self.true_counts[clause as usize] += 1;
        }
        for i in self.occurrences(!lit) {
            let clause = self.occurrences[i];
            self.true_counts[clause as usize] -= 1;
            if self.true_counts[clause as usize] == 0 {
                self.unsat_pos[clause as usize] = self.unsat.len() as u32;
                self.unsat.push(clause);
            }
        }
        self.ticks += (self.occurrences(lit).len() + self.occurrences(!lit).len()) as u64;

        // Keep `pending` within O(variables): rebuild it as the set of differences.
        if self.pending.len() > self.values.len().max(1024) {
            self.pending.clear();
            for (v, (&value, &best)) in self.values.iter().zip(&self.best).enumerate() {
                if value != best {
                    self.pending.push(v as u32);
                }
            }
            self.ticks += self.values.len() as u64;
        }
    }

    fn remove_unsat(&mut self, clause: u32) {
        let pos = self.unsat_pos[clause as usize];
        let last = self.unsat.pop().expect("clause is in the unsat list");
        if last != clause {
            self.unsat[pos as usize] = last;
            self.unsat_pos[last as usize] = pos;
        }
        self.unsat_pos[clause as usize] = u32::MAX;
    }

    /// Marks the current assignment as the best. Amortised O(1) per flip: each
    /// pending flip is applied to `best` at most once.
    fn save_best(&mut self) {
        for &v in &self.pending {
            self.best[v as usize] = !self.best[v as usize];
        }
        self.pending.clear();
        debug_assert!(self.best == self.values);
    }

    fn random(&mut self) -> u64 {
        // SplitMix64.
        self.rng = self.rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    fn random_unit(&mut self) -> f64 {
        (self.random() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// ProbSAT's break base `cb` by average clause length: Kissat's table for lengths
/// 3..=7, linearly interpolated and clamped outside it.
fn break_base(average_len: f64) -> f64 {
    const BASES: [f64; 5] = [2.5, 2.85, 3.7, 5.1, 7.4];
    let offset = average_len.clamp(3.0, 7.0) - 3.0;
    let lower = (offset as usize).min(BASES.len() - 2);
    BASES[lower] + (BASES[lower + 1] - BASES[lower]) * (offset - lower as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sat_types::Var;

    fn clause(dimacs: &[i32]) -> Vec<Lit> {
        dimacs.iter().map(|&lit| Lit::from_dimacs(lit).unwrap()).collect()
    }

    fn satisfies(clauses: &[Vec<Lit>], phases: &[bool]) -> bool {
        clauses.iter().all(|c| c.iter().any(|lit| phases[lit.var().index()] == lit.is_positive()))
    }

    /// Random 3-SAT with a planted solution, from a fixed-seed generator.
    fn planted(num_vars: u32, num_clauses: usize, seed: u64) -> (Vec<Vec<Lit>>, Vec<bool>) {
        let mut rng = seed;
        let mut next = move || {
            rng = rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let z = (rng ^ (rng >> 31)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z ^ (z >> 29)
        };
        let solution: Vec<bool> = (0..num_vars).map(|_| next() & 1 == 1).collect();
        let mut clauses = Vec::new();
        while clauses.len() < num_clauses {
            let lits: Vec<Lit> =
                (0..3).map(|_| Var::from_index((next() % u64::from(num_vars)) as u32).lit(next() & 1 == 1)).collect();
            let distinct =
                lits[0].var() != lits[1].var() && lits[0].var() != lits[2].var() && lits[1].var() != lits[2].var();
            if distinct && lits.iter().any(|lit| solution[lit.var().index()] == lit.is_positive()) {
                clauses.push(lits);
            }
        }
        (clauses, solution)
    }

    fn run(clauses: &[Vec<Lit>], fixed: &[i8], phases: &mut [bool], seed: u64, budget: u64) -> WalkOutcome {
        let mut walker = Walker::new(phases.len() as u32, fixed);
        for c in clauses {
            walker.add_clause(c);
        }
        walker.run(phases, seed, budget, &mut || false)
    }

    #[test]
    fn solves_planted_3sat() {
        let (clauses, _) = planted(200, 800, 5);
        let mut phases = vec![false; 200];
        let outcome = run(&clauses, &[0; 400], &mut phases, 17, 10_000_000);
        assert_eq!(outcome.best_unsat, 0);
        assert!(satisfies(&clauses, &phases));
        assert!(outcome.initial_unsat > 0 && outcome.flips > 0);
    }

    #[test]
    fn returns_the_best_assignment_not_the_last() {
        // A budget too small to solve: the returned phases must have exactly the
        // reported best number of unsatisfied clauses.
        let (clauses, _) = planted(300, 1260, 9);
        for budget in [20_000, 50_000, 100_000] {
            let mut phases = vec![true; 300];
            let outcome = run(&clauses, &[0; 600], &mut phases, 3, budget);
            let unsat =
                clauses.iter().filter(|c| !c.iter().any(|l| phases[l.var().index()] == l.is_positive())).count();
            assert_eq!(unsat, outcome.best_unsat, "budget {budget}");
            assert!(outcome.best_unsat <= outcome.initial_unsat);
        }
    }

    #[test]
    fn respects_root_assignment() {
        // x1 is fixed true at the root: (-1) is unavoidable, (1 2) is dropped,
        // and (-1 2) reduces to (2).
        let clauses = vec![clause(&[-1]), clause(&[1, 2]), clause(&[-1, 2])];
        let mut fixed = vec![0i8; 4];
        let x1 = Lit::from_dimacs(1).unwrap();
        fixed[x1.code()] = 1;
        fixed[(!x1).code()] = -1;
        let mut phases = vec![false, false];
        let outcome = run(&clauses, &fixed, &mut phases, 0, 1000);
        assert_eq!(phases, vec![true, true]);
        assert_eq!(outcome.best_unsat, 1);
    }

    #[test]
    fn deterministic_and_zero_budget_is_a_no_op() {
        let (clauses, _) = planted(50, 210, 1);
        let walk = |seed, budget| {
            let mut phases = vec![false; 50];
            let outcome = run(&clauses, &[0; 100], &mut phases, seed, budget);
            (phases, outcome.flips, outcome.ticks)
        };
        assert_eq!(walk(4, 5000), walk(4, 5000));
        let (phases, flips, _) = walk(4, 0);
        assert_eq!((phases, flips), (vec![false; 50], 0));
    }

    #[test]
    fn huge_break_counts_still_prefer_the_smaller() {
        // From all-false phases only (x1 | x2) is unsatisfied. Flipping x1 breaks
        // 1000 clauses (-x1 | z), flipping x2 breaks 2000 clauses (-x2 | w). Both
        // raw weights cb^-break underflow to zero; ProbSAT must still pick x1.
        let mut clauses = vec![clause(&[1, 2])];
        for z in 3..1003 {
            clauses.push(clause(&[-1, z]));
        }
        for w in 1003..3003 {
            clauses.push(clause(&[-2, w]));
        }
        let fixed = [0i8; 6004];
        let mut walker = Walker::new(3002, &fixed);
        for c in &clauses {
            walker.add_clause(c);
        }
        for seed in 0..20 {
            let mut search = Search::new(&walker, &[false; 3002], seed);
            search.step(&walker);
            assert_eq!((search.values[0], search.values[1]), (true, false), "seed {seed}");
        }
    }

    #[test]
    fn stop_ends_the_walk_early() {
        // (x1) and (-x1) keep one clause unsatisfied forever, so only `stop` ends the walk.
        let (mut clauses, _) = planted(300, 1260, 9);
        clauses.push(clause(&[1]));
        clauses.push(clause(&[-1]));
        let mut walker = Walker::new(300, &[0; 600]);
        for c in &clauses {
            walker.add_clause(c);
        }
        let mut phases = vec![true; 300];
        let mut polls = 0;
        let outcome = walker.run(&mut phases, 3, u64::MAX, &mut || {
            polls += 1;
            polls > 2
        });
        assert_eq!(polls, 3);
        assert_eq!(outcome.flips, 2 * STOP_POLL_INTERVAL);
    }
}
