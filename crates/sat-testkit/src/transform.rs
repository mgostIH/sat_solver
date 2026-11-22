//! Satisfiability-preserving rewrites for metamorphic testing.

use crate::rng::Rng;
use sat_types::{Cnf, Lit, Var};

/// A variable renaming with polarity flips: original literal `l` becomes `map(l)`.
pub struct Renaming {
    target: Vec<Lit>,
}

impl Renaming {
    /// Uniformly random permutation of `num_vars` variables with random flips.
    pub fn random(rng: &mut Rng, num_vars: u32) -> Renaming {
        let mut perm: Vec<u32> = (0..num_vars).collect();
        rng.shuffle(&mut perm);
        Renaming { target: perm.into_iter().map(|v| Var::from_index(v).lit(rng.bool())).collect() }
    }

    pub fn map(&self, lit: Lit) -> Lit {
        let t = self.target[lit.var().index()];
        if lit.is_negative() { !t } else { t }
    }
}

/// Renames variables, flips polarities, and shuffles clause and literal order.
/// The result is satisfiable iff `cnf` is.
pub fn scramble(rng: &mut Rng, cnf: &Cnf) -> (Cnf, Renaming) {
    let renaming = Renaming::random(rng, cnf.num_vars());
    let mut clauses: Vec<Vec<Lit>> = cnf.clauses().map(|c| c.iter().map(|&l| renaming.map(l)).collect()).collect();
    for clause in &mut clauses {
        rng.shuffle(clause);
    }
    rng.shuffle(&mut clauses);
    let mut out = Cnf::with_vars(cnf.num_vars());
    for clause in &clauses {
        out.add_clause(clause);
    }
    (out, renaming)
}
