//! Deterministic instance families. Each generator is a pure function of its
//! parameters and seed (see [`Rng`]), so instances can be named rather than stored.

use crate::rng::Rng;
use sat_types::{Cnf, Lit, Var};

fn lit(var: u64, positive: bool) -> Lit {
    Var::from_index(var as u32).lit(positive)
}

/// Uniform random k-SAT: `m` clauses over `k` distinct variables with random signs.
pub fn random_ksat(rng: &mut Rng, num_vars: u32, num_clauses: usize, k: usize) -> Result<Cnf, String> {
    check_clause_width(num_vars, k)?;
    let mut cnf = Cnf::with_vars(num_vars);
    let mut clause = Vec::with_capacity(k);
    for _ in 0..num_clauses {
        random_clause(rng, num_vars, k, &mut clause);
        cnf.add_clause(&clause);
    }
    Ok(cnf)
}

fn check_clause_width(num_vars: u32, k: usize) -> Result<(), String> {
    if k == 0 || k > num_vars as usize {
        return Err(format!("clause width k={k} must be in 1..=n (n={num_vars})"));
    }
    Ok(())
}

fn random_clause(rng: &mut Rng, num_vars: u32, k: usize, clause: &mut Vec<Lit>) {
    clause.clear();
    while clause.len() < k {
        let v = rng.below(u64::from(num_vars));
        if !clause.iter().any(|l: &Lit| l.var().index() as u64 == v) {
            clause.push(lit(v, rng.bool()));
        }
    }
}

/// Random k-SAT whose clauses are all satisfied by a hidden assignment
/// (rejection sampling); always satisfiable. Returns the hidden assignment too.
pub fn planted_ksat(rng: &mut Rng, num_vars: u32, num_clauses: usize, k: usize) -> Result<(Cnf, Vec<bool>), String> {
    // k >= 1 also guarantees termination: each sampled clause is accepted with probability 1 - 2^-k.
    check_clause_width(num_vars, k)?;
    let hidden: Vec<bool> = (0..num_vars).map(|_| rng.bool()).collect();
    let mut cnf = Cnf::with_vars(num_vars);
    let mut clause = Vec::with_capacity(k);
    while cnf.num_clauses() < num_clauses {
        random_clause(rng, num_vars, k, &mut clause);
        if clause.iter().any(|l| hidden[l.var().index()] == l.is_positive()) {
            cnf.add_clause(&clause);
        }
    }
    Ok((cnf, hidden))
}

/// Adversarial small formulas: clause lengths `0..=max_len` (mostly nonzero),
/// repeated literals, tautologies and units, for differential testing.
pub fn messy(rng: &mut Rng, num_vars: u32, num_clauses: usize, max_len: usize) -> Cnf {
    assert!(num_vars > 0);
    let mut cnf = Cnf::with_vars(num_vars);
    let mut clause = Vec::new();
    for _ in 0..num_clauses {
        clause.clear();
        let len = if rng.chance(0.01) { 0 } else { 1 + rng.below(max_len as u64) as usize };
        for _ in 0..len {
            clause.push(lit(rng.below(u64::from(num_vars)), rng.bool()));
        }
        cnf.add_clause(&clause);
    }
    cnf
}

/// Pigeonhole principle: `pigeons` pigeons into `holes` holes, each pigeon in
/// some hole, no hole shared. Unsatisfiable iff `pigeons > holes`; exponentially
/// hard for resolution, hence for plain CDCL.
pub fn pigeonhole(pigeons: u32, holes: u32) -> Cnf {
    let var = |p: u32, h: u32| u64::from(p * holes + h);
    let mut cnf = Cnf::with_vars(pigeons * holes);
    for p in 0..pigeons {
        let clause: Vec<Lit> = (0..holes).map(|h| lit(var(p, h), true)).collect();
        cnf.add_clause(&clause);
    }
    for h in 0..holes {
        for p in 0..pigeons {
            for q in p + 1..pigeons {
                cnf.add_clause(&[lit(var(p, h), false), lit(var(q, h), false)]);
            }
        }
    }
    cnf
}

/// Adds clauses forcing the XOR of `vars` to equal `parity` (2^(len-1) clauses).
fn add_xor(cnf: &mut Cnf, vars: &[u64], parity: bool) {
    let len = vars.len();
    assert!(len <= 16, "XOR too long for direct CNF expansion");
    for mask in 0u32..(1 << len) {
        // A clause excludes exactly the assignment where var i = !sign_i; it must
        // exclude assignments with the wrong parity.
        let negatives = mask.count_ones() as usize;
        // The excluded assignment sets var i true iff its literal is negative.
        if (negatives % 2 == 1) != parity {
            let clause: Vec<Lit> = vars.iter().enumerate().map(|(i, &v)| lit(v, mask & (1 << i) == 0)).collect();
            cnf.add_clause(&clause);
        }
    }
}

