//! Proof regressions for signed, identified gate inputs.
use sat_cdcl::{Config, ProofFormat, Solver, Stats};
use sat_testkit::rup::check_drup;
use sat_types::{
    Cnf, Lit, Status, Var,
    dimacs::{ParseOptions, parse_dimacs},
};
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);
impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn prove(cnf: &Cnf, config: Config, context: &str) -> Stats {
    let proof = Buffer::default();
    let mut solver = Solver::new(config);
    solver.set_proof(Box::new(proof.clone()), ProofFormat::Text);
    solver.add_cnf(cnf);
    assert_eq!(solver.solve(), Status::Unsat, "{context}");
    solver.finish_proof().unwrap();
    let stats = solver.stats();
    assert!(
        stats.congruence_merges
            + stats.congruence_xor_merges
            + stats.congruence_ite_merges
            + stats.congruence_units
            + stats.congruence_unary
            > 0,
        "gate reduction did not run: {context}"
    );
    assert_eq!(stats.factor_variables, 0, "RUP-only lane requires factoring off: {context}");
    let text = String::from_utf8(proof.0.lock().unwrap().clone()).unwrap();
    check_drup(cnf, &text).unwrap_or_else(|e| panic!("{context}: {e}\n{text}"));
    stats.clone()
}

fn xor_gate(cnf: &mut Cnf, output: Lit, inputs: &[Lit]) {
    let mut lits = vec![output];
    lits.extend_from_slice(inputs);
    for mask in 0usize..1 << lits.len() {
        if mask.count_ones() % 2 == 1 {
            let clause: Vec<_> =
                lits.iter().enumerate().map(|(i, &lit)| if mask & (1 << i) == 0 { lit } else { !lit }).collect();
            cnf.add_clause(&clause);
        }
    }
}

fn and_gate(cnf: &mut Cnf, output: Lit, inputs: &[Lit]) {
    for &input in inputs {
        cnf.add_clause(&[!output, input]);
    }
    let mut clause = vec![output];
    clause.extend(inputs.iter().map(|&input| !input));
    cnf.add_clause(&clause);
}

fn ite_gate(cnf: &mut Cnf, output: Lit, inputs: &[Lit]) {
    let [c, t, e] = [inputs[0], inputs[1], inputs[2]];
    for clause in [[!c, !t, output], [!c, t, !output], [c, !e, output], [c, e, !output]] {
        cnf.add_clause(&clause);
    }
}

fn partitions(width: usize) -> Vec<Vec<usize>> {
    fn extend(out: &mut Vec<Vec<usize>>, current: &mut Vec<usize>, width: usize) {
        if current.len() == width {
            out.push(current.clone());
            return;
        }
        let max = current.iter().copied().max().unwrap_or(0);
        for group in 0..=max + 1 {
            current.push(group);
            extend(out, current, width);
            current.pop();
        }
    }
    let mut out = Vec::new();
    extend(&mut out, &mut vec![0], width);
    out
}

// Prime implicates of a two-input-or-smaller Boolean function, encoded as a
// gate on `output`; this comparator is independent of the solver's reducer.
fn truth_gate(cnf: &mut Cnf, output: Lit, inputs: &[Lit], truth: impl Fn(usize) -> bool) {
    let n = inputs.len() + 1;
    let mut implicates = Vec::new();
    for pattern in 1..3usize.pow(n as u32) {
        let mut digits = pattern;
        let mut clause = Vec::new();
        for i in 0..n {
            let d = digits % 3;
            digits /= 3;
            let lit = if i == 0 { output } else { inputs[i - 1] };
            if d == 1 {
                clause.push(lit);
            }
            if d == 2 {
                clause.push(!lit);
            }
        }
        let valid = (0..1usize << inputs.len()).all(|assignment| {
            let result = truth(assignment);
            clause.iter().any(|&lit| {
                let var = if lit.var() == output.var() {
                    result
                } else {
                    let i = inputs.iter().position(|x| x.var() == lit.var()).unwrap();
                    assignment & (1 << i) != 0
                };
                var ^ lit.is_negative()
            })
        });
        if valid {
            implicates.push(clause);
        }
    }
    for clause in &implicates {
        if !implicates.iter().any(|other| other.len() < clause.len() && other.iter().all(|lit| clause.contains(lit))) {
            cnf.add_clause(clause);
        }
    }
}

#[test]
fn reviewer_pair_cancellation_fixtures() {
    for (name, text) in [
        ("pair", include_bytes!("fixtures/congruence-pair-cancel.cnf").as_slice()),
        ("default", include_bytes!("fixtures/congruence-parity-default.cnf").as_slice()),
    ] {
        let cnf = parse_dimacs(text, ParseOptions::default()).unwrap().cnf;
        let config = Config { congruence: true, subsume: false, ..Config::baseline() };
        let stats = prove(&cnf, config, name);
        assert!(stats.congruence_units > 0, "XOR constant reduction did not fire: {name}");
    }
    let cnf =
        parse_dimacs(include_bytes!("fixtures/congruence-parity-default.cnf"), ParseOptions::default()).unwrap().cnf;
    let stats = prove(&cnf, Config { congruence: true, ..Config::default() }, "default-options");
    assert!(stats.congruence_units > 0, "XOR constant reduction did not fire under default options");
}

