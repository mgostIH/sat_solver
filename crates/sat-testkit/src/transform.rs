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

    /// Uniformly random permutation of `num_vars` variables that keeps every polarity.
    pub fn permutation(rng: &mut Rng, num_vars: u32) -> Renaming {
        let mut perm: Vec<u32> = (0..num_vars).collect();
        rng.shuffle(&mut perm);
        Renaming { target: perm.into_iter().map(|v| Var::from_index(v).lit(true)).collect() }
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
    let out = rename_and_shuffle(rng, cnf, &renaming);
    (out, renaming)
}

/// Renames variables and shuffles clause and literal order, keeping polarities.
///
/// For benchmark perturbation: solvers' phase defaults interact with the polarity
/// conventions of an encoding, so flipping polarities changes the benchmark, not
/// only the trajectory.
pub fn scramble_keeping_polarity(rng: &mut Rng, cnf: &Cnf) -> (Cnf, Renaming) {
    let renaming = Renaming::permutation(rng, cnf.num_vars());
    let out = rename_and_shuffle(rng, cnf, &renaming);
    (out, renaming)
}

fn rename_and_shuffle(rng: &mut Rng, cnf: &Cnf, renaming: &Renaming) -> Cnf {
    let mut clauses: Vec<Vec<Lit>> = cnf.clauses().map(|c| c.iter().map(|&l| renaming.map(l)).collect()).collect();
    for clause in &mut clauses {
        rng.shuffle(clause);
    }
    rng.shuffle(&mut clauses);
    let mut out = Cnf::with_vars(cnf.num_vars());
    for clause in &clauses {
        out.add_clause(clause);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate;
    use crate::oracle;

    #[test]
    fn polarity_keeping_scramble_preserves_signs_and_satisfiability() {
        for seed in 0..40 {
            let mut rng = Rng::new(seed);
            let cnf = generate::random_ksat(&mut rng, 10, 42, 3).unwrap();
            let (scrambled, renaming) = scramble_keeping_polarity(&mut rng, &cnf);
            assert_eq!(scrambled.num_vars(), cnf.num_vars());
            assert_eq!(scrambled.num_clauses(), cnf.num_clauses());
            for var in cnf.vars() {
                assert!(!renaming.map(var.lit(true)).is_negative());
            }
            let negatives = |f: &Cnf| f.clauses().flatten().filter(|l| l.is_negative()).count();
            assert_eq!(negatives(&scrambled), negatives(&cnf));
            assert_eq!(oracle::brute_force(&scrambled).is_some(), oracle::brute_force(&cnf).is_some());
        }
    }
}
