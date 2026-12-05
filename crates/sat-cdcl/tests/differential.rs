//! Differential and metamorphic tests: the solver against a brute-force oracle,
//! an independent model checker and an independent naive DRUP checker.

use sat_cdcl::{Config, CutSweep, ModePolicy, ProofFormat, RestartPolicy, Solver, Stats, TargetPhases};
use sat_testkit::oracle::{brute_force, brute_force_under};
use sat_testkit::rup::{check_drat, check_drup};
use sat_testkit::transform::scramble;
use sat_testkit::{Rng, generate};
use sat_types::{Cnf, Lit, Status, Var, check_model};
use std::io::Write;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct SharedBuf(Arc<Mutex<Vec<u8>>>);

impl Write for SharedBuf {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl SharedBuf {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

#[test]
fn literal_reordering_does_not_emit_proof_lemma() {
    let output = SharedBuf::default();
    let mut solver = Solver::default();
    solver.set_proof(Box::new(output.clone()), ProofFormat::Text);
    solver.add_clause(&[Lit::from_dimacs(2).unwrap(), Lit::from_dimacs(-1).unwrap()]);
    solver.finish_proof().unwrap();
    assert!(output.text().is_empty());
}

/// Configurations that exercise different code paths. `stress` reduces the
/// learnt database and collects garbage after a handful of conflicts.
fn configs() -> Vec<(&'static str, Config)> {
    let stress =
        Config { reduce_first: 4, reduce_increment: 1, tier1: 0, tier2: 0, shrink: false, ..Config::baseline() };
    let all_passes = Config {
        factor: true,
        sweep: true,
        sweep_int: 1,
        sweep_min_effort: 100_000,
        probe: true,
        probe_int: 1,
        probe_min_effort: 100_000,
        substitute: true,
        congruence: true,
        eliminate: true,
        eliminate_int: 1,
        eliminate_min_effort: 1_000_000,
        eager_subsume: true,
        inprocess_int: 1,
        restart: RestartPolicy::Luby { unit: 1 },
        ..stress.clone()
    };
    vec![
        ("default", Config::default()),
        ("default-without-congruence", Config { congruence: false, cut_sweep: CutSweep::Off, ..Config::default() }),
        (
            "default-without-kissat-reduce",
            Config {
                reduce_kissat_used: false,
                reduce_sqrt_interval: false,
                reduce_fraction_growth: false,
                ..Config::default()
            },
        ),
        ("baseline", Config::baseline()),
        ("binary-resolution", Config { binary_minimize: true, ..stress.clone() }),
        ("lucky", Config { lucky: true, ..Config::baseline() }),
        ("randec", Config { randec: true, ..Config::baseline() }),
        ("congruence", Config { congruence: true, subsume: false, ..Config::baseline() }),
        ("cut-sweep", Config { cut_sweep: CutSweep::Always, subsume: false, ..Config::baseline() }),
        ("all-passes", all_passes.clone()),
        ("all-passes-retain", Config { retain_satisfied_watch: true, ..all_passes.clone() }),
        ("all-passes-vmtf", Config { focused_vmtf: true, mode: ModePolicy::Focused, ..all_passes.clone() }),
        (
            "all-passes-kissat-vmtf",
            Config {
                focused_vmtf: true,
                kissat_restarts: true,
                mode: ModePolicy::Switch { mode_init: 1 },
                ..all_passes
            },
        ),
        ("eager-subsume", Config { eager_subsume: true, ..stress.clone() }),
        ("kissat-reduce", kissat_reduce()),
        (
            "eliminate-stress",
            Config {
                eliminate: true,
                eliminate_int: 1,
                eliminate_min_effort: 1_000_000,
                subsume: false,
                restart: RestartPolicy::Luby { unit: 1 },
                ..Config::baseline()
            },
        ),
        (
            "eliminate-substitute-probe",
            Config {
                eliminate: true,
                eliminate_int: 1,
                eliminate_min_effort: 1_000_000,
                substitute: true,
                probe: true,
                inprocess_int: 1,
                restart: RestartPolicy::Luby { unit: 1 },
                ..Config::baseline()
            },
        ),
        (
            "probe-stress",
            Config {
                probe: true,
                probe_int: 1,
                probe_min_effort: 100_000,
                subsume: false,
                restart: RestartPolicy::Luby { unit: 1 },
                ..Config::baseline()
            },
        ),
        (
            "sweep-stress",
            Config {
                sweep: true,
                sweep_int: 1,
                sweep_min_effort: 100_000,
                probe: true,
                probe_int: 1,
                substitute: true,
                subsume: false,
                mode: ModePolicy::Focused,
                restart: RestartPolicy::Luby { unit: 1 },
                ..Config::baseline()
            },
        ),
        (
            "substitute-stress",
            Config {
                probe: true,
                substitute: true,
                inprocess_int: 1,
                subsume: false,
                restart: RestartPolicy::Luby { unit: 1 },
                ..Config::baseline()
            },
        ),
        (
            "subsume-stress",
            Config {
                restart: RestartPolicy::Luby { unit: 1 },
                inprocess_int: 1,
                subsume_min_effort: 1_000_000,
                ..Config::baseline()
            },
        ),
        ("luby", Config { restart: RestartPolicy::Luby { unit: 4 }, ..Config::baseline() }),
        ("never", Config { restart: RestartPolicy::Never, ..Config::baseline() }),
        ("no-minimize", Config { minimize: false, ..Config::baseline() }),
        ("random", Config { random_var_freq: 0.2, seed: 11, initial_phase: true, ..Config::baseline() }),
        ("focused", Config { mode: ModePolicy::Focused, target_phases: TargetPhases::Off, ..Config::baseline() }),
        ("focused-vmtf", Config { focused_vmtf: true, mode: ModePolicy::Focused, ..stress.clone() }),
        ("bump-reasons", Config { bump_reasons: true, ..stress.clone() }),
        ("kissat-restarts", Config { kissat_restarts: true, mode: ModePolicy::Focused, ..stress.clone() }),
        (
            "kissat-restarts-vmtf",
            Config {
                kissat_restarts: true,
                focused_vmtf: true,
                bump_reasons: true,
                mode: ModePolicy::Switch { mode_init: 1 },
                ..stress.clone()
            },
        ),
        (
            "vmtf-reasons-switch",
            Config {
                focused_vmtf: true,
                bump_reasons: true,
                mode: ModePolicy::Switch { mode_init: 1 },
                restart: RestartPolicy::Luby { unit: 1 },
                ..stress.clone()
            },
        ),
        (
            "focused-target-always",
            Config { mode: ModePolicy::Focused, target_phases: TargetPhases::Always, ..Config::baseline() },
        ),
        (
            "stable-rephase",
            Config {
                mode: ModePolicy::Stable,
                target_phases: TargetPhases::Always,
                stable_restart_unit: 1,
                rephase_int: 1,
                walk_min_effort: 20_000,
                walk_effort_permille: 0,
                ..Config::baseline()
            },
        ),
        ("switch-walk", switch_walk()),
        (
            "switch-walk-kissat-phases",
            Config {
                rephase_stable_only: true,
                focused_phase_cycle: true,
                walk_from_decision_phases: true,
                ..switch_walk()
            },
        ),
        ("vivify", vivify_stress()),
        ("stress", stress.clone()),
        ("shrink-stress", Config { shrink: true, ..stress.clone() }),
        ("saved-position", Config { watch_saved_position: true, ..stress.clone() }),
        (
            "retain-satisfied-watch",
            Config { retain_satisfied_watch: true, watch_saved_position: true, ..stress.clone() },
        ),
        ("shrink-tiers", Config { shrink: true, tier2: 3, ..stress.clone() }),
        ("tiers", Config { tier2: 3, ..stress.clone() }),
        ("stress-luby", Config { restart: RestartPolicy::Luby { unit: 1 }, ..stress }),
    ]
}

/// Mode switches, every rephase kind and real walks within a few dozen conflicts.
fn switch_walk() -> Config {
    Config {
        mode: ModePolicy::Switch { mode_init: 1 },
        restart: RestartPolicy::Luby { unit: 1 },
        stable_restart_unit: 1,
        rephase_int: 1,
        // Above twice the setup cost of every test formula, so walks are not skipped.
        walk_min_effort: 20_000,
        walk_effort_permille: 0,
        ..Config::baseline()
    }
}

fn vivify_stress() -> Config {
    Config {
        vivify_int: 1,
        vivify_lbd: u32::MAX,
        vivify_min_effort: 100_000,
        vivify_effort_permille: 0,
        ..Config::baseline()
    }
}

/// Solves `cnf` with a proof, then checks the answer against the oracle and
/// certifies it: SAT by model check, UNSAT by the naive DRUP checker.
fn solve_and_certify(cnf: &Cnf, config: &Config, expected_sat: Option<bool>) -> Status {
    solve_certified(cnf, config, expected_sat).0
}

fn solve_certified(cnf: &Cnf, config: &Config, expected_sat: Option<bool>) -> (Status, Stats) {
    let buf = SharedBuf::default();
    let mut solver = Solver::new(config.clone());
    solver.set_proof(Box::new(buf.clone()), ProofFormat::Text);
    solver.add_cnf(cnf);
    let status = solver.solve();
    solver.finish_proof().unwrap();
    match status {
        Status::Sat => {
            if expected_sat == Some(false) {
                panic!("SAT claimed for UNSAT formula:\n{cnf:?}");
            }
            let model = solver.model().expect("model after SAT");
            check_model(cnf, &model).unwrap_or_else(|e| panic!("invalid model ({e}) for\n{cnf:?}"));
        }
        Status::Unsat => {
            if expected_sat == Some(true) {
                panic!("UNSAT claimed for SAT formula:\n{cnf:?}");
            }
            // Factoring defines its fresh variables by RAT clauses; without it
            // every lemma must be RUP.
            let checked = if solver.stats().factor_variables == 0 {
                check_drup(cnf, &buf.text())
            } else {
                check_drat(cnf, &buf.text())
            };
            checked.unwrap_or_else(|e| panic!("bad proof ({e}) for\n{cnf:?}\nproof:\n{}", buf.text()));
        }
        Status::Unknown => panic!("unknown without limits"),
    }
    (status, solver.stats().clone())
}
#[test]
fn binary_resolution_learns_a_global_unit_with_a_drup_refutation() {
    let mut cnf = Cnf::new();
    for clause in [&[3, 1, 2, 4][..], &[3, 1, 2, -4], &[3, -1], &[3, -2], &[-3, 5], &[-3, -5]] {
        cnf.add_dimacs_clause(clause);
    }
    let proof = SharedBuf::default();
    let mut solver = Solver::new(Config { binary_minimize: true, subsume: false, ..Config::baseline() });
    solver.set_proof(Box::new(proof.clone()), ProofFormat::Text);
    solver.add_cnf(&cnf);
    let assumptions = [-1, -2, -3].map(|i| Lit::from_dimacs(i).unwrap());
    assert_eq!(solver.solve_with_assumptions(&assumptions), Status::Unsat);
    assert_eq!(solver.stats().binary_minimized_literals, 2);
    solver.finish_proof().unwrap();
    check_drup(&cnf, &proof.text()).unwrap();
}

#[test]
fn binary_resolution_ignores_long_and_wrong_polarity_watches() {
    let mut cnf = Cnf::new();
    for clause in [&[3, 1, 2, 4][..], &[3, 1, 2, -4], &[3, -2], &[3, -1, 5], &[-3, -1]] {
        cnf.add_dimacs_clause(clause);
    }
    let mut solver = Solver::new(Config { binary_minimize: true, subsume: false, ..Config::baseline() });
    solver.add_cnf(&cnf);
    let assumptions = [-1, -2, -3].map(|i| Lit::from_dimacs(i).unwrap());
    assert_eq!(solver.solve_with_assumptions(&assumptions), Status::Unsat);
    assert_eq!(solver.stats().binary_minimized_literals, 1);
    assert!(!solver.failed_assumptions().contains(&assumptions[1]));
    assert_eq!(solver.solve_with_assumptions(&assumptions[2..]), Status::Sat);
    check_model(&cnf, &solver.model().unwrap()).unwrap();
}

#[test]
fn failed_literal_probing_derives_root_unit() {
    let mut solver = Solver::new(Config { probe: true, subsume: false, ..Config::baseline() });
    let x = Var::from_index(0).positive();
    let y = Var::from_index(1).positive();
    solver.add_clause(&[!x, y]);
    solver.add_clause(&[!x, !y]);
    assert_eq!(solver.solve(), Status::Sat);
    assert!(solver.stats().probe_units > 0);
    assert_eq!(solver.model_value(x), Some(false));
    assert_eq!(solver.solve_with_assumptions(&[x]), Status::Unsat);
    assert_eq!(solver.failed_assumptions(), &[x]);
}

#[test]
fn probing_derives_common_implication() {
    let mut solver = Solver::new(Config { probe: true, subsume: false, ..Config::baseline() });
    let x = Var::from_index(0).positive();
    let a = Var::from_index(1).positive();
    let b = Var::from_index(2).positive();
    solver.add_clause(&[!x, a]);
    solver.add_clause(&[x, a, !b]);
    solver.add_clause(&[b]);
    assert_eq!(solver.solve(), Status::Sat);
    assert!(solver.stats().probe_units > 0);
    assert_eq!(solver.solve_with_assumptions(&[!a]), Status::Unsat);
    assert_eq!(solver.failed_assumptions(), &[!a]);
}
#[test]
fn common_implication_has_a_drup_proof() {
    let mut cnf = Cnf::new();
    for clause in [&[-1, 2][..], &[1, 2, -4], &[4]] {
        cnf.add_dimacs_clause(clause);
    }
    for bits in 0..8 {
        let clause: Vec<_> = (5..=7).map(|v| if bits & (1 << (v - 5)) == 0 { v } else { -v }).collect();
        cnf.add_dimacs_clause(&clause);
    }
    let config = Config { probe: true, subsume: false, ..Config::baseline() };
    let (status, stats) = solve_certified(&cnf, &config, Some(false));
    assert_eq!(status, Status::Unsat);
    assert!(stats.probe_units > 0);
}
#[test]
fn restart_inprocessing_conflict_regression() {
    let mut cnf = Cnf::with_vars(30);
    for clause in [
        &[-23, 24][..],
        &[-23, -24],
        &[1, -12, -28],
        &[-2, 13],
        &[2, -13],
        &[-3, 14],
        &[3, -14],
        &[-4, 15],
        &[4, -15],
        &[-5, 16],
        &[5, -16],
        &[-7, 18],
        &[7, -18],
        &[7, 18, 28],
        &[-8, -19],
        &[8, 19],
        &[-10, 21],
        &[10, 21, 28],
        &[-11, 22],
        &[11, -22],
        &[12, 23],
        &[4, 14, -11],
        &[-15, 14, -11],
        &[-3, -8, -22],
        &[13, -3, -18],
        &[-4, -12, 8],
        &[-3, -16, 18],
        &[22, -19, 7],
        &[13, -18, 14],
        &[4, 8, -3],
        &[-12, 14, 10],
        &[-2, -1, -3],
        &[-19, -2, -18],
        &[13, -8, 16],
        &[-21, 11, -8],
    ] {
        cnf.add_dimacs_clause(clause);
    }
    let config = Config {
        probe: true,
        probe_int: 1,
        probe_min_effort: 100_000,
        substitute: true,
        inprocess_int: 1,
        subsume: true,
        subsume_min_effort: 100_000,
        vivify_int: 1,
        vivify_min_effort: 100_000,
        reduce_first: 1,
        reduce_increment: 1,
        tier1: 0,
        tier2: 0,
        restart: RestartPolicy::Luby { unit: 1 },
        stable_restart_unit: 1,
        mode: ModePolicy::Switch { mode_init: 1 },
        rephase_int: 1,
        walk_min_effort: 1000,
        target_phases: TargetPhases::Always,
        random_var_freq: 0.3,
        seed: 2,
        ..Config::baseline()
    };
    assert_eq!(solve_and_certify(&cnf, &config, Some(false)), Status::Unsat);
}

fn cut_formula(gates: &[(i32, i32, i32)], constraints: &[[i32; 2]]) -> Cnf {
    let mut cnf = Cnf::new();
    let lit = |n| Lit::from_dimacs(n).unwrap();
    for &(o, a, b) in gates {
        for clause in [[-o, a], [-o, b]] {
            cnf.add_clause(&clause.map(lit));
        }
        cnf.add_clause(&[o, -a, -b].map(lit));
    }
    for clause in constraints {
        cnf.add_clause(&clause.map(lit));
    }
    cnf
}

/// AND gates `(output, left, right)`, extra binary clauses, and whether the pass proves a unit (else merges).
type CutCase<'a> = (&'a [(i32, i32, i32)], &'a [[i32; 2]], bool);

#[test]
fn cut_sweep_proves_signed_support_reduction_and_equivalence() {
    let config = Config { cut_sweep: CutSweep::Always, subsume: false, ..Config::baseline() };
    let cases: &[CutCase] = &[
        // Three leaves, distinct associations, and a complemented output.
        (&[(4, 1, 2), (5, 2, 3), (6, 4, 3), (-7, 1, 5)], &[[-6, 7], [6, -7]], false),
        // Two leaves after reconvergent absorption.
        (&[(3, 1, 2), (4, 3, 1)], &[[3, 4], [-3, -4]], false),
        // A cut with one surviving leaf: !((a & b) | (a & !b)).
        (&[(3, 1, 2), (4, 1, -2), (5, -3, -4)], &[[1, -5], [-1, 5]], false),
        // Each final AND computes a & !a, with !a exposed only by cutting
        // through its two disjoint minterms (not by binary SCCs).
        (
            &[(3, 1, 2), (4, 1, -2), (5, -3, -4), (6, 1, 5), (9, 7, 8), (10, 7, -8), (11, -9, -10), (12, 7, 11)],
            &[[6, 12]],
            true,
        ),
        // Low-numbered downstream gates must not be discarded to break x/y feedback.
        (&[(5, 6, 7), (6, 5, 8), (1, 5, 9), (4, 9, 10), (2, 1, 10), (3, 5, 4)], &[[2, 3], [-2, -3]], false),
    ];
    for &(gates, constraints, unit) in cases {
        let cnf = cut_formula(gates, constraints);
        let (status, stats) = solve_certified(&cnf, &config, Some(false));
        assert_eq!(status, Status::Unsat);
        assert!(if unit { stats.cut_units > 0 } else { stats.cut_merges > 0 }, "{gates:?}");
        assert!(stats.cut_proof_lines > 0, "{gates:?}");
    }
}

#[test]
fn cut_sweep_preserves_incremental_assumptions_and_model() {
    let mut cnf = cut_formula(&[(4, 1, 2), (5, 2, 3), (6, 4, 3), (-7, 1, 5)], &[]);
    let mut solver = Solver::new(Config { cut_sweep: CutSweep::Always, subsume: false, ..Config::default() });
    let lit = |n| Lit::from_dimacs(n).unwrap();
    solver.add_cnf(&cnf);
    // Root preprocessing first (assumptions this simple are refuted by propagation
    // before it would run): the assumptions below meet the merged gates.
    assert_eq!(solver.preprocess(), None);
    assert!(solver.stats().cut_merges > 0);
    assert_eq!(solver.solve_with_assumptions(&[lit(6), lit(7)]), Status::Unsat);
    solver.add_clause(&[lit(6)]);
    cnf.add_clause(&[lit(6)]);
    assert_eq!(solver.solve_with_assumptions(&[lit(-2)]), Status::Unsat);
    assert_eq!(solver.solve(), Status::Sat);
    check_model(&cnf, &solver.model().unwrap()).unwrap();
    assert_eq!(solver.model_value(lit(7)), Some(false));
}

#[test]
fn congruent_and_gates_support_incremental_assumptions() {
    let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::baseline() });
    let a = Var::from_index(0).positive();
    let b = Var::from_index(1).positive();
    let x = Var::from_index(2).positive();
    let y = Var::from_index(3).positive();
    let z = Var::from_index(4).positive();
    let u = Var::from_index(5).positive();
    let v = Var::from_index(6).positive();
    for (output, left, right) in [(x, a, b), (y, a, b), (u, x, z), (v, y, z)] {
        for clause in [vec![!output, left], vec![!output, right], vec![output, !left, !right]] {
            solver.add_clause(&clause);
        }
    }
    assert_eq!(solver.solve(), Status::Sat);
    assert!(solver.stats().congruence_merges >= 2);
    assert_eq!(solver.solve_with_assumptions(&[u, !v]), Status::Unsat);
    solver.add_clause(&[y]);
    assert_eq!(solver.solve_with_assumptions(&[!a]), Status::Unsat);
    assert_eq!(solver.solve_with_assumptions(&[a, b, z]), Status::Sat);
    assert_eq!(solver.model_value(v), Some(true));
}