#[test]
fn cancellation_uses_earlier_gate_merges_in_the_same_round() {
    for negative in [false, true] {
        let mut cnf = Cnf::new();
        let [a, b, c, d, x, y, z, w, output, p, q] =
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10].map(|i| Var::from_index(i).positive());
        for (out, lhs, rhs) in [(x, a, b), (y, a, b), (z, c, d), (w, c, d)] {
            and_gate(&mut cnf, out, &[lhs, rhs]);
        }
        let xor_output = if negative { !output } else { output };
        xor_gate(&mut cnf, xor_output, &[x, y, z, w]);
        for left in [p, !p] {
            for right in [q, !q] {
                cnf.add_clause(&[xor_output, left, right]);
            }
        }
        let stats = prove(
            &cnf,
            Config { congruence: true, subsume: false, ..Config::baseline() },
            "same-round gate implications",
        );
        assert!(stats.congruence_merges >= 2);
        assert!(stats.congruence_units >= 1);
    }
}

#[test]
fn all_signed_xor_cancellations_have_rup_proofs() {
    let config = Config { congruence: true, subsume: false, ..Config::baseline() };
    let mut cases = 0;
    for width in 2..=4 {
        for groups in partitions(width) {
            for signs in 0..1usize << width {
                for out_sign in [false, true] {
                    let mut cnf = Cnf::new();
                    let original: Vec<_> = (0..width).map(|i| Var::from_index(i as u32).positive()).collect();
                    let reps: Vec<_> = (0..width).map(|i| Var::from_index((width + i) as u32).positive()).collect();
                    let output = Var::from_index((2 * width) as u32).lit(out_sign);
                    let witness = Var::from_index((2 * width + 1) as u32).positive();
                    let mut odd = vec![false; width];
                    let mut parity = false;
                    for i in 0..width {
                        let rep = if signs & (1 << i) == 0 { reps[groups[i]] } else { !reps[groups[i]] };
                        cnf.add_clause(&[!original[i], rep]);
                        cnf.add_clause(&[original[i], !rep]);
                        odd[groups[i]] ^= true;
                        parity ^= rep.is_negative();
                    }
                    xor_gate(&mut cnf, output, &original);
                    let normalized = if parity { !output } else { output };
                    let remaining: Vec<_> = (0..width).filter(|&i| odd[i]).map(|i| reps[i]).collect();
                    match remaining.len() {
                        0 => {
                            cnf.add_clause(&[normalized, witness]);
                            cnf.add_clause(&[normalized, !witness]);
                        }
                        1 => {
                            cnf.add_clause(&[!witness, remaining[0]]);
                            cnf.add_clause(&[witness, !remaining[0]]);
                            cnf.add_clause(&[normalized, witness]);
                            cnf.add_clause(&[!normalized, !witness]);
                        }
                        _ => {
                            xor_gate(&mut cnf, witness, &remaining);
                            cnf.add_clause(&[normalized, witness]);
                            cnf.add_clause(&[!normalized, !witness]);
                        }
                    }
                    prove(
                        &cnf,
                        config.clone(),
                        &format!("xor width={width} groups={groups:?} signs={signs} output={out_sign}"),
                    );
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 576);
}

#[test]
fn signed_and_ite_degeneracies_have_rup_proofs() {
    let config = Config { congruence: true, subsume: false, ..Config::baseline() };
    let mut cases = 0;
    for is_ite in [false, true] {
        for groups in partitions(3) {
            if *groups.iter().max().unwrap() >= 2 {
                continue;
            }
            for signs in 0..8usize {
                for out_sign in [false, true] {
                    let mut cnf = Cnf::new();
                    let original = [0, 1, 2].map(|i| Var::from_index(i).positive());
                    let reps = [3, 4].map(|i| Var::from_index(i).positive());
                    let output = Var::from_index(5).lit(out_sign);
                    let witness = Var::from_index(6).positive();
                    for i in 0..3 {
                        let rep = if signs & (1 << i) == 0 { reps[groups[i]] } else { !reps[groups[i]] };
                        cnf.add_clause(&[!original[i], rep]);
                        cnf.add_clause(&[original[i], !rep]);
                    }
                    if is_ite {
                        ite_gate(&mut cnf, output, &original);
                    } else {
                        and_gate(&mut cnf, output, &original);
                    }
                    let num_groups = groups.iter().max().unwrap() + 1;
                    let truth = |assignment: usize| {
                        let val = |i: usize| ((assignment & (1 << groups[i])) != 0) ^ (signs & (1 << i) != 0);
                        if is_ite { if val(0) { val(1) } else { val(2) } } else { val(0) && val(1) && val(2) }
                    };
                    let first = truth(0);
                    if (0..1usize << num_groups).all(|assignment| truth(assignment) == first) {
                        let opposite = if first { !output } else { output };
                        let other = Var::from_index(7).positive();
                        for a in [witness, !witness] {
                            for b in [other, !other] {
                                cnf.add_clause(&[opposite, a, b]);
                            }
                        }
                    } else {
                        truth_gate(&mut cnf, witness, &reps[..num_groups], truth);
                        cnf.add_clause(&[output, witness]);
                        cnf.add_clause(&[!output, !witness]);
                    }
                    prove(
                        &cnf,
                        config.clone(),
                        &format!(
                            "{} groups={groups:?} signs={signs} output={out_sign}",
                            if is_ite { "ite" } else { "and" }
                        ),
                    );
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 128);
}
