use crate::lit::{Lit, Var};

/// A CNF formula with flat clause storage.
///
/// Clauses are stored exactly as given (no normalisation), so the formula can
/// serve as the independent reference against which models are checked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cnf {
    num_vars: u32,
    lits: Vec<Lit>,
    /// `ends[i]` is the exclusive end of clause `i` in `lits`.
    ends: Vec<usize>,
}

impl Cnf {
    pub fn new() -> Cnf {
        Cnf::default()
    }

    /// An empty formula over `num_vars` variables.
    pub fn with_vars(num_vars: u32) -> Cnf {
        Cnf { num_vars, ..Cnf::default() }
    }

    /// Number of variables: the declared count, grown to cover every literal added.
    pub fn num_vars(&self) -> u32 {
        self.num_vars
    }

    /// Raises the variable count; never lowers it below a variable in use.
    pub fn ensure_vars(&mut self, num_vars: u32) {
        self.num_vars = self.num_vars.max(num_vars);
    }

    pub fn num_clauses(&self) -> usize {
        self.ends.len()
    }

    pub fn num_lits(&self) -> usize {
        self.lits.len()
    }

    pub fn add_clause(&mut self, clause: &[Lit]) {
        for &lit in clause {
            self.num_vars = self.num_vars.max(lit.var().index() as u32 + 1);
        }
        self.lits.extend_from_slice(clause);
        self.ends.push(self.lits.len());
    }

    /// Adds a clause given as nonzero DIMACS integers.
    ///
    /// # Panics
    /// On 0 or `i32::MIN`, which are not literals.
    pub fn add_dimacs_clause(&mut self, clause: &[i32]) {
        let lits: Vec<Lit> =
            clause.iter().map(|&n| Lit::from_dimacs(n).expect("DIMACS literal must be nonzero")).collect();
        self.add_clause(&lits);
    }

    pub fn clause(&self, index: usize) -> &[Lit] {
        let start = if index == 0 { 0 } else { self.ends[index - 1] };
        &self.lits[start..self.ends[index]]
    }

    pub fn clauses(&self) -> impl ExactSizeIterator<Item = &[Lit]> + '_ {
        (0..self.ends.len()).map(|i| self.clause(i))
    }

    pub fn vars(&self) -> impl Iterator<Item = Var> {
        (0..self.num_vars).map(Var::from_index)
    }
}