#[test]
fn congruence_closes_unary_gate_cascade() {
    let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::baseline() });
    let lits: Vec<_> = (0..8).map(|i| Var::from_index(i).positive()).collect();
    for (output, left, right) in [(2, 0, 1), (3, 0, 1), (4, 2, 3), (5, 2, 6), (7, 4, 6)] {
        for clause in [[!lits[output], lits[left]], [!lits[output], lits[right]]] {
            solver.add_clause(&clause);
        }
        solver.add_clause(&[lits[output], !lits[left], !lits[right]]);
    }
    assert_eq!(solver.solve(), Status::Sat);
    assert!(solver.stats().substituted_vars >= 3);
    assert_eq!(solver.solve_with_assumptions(&[lits[5], !lits[7]]), Status::Unsat);
    assert_eq!(solver.solve_with_assumptions(&[!lits[5], lits[7]]), Status::Unsat);
}

#[test]
fn congruence_seeds_and_reenters_binary_components() {
    let mut cnf = Cnf::with_vars(8);
    let [a, b, c, x, y, p, u, v] = [0, 1, 2, 3, 4, 5, 6, 7].map(|i| Var::from_index(i).positive());
    cnf.add_clause(&[!a, b]);
    cnf.add_clause(&[a, !b]);
    cnf.add_clause(&[!x, p]);
    cnf.add_clause(&[!p, y]);
    for (output, left, right) in [(x, a, c), (y, b, c), (u, x, c), (v, p, c)] {
        cnf.add_clause(&[!output, left]);
        cnf.add_clause(&[!output, right]);
        cnf.add_clause(&[output, !left, !right]);
    }
    let config = Config { congruence: true, subsume: false, ..Config::baseline() };
    let mut solver = Solver::new(config.clone());
    solver.add_cnf(&cnf);
    check_query(&mut solver, &cnf, &[], false, "binary-seeded closure");
    assert!(solver.stats().congruence_merges >= 2);
    check_query(&mut solver, &cnf, &[u, !v], false, "SCC closure equivalence");
    let mut proof_cnf = cnf.clone();
    cnf.add_clause(&[p]);
    solver.add_clause(&[p]);
    check_query(&mut solver, &cnf, &[!a], false, "SCC closure incremental");

    proof_cnf.add_clause(&[u, v]);
    proof_cnf.add_clause(&[!u, !v]);
    assert_eq!(solve_and_certify(&proof_cnf, &config, Some(false)), Status::Unsat);
}