/// Tseitin parity formula on a connected random graph: one variable per edge,
/// each vertex constrains the XOR of its edges to its charge. Unsatisfiable iff
/// the total charge is odd. Graph: a cycle over `vertices` plus `extra_edges`
/// random chords (vertex degree capped at 6). Hard for resolution on expanders.
///
/// Fails if the requested chords cannot be placed, so recorded parameters
/// always describe the generated graph.
pub fn tseitin(rng: &mut Rng, vertices: u32, extra_edges: u32, satisfiable: bool) -> Result<Cnf, String> {
    if vertices < 3 {
        return Err("tseitin needs at least 3 vertices".into());
    }
    // Each vertex has 4 free degree slots after the cycle (cap 6), and a simple
    // graph has at most V(V-1)/2 edges; reject impossible requests up front.
    let v = u64::from(vertices);
    let max_chords = (2 * v).min(v * (v - 1) / 2 - v);
    if u64::from(extra_edges) > max_chords {
        return Err(format!("at most {max_chords} chords fit on {vertices} vertices, requested {extra_edges}"));
    }
    let mut edges: Vec<(u32, u32)> = (0..vertices).map(|v| (v, (v + 1) % vertices)).collect();
    let mut degree = vec![2u32; vertices as usize];
    let mut attempts = 0u64;
    while edges.len() < vertices as usize + extra_edges as usize {
        attempts += 1;
        if attempts > 1000 * (u64::from(extra_edges) + 1) {
            return Err(format!(
                "placed only {} of {extra_edges} chords on {vertices} vertices (degree cap 6)",
                edges.len() - vertices as usize
            ));
        }
        let a = rng.below(u64::from(vertices)) as u32;
        let b = rng.below(u64::from(vertices)) as u32;
        if a == b || degree[a as usize] >= 6 || degree[b as usize] >= 6 {
            continue;
        }
        if edges.iter().any(|&(x, y)| (x, y) == (a, b) || (x, y) == (b, a)) {
            continue;
        }
        edges.push((a, b));
        degree[a as usize] += 1;
        degree[b as usize] += 1;
    }
    let mut charges: Vec<bool> = (0..vertices).map(|_| rng.bool()).collect();
    let total_odd = charges.iter().filter(|&&c| c).count() % 2 == 1;
    if total_odd == satisfiable {
        charges[0] = !charges[0];
    }
    let mut cnf = Cnf::with_vars(edges.len() as u32);
    for v in 0..vertices {
        let incident: Vec<u64> =
            edges.iter().enumerate().filter(|(_, (a, b))| *a == v || *b == v).map(|(i, _)| i as u64).collect();
        add_xor(&mut cnf, &incident, charges[v as usize]);
    }
    Ok(cnf)
}

/// Graph `colors`-colouring of a random multigraph with `vertices` and `edges`
/// random non-loop edges (direct encoding: at-least-one colour per vertex,
/// at-most-one, endpoints differ).
pub fn graph_coloring(rng: &mut Rng, vertices: u32, edges: u32, colors: u32) -> Result<Cnf, String> {
    if edges > 0 && vertices < 2 {
        return Err("edges need at least 2 vertices".into());
    }
    let var = |v: u32, c: u32| u64::from(v * colors + c);
    let mut cnf = Cnf::with_vars(vertices * colors);
    for v in 0..vertices {
        let clause: Vec<Lit> = (0..colors).map(|c| lit(var(v, c), true)).collect();
        cnf.add_clause(&clause);
        for c in 0..colors {
            for d in c + 1..colors {
                cnf.add_clause(&[lit(var(v, c), false), lit(var(v, d), false)]);
            }
        }
    }
    let mut added = 0;
    while added < edges {
        let a = rng.below(u64::from(vertices)) as u32;
        let b = rng.below(u64::from(vertices)) as u32;
        if a == b {
            continue;
        }
        for c in 0..colors {
            cnf.add_clause(&[lit(var(a, c), false), lit(var(b, c), false)]);
        }
        added += 1;
    }
    Ok(cnf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oracle::brute_force;

    #[test]
    fn xor_expansion_is_exact() {
        for len in 1..=4 {
            for parity in [false, true] {
                let mut cnf = Cnf::with_vars(len);
                let vars: Vec<u64> = (0..u64::from(len)).collect();
                add_xor(&mut cnf, &vars, parity);
                for bits in 0u32..(1 << len) {
                    let model = sat_types::Model::from_values((0..len).map(|i| bits & (1 << i) != 0));
                    let odd = bits.count_ones() % 2 == 1;
                    assert_eq!(sat_types::check_model(&cnf, &model).is_ok(), odd == parity);
                }
            }
        }
    }

    #[test]
    fn families_have_expected_status() {
        let mut rng = Rng::new(7);
        assert!(brute_force(&pigeonhole(4, 3)).is_none());
        assert!(brute_force(&pigeonhole(3, 3)).is_some());
        assert!(brute_force(&tseitin(&mut rng, 6, 3, false).unwrap()).is_none());
        assert!(brute_force(&tseitin(&mut rng, 6, 3, true).unwrap()).is_some());
        let (cnf, hidden) = planted_ksat(&mut rng, 12, 80, 3).unwrap();
        assert!(sat_types::check_model(&cnf, &sat_types::Model::from_values(hidden)).is_ok());
        assert!(brute_force(&graph_coloring(&mut rng, 5, 0, 1).unwrap()).is_some());
        // K4 is not 3-colourable; a dense random graph on 4 vertices with many edges contains it eventually.
        assert!(brute_force(&graph_coloring(&mut rng, 4, 60, 3).unwrap()).is_none());
    }

    #[test]
    fn impossible_parameters_are_errors_not_hangs() {
        let mut rng = Rng::new(1);
        assert!(planted_ksat(&mut rng, 1, 1, 0).is_err());
        assert!(random_ksat(&mut rng, 2, 1, 3).is_err());
        assert!(graph_coloring(&mut rng, 1, 1, 3).is_err());
        // A triangle has no room for a chord.
        assert!(tseitin(&mut rng, 3, 1, false).is_err());
    }
}
