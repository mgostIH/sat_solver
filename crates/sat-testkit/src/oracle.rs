//! Exhaustive reference solver for tiny formulas.

use sat_types::{Cnf, Lit, Model};

/// Largest variable count accepted by the brute-force oracle.
pub const MAX_BRUTE_FORCE_VARS: u32 = 24;

/// Finds a model by enumerating all assignments; `None` iff unsatisfiable.
pub fn brute_force(cnf: &Cnf) -> Option<Model> {
    brute_force_under(cnf, &[])
}

/// As [`brute_force`], restricted to assignments making every `assumptions` literal true.
pub fn brute_force_under(cnf: &Cnf, assumptions: &[Lit]) -> Option<Model> {
    let n = assumptions.iter().map(|l| l.var().index() as u32 + 1).fold(cnf.num_vars(), u32::max);
    assert!(n <= MAX_BRUTE_FORCE_VARS, "brute force limited to {MAX_BRUTE_FORCE_VARS} variables");
    // Clause i is satisfied by `bits` iff bits & pos[i] != 0 or !bits & neg[i] != 0.
    let masks: Vec<(u32, u32)> = cnf
        .clauses()
        .map(|c| {
            c.iter().fold((0, 0), |(pos, neg), l| {
                let bit = 1u32 << l.var().index();
                if l.is_positive() { (pos | bit, neg) } else { (pos, neg | bit) }
            })
        })
        .collect();
    let (must_true, must_false) = masks_of(assumptions);
    if must_true & must_false != 0 {
        return None;
    }
    (0..1u32 << n)
        .find(|&bits| {
            bits & must_true == must_true
                && bits & must_false == 0
                && masks.iter().all(|&(pos, neg)| bits & pos != 0 || !bits & neg != 0)
        })
        .map(|bits| Model::from_values((0..n).map(|i| bits & (1 << i) != 0)))
}

fn masks_of(lits: &[Lit]) -> (u32, u32) {
    lits.iter().fold((0, 0), |(t, f), l| {
        let bit = 1u32 << l.var().index();
        if l.is_positive() { (t | bit, f) } else { (t, f | bit) }
    })
}