#[test]
fn congruence_opposite_outputs_have_valid_proof() {
    let mut cnf = Cnf::with_vars(3);
    let a = Var::from_index(0).positive();
    let b = Var::from_index(1).positive();
    let output = Var::from_index(2).positive();
    for gate in [output, !output] {
        cnf.add_clause(&[!gate, a]);
        cnf.add_clause(&[!gate, b]);
        cnf.add_clause(&[gate, !a, !b]);
    }
    let config = Config { congruence: true, subsume: false, ..Config::baseline() };
    assert_eq!(solve_and_certify(&cnf, &config, Some(false)), Status::Unsat);
}

#[test]
fn opposite_xor_outputs_have_valid_proof() {
    let mut cnf = Cnf::with_vars(3);
    for signs in 0u32..8 {
        let clause: Vec<_> = (0..3).map(|i| Var::from_index(i).lit(signs & (1 << i) != 0)).collect();
        cnf.add_clause(&clause);
    }
    let config = Config { congruence: true, subsume: false, ..Config::baseline() };
    assert_eq!(solve_and_certify(&cnf, &config, Some(false)), Status::Unsat);
}

#[test]
fn xor_equal_inputs_derive_constant_after_substitution() {
    let mut cnf = Cnf::with_vars(3);
    let a = Var::from_index(0).positive();
    let b = Var::from_index(1).positive();
    let output = Var::from_index(2).positive();
    cnf.add_clause(&[!a, b]);
    cnf.add_clause(&[a, !b]);
    for signs in 0u32..8 {
        if signs.count_ones() % 2 == 0 {
            let lits = [a, b, output];
            let clause: Vec<_> =
                lits.iter().enumerate().map(|(i, &lit)| if signs & (1 << i) == 0 { lit } else { !lit }).collect();
            cnf.add_clause(&clause);
        }
    }
    let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::baseline() });
    solver.add_cnf(&cnf);
    assert_eq!(solver.solve(), Status::Sat);
    assert_eq!(solver.model_value(output), Some(true));
    check_query(&mut solver, &cnf, &[!output], false, "xor equal inputs");
}

#[test]
fn xor_congruence_supports_incremental_assumptions() {
    let mut cnf = Cnf::with_vars(5);
    let a = Var::from_index(0).positive();
    let b = Var::from_index(1).positive();
    let c = Var::from_index(2).positive();
    let x = Var::from_index(3).positive();
    let y = Var::from_index(4).positive();
    for output in [x, y] {
        for signs in 0u32..16 {
            if signs.count_ones() % 2 == 0 {
                let lits = [a, b, c, output];
                let clause: Vec<_> =
                    lits.iter().enumerate().map(|(i, &lit)| if signs & (1 << i) == 0 { lit } else { !lit }).collect();
                cnf.add_clause(&clause);
            }
        }
    }
    let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::baseline() });
    solver.add_cnf(&cnf);
    check_query(&mut solver, &cnf, &[], false, "xor initial");
    assert!(solver.stats().congruence_xor_merges > 0);
    check_query(&mut solver, &cnf, &[x, !y], false, "xor opposing assumptions");
    cnf.add_clause(&[a]);
    solver.add_clause(&[a]);
    check_query(&mut solver, &cnf, &[x, !y], false, "xor incremental");
}

#[test]
fn ite_equal_branches_reduce_to_buffer() {
    let mut cnf = Cnf::with_vars(4);
    let c = Var::from_index(0).positive();
    let t = Var::from_index(1).positive();
    let e = Var::from_index(2).positive();
    let y = Var::from_index(3).positive();
    for clause in [[!c, !t, y], [!c, t, !y], [c, !e, y], [c, e, !y]] {
        cnf.add_clause(&clause);
    }
    cnf.add_clause(&[!t, e]);
    cnf.add_clause(&[t, !e]);
    let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::baseline() });
    solver.add_cnf(&cnf);
    check_query(&mut solver, &cnf, &[], false, "ite equal branches");
    check_query(&mut solver, &cnf, &[y, !t], false, "ite buffer");
    check_query(&mut solver, &cnf, &[!y, t], false, "ite inverse buffer");
}

#[test]
fn ite_congruence_supports_incremental_queries() {
    let mut cnf = Cnf::with_vars(5);
    let condition = Var::from_index(0).positive();
    let then_lit = Var::from_index(1).positive();
    let else_lit = Var::from_index(2).positive();
    let x = Var::from_index(3).positive();
    let y = Var::from_index(4).positive();
    for (output, cond, then_lit, else_lit) in
        [(x, condition, then_lit, else_lit), (!y, !condition, !else_lit, !then_lit)]
    {
        for clause in [
            [!cond, !then_lit, output],
            [!cond, then_lit, !output],
            [cond, !else_lit, output],
            [cond, else_lit, !output],
        ] {
            cnf.add_clause(&clause);
        }
    }
    let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::baseline() });
    solver.add_cnf(&cnf);
    check_query(&mut solver, &cnf, &[], false, "ite initial");
    assert!(solver.stats().congruence_ite_merges > 0);
    check_query(&mut solver, &cnf, &[x, !y], false, "ite opposing assumptions");
    cnf.add_clause(&[condition]);
    solver.add_clause(&[condition]);
    check_query(&mut solver, &cnf, &[!x, then_lit], false, "ite incremental");
}

#[test]
fn congruence_rewrites_degenerate_gates_with_proofs_and_incrementality() {
    fn and(cnf: &mut Cnf, next: &mut u32, a: Lit, b: Lit) -> Lit {
        let y = Var::from_index(*next).positive();
        *next += 1;
        for clause in [vec![!y, a], vec![!y, b], vec![y, !a, !b]] {
            cnf.add_clause(&clause);
        }
        y
    }
    fn xor(cnf: &mut Cnf, next: &mut u32, a: Lit, b: Lit) -> Lit {
        let y = Var::from_index(*next).positive();
        *next += 1;
        for clause in [[a, b, !y], [a, !b, y], [!a, b, y], [!a, !b, !y]] {
            cnf.add_clause(&clause);
        }
        y
    }
    fn ite(cnf: &mut Cnf, next: &mut u32, c: Lit, t: Lit, e: Lit) -> Lit {
        let y = Var::from_index(*next).positive();
        *next += 1;
        for clause in [[!c, !t, y], [!c, t, !y], [c, !e, y], [c, e, !y]] {
            cnf.add_clause(&clause);
        }
        y
    }
    let config = Config { congruence: true, subsume: false, ..Config::baseline() };
    for mode in 0..10 {
        let mut cnf = Cnf::new();
        let [a, b, c, witness] = [0, 1, 2, 3].map(|i| Var::from_index(i).positive());
        let mut next = 4;
        let x = and(&mut cnf, &mut next, a, b);
        let y = and(&mut cnf, &mut next, b, a);
        let branch = if mode % 2 == 0 { y } else { !y };
        let (actual, expected) = match mode {
            0..=1 => (and(&mut cnf, &mut next, x, branch), (mode == 0).then_some(x)),
            2..=3 => (xor(&mut cnf, &mut next, x, branch), None),
            4..=5 => {
                let actual = ite(&mut cnf, &mut next, c, x, branch);
                let expected = if mode == 4 { x } else { !xor(&mut cnf, &mut next, c, x) };
                (actual, Some(expected))
            }
            6..=7 => {
                let actual = ite(&mut cnf, &mut next, x, branch, c);
                let expected =
                    if mode == 6 { !and(&mut cnf, &mut next, !x, !c) } else { and(&mut cnf, &mut next, !x, c) };
                (actual, Some(expected))
            }
            _ => {
                let actual = ite(&mut cnf, &mut next, x, c, branch);
                let expected =
                    if mode == 8 { and(&mut cnf, &mut next, x, c) } else { !and(&mut cnf, &mut next, x, !c) };
                (actual, Some(expected))
            }
        };
        let mut incremental = Solver::new(config.clone());
        incremental.add_cnf(&cnf);
        check_query(&mut incremental, &cnf, &[], false, "degenerate initial");
        for assumption in [x, !x, y, !y] {
            check_query(&mut incremental, &cnf, &[assumption], false, "degenerate assumption");
        }
        cnf.add_clause(&[c, witness]);
        incremental.add_clause(&[c, witness]);
        check_query(&mut incremental, &cnf, &[!c], false, "degenerate later clause");
        if let Some(expected) = expected {
            cnf.add_clause(&[actual, expected]);
            cnf.add_clause(&[!actual, !expected]);
        } else {
            let forced = if mode == 3 { !actual } else { actual };
            cnf.add_clause(&[forced, witness]);
            cnf.add_clause(&[forced, !witness]);
        }
        let (status, stats) = solve_certified(&cnf, &config, Some(false));
        assert_eq!(status, Status::Unsat, "mode {mode}");
        assert!(stats.congruence_merges > 0, "mode {mode}");
    }
}

#[test]
fn substitution_preserves_incremental_assumptions_and_models() {
    let mut solver = Solver::new(Config { substitute: true, subsume: false, ..Config::baseline() });
    let x = Var::from_index(0).positive();
    let y = Var::from_index(1).positive();
    let z = Var::from_index(2).positive();
    solver.add_clause(&[!x, y]);
    solver.add_clause(&[x, !y]);
    assert_eq!(solver.solve(), Status::Sat);
    assert!(solver.stats().substituted_vars > 0);
    assert_eq!(solver.model_value(x), solver.model_value(y));
    solver.add_clause(&[y, z]);
    assert_eq!(solver.solve_with_assumptions(&[!y]), Status::Sat);
    assert_eq!(solver.model_value(x), Some(false));
    assert_eq!(solver.model_value(y), Some(false));
    assert_eq!(solver.model_value(z), Some(true));
    assert_eq!(solver.solve_with_assumptions(&[!y, !z]), Status::Unsat);
    assert!(solver.failed_assumptions().contains(&!y));
    assert!(solver.failed_assumptions().contains(&!z));
    assert_eq!(solver.solve_with_assumptions(&[y]), Status::Sat);
    assert_eq!(solver.model_value(x), Some(true));
}

#[test]
fn swept_equivalence_supports_incremental_clauses_and_original_assumptions() {
    let mut solver =
        Solver::new(Config { sweep: true, subsume: false, sweep_min_effort: 1_000_000, ..Config::baseline() });
    let x = Var::from_index(0).positive();
    let y = Var::from_index(1).positive();
    let z = Var::from_index(2).positive();
    let w = Var::from_index(3).positive();
    let mut cnf = Cnf::with_vars(4);
    solver.ensure_vars(4);
    for clause in [[!x, y, z], [!x, y, !z], [x, !y, z], [x, !y, !z]] {
        cnf.add_clause(&clause);
        solver.add_clause(&clause);
    }
    assert_eq!(solver.solve(), Status::Sat);
    assert!(solver.stats().sweep_substituted_vars > 0);
    check_model(&cnf, &solver.model().unwrap()).unwrap();
    cnf.add_clause(&[y, w]);
    solver.add_clause(&[y, w]);
    assert_eq!(solver.solve_with_assumptions(&[!x]), Status::Sat);
    check_model(&cnf, &solver.model().unwrap()).unwrap();
    assert_eq!(solver.model_value(y), Some(false));
    assert_eq!(solver.model_value(w), Some(true));
    assert_eq!(solver.solve_with_assumptions(&[!y, !w]), Status::Unsat);
    assert!(solver.failed_assumptions().contains(&!y));
    assert!(solver.failed_assumptions().contains(&!w));
    assert_eq!(solver.solve_with_assumptions(&[y]), Status::Sat);
    check_model(&cnf, &solver.model().unwrap()).unwrap();
}

fn kissat_reduce() -> Config {
    Config {
        reduce_kissat_used: true,
        reduce_sqrt_interval: true,
        reduce_base: 2,
        reduce_fraction_growth: true,
        ..Config::default()
    }
}

#[test]
fn kissat_reduction_runs_on_small_formulas() {
    // Guards `kissat-reduce`: the random tests must actually reduce and delete learnt clauses.
    let mut rng = Rng::new(78);
    let mut total = Stats::default();
    for _ in 0..20 {
        let cnf = generate::random_ksat(&mut rng, 40, 170, 3).unwrap();
        let (_, stats) = solve_certified(&cnf, &kissat_reduce(), None);
        total.reductions += stats.reductions;
        total.deleted_learnts += stats.deleted_learnts;
    }
    assert!(total.reductions >= 40 && total.deleted_learnts > 0, "{total}");
}

#[test]
fn phase_machinery_runs_on_small_formulas() {
    // Guards the stress configuration above: if its thresholds drift, the random
    // tests silently stop covering mode switches, rephasing and walking.
    let mut rng = Rng::new(77);
    let mut total = Stats::default();
    for _ in 0..20 {
        let cnf = generate::random_ksat(&mut rng, 40, 170, 3).unwrap();
        let (_, stats) = solve_certified(&cnf, &switch_walk(), None);
        total.mode_switches += stats.mode_switches;
        total.rephase_original += stats.rephase_original;
        total.rephase_inverted += stats.rephase_inverted;
        total.rephase_best += stats.rephase_best;
        total.rephase_walk += stats.rephase_walk;
        total.walk_flips += stats.walk_flips;
        total.walks_skipped += stats.walks_skipped;
    }
    assert!(total.mode_switches > 0, "{total}");
    assert!(total.rephase_original > 0 && total.rephase_inverted > 0 && total.rephase_best > 0, "{total}");
    assert!(total.rephase_walk > total.walks_skipped && total.walk_flips > 0, "{total}");
}

#[test]
fn kissat_phase_rules_run_on_small_formulas() {
    // The configuration `switch-walk-kissat-phases` must reach a constant-phase focused
    // interval of each polarity (mode switches 2 and 6) and real walks in stable mode.
    let config = Config {
        rephase_stable_only: true,
        focused_phase_cycle: true,
        walk_from_decision_phases: true,
        ..switch_walk()
    };
    let mut rng = Rng::new(78);
    let mut most_switches = 0;
    let mut total = Stats::default();
    for _ in 0..20 {
        let cnf = generate::random_ksat(&mut rng, 60, 256, 3).unwrap();
        let (_, stats) = solve_certified(&cnf, &config, None);
        most_switches = most_switches.max(stats.mode_switches);
        total.rephase_walk += stats.rephase_walk;
        total.walks_skipped += stats.walks_skipped;
        total.walk_flips += stats.walk_flips;
        total.walk_improvements += stats.walk_improvements;
    }
    assert!(most_switches >= 7, "most mode switches in one solve: {most_switches}");
    assert!(total.rephase_walk > total.walks_skipped && total.walk_flips > 0, "{total}");
    assert!(total.walk_improvements > 0, "{total}");
}
#[test]
fn subsumption_runs_on_generated_redundancy() {
    let mut rng = Rng::new(1701);
    let mut subsumed = 0;
    let mut strengthened = 0;
    for _ in 0..20 {
        let mut cnf = generate::random_ksat(&mut rng, 12, 30, 3).unwrap();
        let clauses: Vec<_> = cnf.clauses().take(10).map(|clause| clause.to_vec()).collect();
        for clause in &clauses {
            cnf.add_clause(clause);
            let mut resolvent = clause.clone();
            resolvent[0] = !resolvent[0];
            cnf.add_clause(&resolvent);
        }
        let (_, stats) = solve_certified(&cnf, &Config::baseline(), None);
        subsumed += stats.subsumed;
        strengthened += stats.strengthened;
    }
    assert!(subsumed > 0);
    assert!(strengthened > 0);
}

#[test]
fn vivification_shortens_generated_clauses() {
    let mut rng = Rng::new(77);
    let mut shortened = 0;
    for _ in 0..20 {
        let cnf = generate::random_ksat(&mut rng, 40, 170, 3).unwrap();
        let (_, stats) = solve_certified(&cnf, &vivify_stress(), None);
        shortened += stats.vivify_shortened;
    }
    assert!(shortened > 0, "vivification did not shorten any clauses");
}

#[test]
fn random_small_formulas_match_brute_force() {
    let mut rng = Rng::new(2024);
    let (mut sat, mut unsat) = (0, 0);
    for round in 0..1500 {
        let n = 1 + rng.below(12) as u32;
        let m = rng.below(u64::from(6 * n) + 1) as usize;
        let max_len = 1 + rng.below(5) as usize;
        let cnf = generate::messy(&mut rng, n, m, max_len);
        let expected = brute_force(&cnf).is_some();
        for (name, config) in configs() {
            let status = std::panic::catch_unwind(|| solve_and_certify(&cnf, &config, Some(expected)))
                .unwrap_or_else(|_| panic!("round {round}, config {name}"));
            assert_eq!(status == Status::Sat, expected);
        }
        if expected { sat += 1 } else { unsat += 1 }
    }
    // The generator must produce a useful mix, or the test proves little.
    assert!(sat > 300 && unsat > 300, "sat {sat}, unsat {unsat}");
}

#[test]
fn hard_combinatorial_families_have_valid_proofs() {
    let mut rng = Rng::new(5);
    let mut cases = vec![generate::pigeonhole(5, 4), generate::pigeonhole(6, 5)];
    for _ in 0..4 {
        cases.push(generate::tseitin(&mut rng, 10, 5, false).unwrap());
    }
    for cnf in &cases {
        for (_, config) in configs() {
            assert_eq!(solve_and_certify(cnf, &config, Some(false)), Status::Unsat);
        }
    }
    for _ in 0..4 {
        let cnf = generate::tseitin(&mut rng, 10, 5, true).unwrap();
        assert_eq!(solve_and_certify(&cnf, &Config::default(), Some(true)), Status::Sat);
    }
}

fn random_assumptions(rng: &mut Rng, num_vars: u32, max: u64) -> Vec<Lit> {
    (0..rng.below(max + 1)).map(|_| Var::from_index(rng.below(u64::from(num_vars)) as u32).lit(rng.bool())).collect()
}

/// Checks one assumption query against the oracle, including the failed set.
/// `Unknown` is acceptable only when a conflict limit was set.
fn check_query(solver: &mut Solver, cnf: &Cnf, assumptions: &[Lit], limited: bool, context: &str) {
    let status = solver.solve_with_assumptions(assumptions);
    let expected = brute_force_under(cnf, assumptions);
    match status {
        Status::Sat => {
            assert!(expected.is_some(), "{context}: SAT claimed, oracle UNSAT");
            let model = solver.model().unwrap();
            check_model(cnf, &model).unwrap_or_else(|e| panic!("{context}: {e}"));
            for &a in assumptions {
                assert_eq!(model.lit_value(a), Some(true), "{context}: assumption {a} violated");
            }
        }
        Status::Unsat => {
            assert!(expected.is_none(), "{context}: UNSAT claimed, oracle SAT");
            let failed = solver.failed_assumptions();
            for f in failed {
                assert!(assumptions.contains(f), "{context}: failed literal {f} is not an assumption");
            }
            assert!(brute_force_under(cnf, failed).is_none(), "{context}: failed set {failed:?} is satisfiable");
        }
        Status::Unknown => {
            assert!(limited, "{context}: unknown without limits");
            assert!(solver.model().is_none(), "{context}: model after unknown");
        }
    }
}

#[test]
fn incremental_assumption_sessions_match_brute_force() {
    let mut rng = Rng::new(77);
    for session in 0..300 {
        let n = 2 + rng.below(11) as u32;
        let (_, config) = configs().swap_remove(rng.below(configs().len() as u64) as usize);
        let mut solver = Solver::new(config);
        let mut cnf = Cnf::with_vars(n);
        solver.ensure_vars(n);
        for step in 0..12 {
            // Grow the permanent formula a little, then query under fresh assumptions.
            let count = rng.below(u64::from(n)) as usize;
            let extra = generate::messy(&mut rng, n, count, 4);
            for clause in extra.clauses() {
                cnf.add_clause(clause);
                solver.add_clause(clause);
            }
            for query in 0..3 {
                // Sometimes many (repeated) assumptions, so empty decision levels
                // outnumber variables; sometimes a tiny conflict budget, so the
                // next additions and queries start from an interrupted search.
                let max = if rng.chance(0.2) { u64::from(3 * n) } else { 4 };
                let assumptions = random_assumptions(&mut rng, n, max);
                let limit = rng.chance(0.25).then(|| rng.below(3));
                solver.set_conflict_limit(limit);
                let context = format!("session {session} step {step} query {query}");
                check_query(&mut solver, &cnf, &assumptions, limit.is_some(), &context);
            }
            solver.set_conflict_limit(None);
        }
    }
}

#[test]
fn lucky_incremental_sessions_with_assumptions() {
    let mut rng = Rng::new(0x1ac7);
    let mut lucky_models = 0;
    for _ in 0..100 {
        let n = 2 + rng.below(7) as u32;
        let mut solver = Solver::new(Config { lucky: true, ..Config::baseline() });
        let mut cnf = Cnf::with_vars(n);
        solver.ensure_vars(n);
        for _ in 0..8 {
            let count = rng.below(3) as usize;
            let extra = generate::messy(&mut rng, n, count, 3);
            for clause in extra.clauses() {
                cnf.add_clause(clause);
                solver.add_clause(clause);
            }
            check_query(&mut solver, &cnf, &[], false, "lucky incremental");
            let assumptions = random_assumptions(&mut rng, n, 4);
            check_query(&mut solver, &cnf, &assumptions, false, "lucky assumptions");
        }
        lucky_models += solver.stats().lucky_success.iter().sum::<u64>();
    }
    assert!(lucky_models > 0);
}

#[test]
fn elimination_incremental_random_sessions() {
    let mut rng = Rng::new(0xb0e);
    let mut restored = 0;
    let mut eliminated = 0;
    for session in 0..150 {
        let n = 3 + rng.below(7) as u32;
        let mut solver = Solver::new(Config {
            eliminate: true,
            eliminate_int: 1,
            eliminate_min_effort: 1_000_000,
            substitute: session % 2 == 0,
            probe: session % 2 == 0,
            restart: RestartPolicy::Luby { unit: 1 },
            inprocess_int: 1,
            subsume: false,
            ..Config::baseline()
        });
        let mut baseline = Solver::new(Config { subsume: false, ..Config::baseline() });
        let mut cnf = Cnf::with_vars(n);
        solver.ensure_vars(n);
        baseline.ensure_vars(n);
        for _step in 0..10 {
            let count = 1 + rng.below(3) as usize;
            let extra = generate::messy(&mut rng, n, count, 4);
            for clause in extra.clauses() {
                cnf.add_clause(clause);
                solver.add_clause(clause);
                baseline.add_clause(clause);
            }
            check_query(&mut solver, &cnf, &[], false, "unconditional query");
            assert_eq!(baseline.solve(), if solver.model().is_some() { Status::Sat } else { Status::Unsat });
            let assumptions = random_assumptions(&mut rng, n, 4);
            check_query(&mut solver, &cnf, &assumptions, false, "incremental query");
            assert_eq!(
                baseline.solve_with_assumptions(&assumptions),
                if solver.model().is_some() { Status::Sat } else { Status::Unsat }
            );
        }
        restored += solver.stats().eliminate_restored;
        eliminated += solver.stats().eliminated_vars;
    }
    assert!(eliminated > 0);
    assert!(restored > 0);
}

#[test]
fn factor_incremental_user_variables_and_assumptions() {
    for (eliminate, probe, substitute, sweep) in [
        (false, false, false, false),
        (true, false, false, false),
        (false, true, true, false),
        (false, false, false, true),
        (true, true, true, true),
    ] {
        let mut solver = Solver::new(Config {
            factor: true,
            eliminate,
            probe,
            substitute,
            sweep,
            eager_subsume: eliminate && probe && substitute && sweep,
            focused_vmtf: eliminate && probe && substitute && sweep,
            kissat_restarts: eliminate && probe && substitute && sweep,
            subsume: false,
            ..Config::baseline()
        });
        let mut cnf = Cnf::with_vars(6);
        for a in 0..3 {
            for b in 3..6 {
                let clause = [Var::from_index(a).positive(), Var::from_index(b).positive()];
                cnf.add_clause(&clause);
                solver.add_clause(&clause);
            }
        }
        check_query(&mut solver, &cnf, &[], false, "factor initial");
        assert!(solver.stats().factor_variables > 0);
        assert_eq!(solver.num_vars(), 6);
        let new = solver.new_var();
        assert_eq!(new.index(), 6);
        for clause in [[new.positive(), Var::from_index(0).negative()], [new.negative(), Var::from_index(3).negative()]]
        {
            cnf.add_clause(&clause);
            solver.add_clause(&clause);
        }
        for a in [new.positive(), new.negative()] {
            for b in [Var::from_index(0).positive(), Var::from_index(0).negative()] {
                check_query(&mut solver, &cnf, &[a, b], false, "factor incremental");
            }
        }
        let exported = solver.simplified_cnf();
        assert!(exported.num_vars() >= solver.num_vars());
    }
}

#[test]
fn factor_after_substitution_deduplicates_incrementally() {
    let mut cnf = Cnf::with_vars(6);
    let x = Var::from_index(0);
    let y = Var::from_index(1);
    let z = Var::from_index(2);
    cnf.add_clause(&[x.negative(), y.positive()]);
    cnf.add_clause(&[x.positive(), y.negative()]);
    for index in 3..6 {
        let other = Var::from_index(index).positive();
        for factor in [x, y, z] {
            cnf.add_clause(&[factor.positive(), other]);
        }
    }
    let mut solver =
        Solver::new(Config { factor: true, probe: true, substitute: true, subsume: false, ..Config::baseline() });
    solver.add_cnf(&cnf);
    assert_eq!(solver.preprocess(), None);
    assert_eq!(solver.stats().substituted_vars, 1);
    assert!(solver.stats().factor_variables > 0);
    assert!(solver.stats().factor_clauses_removed >= 4);
    check_query(&mut solver, &cnf, &[], false, "substitute before factor");
    let new = solver.new_var();
    for clause in [[new.positive(), x.negative()], [new.negative(), z.negative()]] {
        cnf.add_clause(&clause);
        solver.add_clause(&clause);
    }
    for a in [x.positive(), x.negative()] {
        for b in [new.positive(), new.negative()] {
            check_query(&mut solver, &cnf, &[a, b], false, "substitute factor incremental");
        }
    }
}

#[test]
fn factor_overlapping_matrices_incremental_sessions() {
    let mut cnf = Cnf::with_vars(9);
    for a in 0..3 {
        for b in 3..6 {
            cnf.add_clause(&[Var::from_index(a).positive(), Var::from_index(b).positive()]);
        }
    }
    // Duplicate matching rows in opposite input order must not count twice.
    cnf.add_clause(&[Var::from_index(3).positive(), Var::from_index(0).positive()]);
    for a in 3..6 {
        for b in 6..9 {
            cnf.add_clause(&[Var::from_index(a).negative(), Var::from_index(b).negative()]);
        }
    }
    for (eliminate, sweep) in [(false, false), (true, true)] {
        let mut solver = Solver::new(Config { factor: true, eliminate, sweep, subsume: false, ..Config::baseline() });
        solver.add_cnf(&cnf);
        let mut incremental = cnf.clone();
        check_query(&mut solver, &incremental, &[], false, "overlapping matrices");
        assert!(solver.stats().factor_variables >= 2);
        let new = solver.new_var();
        let clauses =
            [[new.positive(), Var::from_index(3).negative()], [new.negative(), Var::from_index(6).positive()]];
        for clause in clauses {
            incremental.add_clause(&clause);
            solver.add_clause(&clause);
        }
        for a in [new.positive(), new.negative()] {
            for b in [Var::from_index(3).positive(), Var::from_index(3).negative()] {
                check_query(&mut solver, &incremental, &[a, b], false, "overlapping matrices incremental");
            }
        }
    }
}

#[test]
fn factor_random_formulas_match_brute_force() {
    let mut rng = Rng::new(0xfac7);
    let mut factored_refutations = 0;
    for case in 0..200 {
        let extra = generate::messy(&mut rng, 8, 1 + (case % 18), 4);
        let mut cnf = Cnf::with_vars(8);
        for a in 0..3 {
            for b in 3..6 {
                cnf.add_clause(&[Var::from_index(a).positive(), Var::from_index(b).positive()]);
            }
        }
        for clause in extra.clauses() {
            cnf.add_clause(clause);
        }
        let expected = brute_force(&cnf).is_some();
        for (eliminate, probe, substitute, sweep) in [
            (false, false, false, false),
            (true, false, false, false),
            (false, true, true, false),
            (false, false, false, true),
            (true, true, true, true),
        ] {
            let config = Config {
                factor: true,
                eliminate,
                probe,
                substitute,
                sweep,
                eager_subsume: eliminate && probe && substitute && sweep,
                focused_vmtf: eliminate && probe && substitute && sweep,
                kissat_restarts: eliminate && probe && substitute && sweep,
                subsume: false,
                ..Config::baseline()
            };
            // Checks the model, or the proof including factoring's RAT definitions.
            let (status, stats) = solve_certified(&cnf, &config, Some(expected));
            if status == Status::Unsat && stats.factor_variables > 0 {
                factored_refutations += 1;
            }
        }
    }
    assert!(factored_refutations > 0, "no refutation exercised factoring proofs");
}

/// Proof lane for factoring. The formula is unsatisfiable only through the
/// factored grid, and excluding one side of the grid needs a case split, so the
/// definitions of the fresh variable are not RUP: the independent checker has
/// to accept them as RAT, and the refutation uses the clauses that mention it.
#[test]
fn factoring_refutations_have_checked_rat_proofs() {
    let mut rng = Rng::new(0xfac8);
    let mut factored_runs = 0;
    let mut rat_runs = 0;
    let mut runs = 0;
    for case in 0..120 {
        // (a0 & a1 & a2) | (b3 & b4 & b5) as a 3 x 3 grid. The a side is excluded
        // by one clause, the b side only after resolving on x6 and x7.
        let var = |index: u32| Var::from_index(index);
        let mut cnf = Cnf::with_vars(9);
        for a in 0..3 {
            for b in 3..6 {
                cnf.add_clause(&[var(a).positive(), var(b).positive()]);
            }
        }
        cnf.add_clause(&[var(0).negative(), var(1).negative(), var(2).negative()]);
        for (x6, x7) in [(true, true), (true, false), (false, true), (false, false)] {
            cnf.add_clause(&[var(3).negative(), var(4).negative(), var(5).negative(), var(6).lit(x6), var(7).lit(x7)]);
        }
        for clause in generate::messy(&mut rng, 9, case % 6, 4).clauses() {
            cnf.add_clause(clause);
        }
        for (eliminate, probe, substitute, sweep) in [
            (false, false, false, false),
            (true, false, false, false),
            (false, true, true, false),
            (false, false, false, true),
            (true, true, true, true),
        ] {
            let config =
                Config { factor: true, eliminate, probe, substitute, sweep, subsume: false, ..Config::baseline() };
            let buf = SharedBuf::default();
            let mut solver = Solver::new(config);
            solver.set_proof(Box::new(buf.clone()), ProofFormat::Text);
            solver.add_cnf(&cnf);
            assert_eq!(solver.solve(), Status::Unsat, "case {case}");
            solver.finish_proof().unwrap();
            let proof = buf.text();
            let checked =
                check_drat(&cnf, &proof).unwrap_or_else(|e| panic!("bad proof ({e}) for\n{cnf:?}\nproof:\n{proof}"));
            runs += 1;
            factored_runs += usize::from(solver.stats().factor_variables > 0);
            rat_runs += usize::from(checked.rat_lemmas > 0);
            if case == 0 && !(eliminate || probe || substitute || sweep) {
                // The plain fixture: factoring fires and its proof is not RUP-only.
                assert!(solver.stats().factor_variables > 0);
                assert!(checked.rat_lemmas > 0);
                assert!(check_drup(&cnf, &proof).is_err());
            }
        }
    }
    // Deterministic generator: 140 of the 600 refutations contain RAT lemmas.
    assert!(rat_runs >= 100, "RAT lemmas were needed in only {rat_runs} of {runs} refutations");
    assert!(factored_runs >= rat_runs);
}

#[test]
fn scrambled_formulas_agree() {
    let mut rng = Rng::new(99);
    for _ in 0..40 {
        let n = 60 + rng.below(60) as u32;
        let cnf = generate::random_ksat(&mut rng, n, (f64::from(n) * 4.26) as usize, 3).unwrap();
        let base = solve_and_certify(&cnf, &Config::baseline(), None);
        for _ in 0..3 {
            let (scrambled, _) = scramble(&mut rng, &cnf);
            assert_eq!(solve_and_certify(&scrambled, &Config::default(), None), base);
        }
    }
}

#[test]
fn conflict_limit_yields_unknown_and_solver_stays_usable() {
    let cnf = generate::pigeonhole(8, 7);
    let mut solver = Solver::default();
    solver.add_cnf(&cnf);
    solver.set_conflict_limit(Some(10));
    assert_eq!(solver.solve(), Status::Unknown);
    assert!(solver.model().is_none());
    solver.set_conflict_limit(None);
    assert_eq!(solver.solve(), Status::Unsat);
}
