//! Contextual GF(2) implications and incremental, unprojected linear bases.

use sat_smt::proof::{
    DerivationEvent, EvidenceResult, ExpressionEvent, OriginExprId, ProofError, ProofNodeId, ProofProfile, ProofQuery,
    ProofResult, ProofSink, QueryId, Unsupported,
};
use sat_smt::{BvVal, Config, Kind, Reason, SolveResult, Solver, Term};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

fn solver() -> Solver {
    Solver::with_config(Config {
        exhaustive_limit: 0,
        prop_steps: 0,
        eliminate_unconstrained: false,
        ..Config::default()
    })
}

fn pin(s: &mut Solver, x: Term, value: u64) -> Term {
    let width = s.width(x);
    let c = s.bv_u64(value, width);
    s.eq(x, c)
}

fn checked(s: &mut Solver, assumptions: &[Term]) -> sat_smt::Model {
    let result = s.check_sat_assuming(assumptions);
    let SolveResult::Sat(model) = result else { panic!("expected model, got {result:?}: {:?}", s.stats()) };
    for &t in s.assertions().iter().chain(assumptions) {
        assert_eq!(model.eval_bool(s, t), Some(true), "original assertion {t:?}");
    }
    model
}

// Neither side of either premise is an isolated variable. The two rows
// together, but neither alone, determine x XOR z.
fn chain(s: &mut Solver) -> ([Term; 2], Term) {
    let [x, y, z] = ["x", "y", "z"].map(|name| s.declare_bv(name, 8));
    let xy = s.bvxor(x, y);
    let yz = s.bvxor(y, z);
    let xz = s.bvxor(x, z);
    let premises = [pin(s, xy, 0x53), pin(s, yz, 0x89)];
    for &t in &premises {
        assert_eq!(s.kind(t), Kind::Eq);
        assert!(s.args(t).iter().all(|&a| !s.is_var(a)));
    }
    (premises, xz)
}

const EXPECTED: u64 = 0x53 ^ 0x89;

#[test]
fn only_the_goal_component_is_factored_and_all_bits_must_follow() {
    for family in [false, true] {
        let mut s = solver();
        let (premises, xz) = chain(&mut s);
        for p in premises {
            s.assert(p);
        }
        let [a, b, c] = ["a", "b", "c"].map(|name| s.declare_bv(name, 64));
        let ab = s.bvult(a, b);
        let bc = s.bvult(b, c);
        let ac = s.bvxor(a, c);
        // Even the same RHS does not make this a connected equation. Including
        // it in the matrix would exceed both the row and column limits.
        let extra = pin(&mut s, ac, 0x53);
        let left = s.declare_array("left", 64, 8);
        let right = s.declare_array("right", 64, 8);
        let arrays = s.eq(left, right);
        for p in [ab, bc, extra, arrays] {
            s.assert(p);
        }
        let goal = pin(&mut s, xz, EXPECTED);
        let miter = s.not(goal);
        s.update_config(|cfg| {
            cfg.gate_limit = 0;
            let gf = &mut cfg.linear.as_mut().unwrap().gf2;
            gf.max_rows = 16;
            gf.max_cols = 24;
        });
        if family {
            s.begin_family();
        }
        if family {
            // Warm the family base so the tick boundary measures the same
            // probe path as the subsequent check (base bounds run once).
            assert!(matches!(s.check_sat_assuming(&[miter]), SolveResult::Unsat(_)));
        }
        let expected_unsat = if family { 2 } else { 1 };
        assert!(matches!(s.check_sat_assuming(&[miter]), SolveResult::Unsat(_)));
        assert_eq!((s.stats().linear_unsat, s.stats().linear_rounds), (expected_unsat, 0));
        assert!(s.stats().linear_row_ops > 0);
        assert_eq!((s.stats().sat_calls, s.stats().conflicts, s.stats().gates), (0, 0, 0));
        let spent = s.last_check_telemetry().linear_work;
        s.set_tick_limit(Some(spent - 1));
        assert!(matches!(s.check_sat_assuming(&[miter]), SolveResult::Unknown(Reason::TickLimit)));
        assert_eq!(s.last_check_telemetry().linear_work, spent - 1);
        s.set_tick_limit(None);
        s.update_config(|cfg| cfg.linear.as_mut().unwrap().gf2.max_rows = 15);
        assert!(matches!(s.check_sat_assuming(&[miter]), SolveResult::Unknown(Reason::GateLimit)));
        assert_eq!(s.stats().linear_unsat, expected_unsat);
    }
}

#[test]
fn oversized_first_probe_cannot_hide_a_base_only_demand() {
    let mut s = solver();
    s.update_config(|cfg| cfg.gate_limit = 0);
    let (premises, xz) = chain(&mut s);
    let goal = pin(&mut s, xz, EXPECTED);
    let bad = s.not(goal);
    for root in [premises[0], premises[1], bad] {
        s.assert(root);
    }
    let unrelated = s.declare_bool("unrelated");
    s.begin_family();
    // The suffix alone exceeds the 4096-node demand allowance. Its budget
    // must not suppress the immutable prefix on this or a later empty check.
    assert!(matches!(s.check_sat_assuming(&[unrelated; 4097]), SolveResult::Unsat(_)));
    assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
    assert_eq!((s.stats().linear_unsat, s.stats().sat_calls), (2, 0));
}

#[test]
fn closed_mixed_base_recovers_untouched_words_without_search() {
    let mut s = solver();
    s.update_config(|cfg| cfg.gate_limit = 0);
    let [x, y, z] = ["x", "y", "z"].map(|name| s.declare_bv(name, 8));
    let three = s.bv_u64(3, 8);
    let triple = s.bvmul(three, x);
    let parity = s.bvxor(x, y);
    let independent = pin(&mut s, z, 42);
    for root in [pin(&mut s, triple, 9), pin(&mut s, parity, 5)] {
        s.assert(root);
    }
    s.begin_family();
    for probe in [&[][..], &[independent][..], &[][..]] {
        let model = checked(&mut s, probe);
        assert_eq!(model.eval_bv(&s, x), Some(BvVal::from_u64(3, 8)));
        assert_eq!(model.eval_bv(&s, y), Some(BvVal::from_u64(6, 8)));
        s.reset_engine();
    }
    assert_eq!(s.stats().linear_basis_builds, 1);
    // Using the base closure does not require a second exchange round.
    s.update_config(|cfg| cfg.linear.as_mut().unwrap().max_rounds = 1);
    checked(&mut s, &[]);
    assert_eq!((s.stats().linear_sat, s.stats().sat_calls, s.stats().gates), (4, 0, 0));
}

#[test]
fn mixed_recovery_gives_original_rows_priority_even_at_a_one_round_horizon() {
    for (rhs, cap) in [(3, 16), (5, 32)] {
        let mut s = solver();
        s.update_config(|cfg| {
            cfg.gate_limit = 0;
            let linear = cfg.linear.as_mut().unwrap();
            linear.max_rounds = 1;
            linear.gf2.max_rows = cap;
        });
        let [x, y] = ["x", "y"].map(|name| s.declare_bv(name, 8));
        let three = s.bv_u64(3, 8);
        let triple = s.bvmul(three, x);
        let parity = s.bvxor(x, y);
        for row in [pin(&mut s, triple, 9), pin(&mut s, parity, rhs)] {
            s.assert(row);
        }
        let good = pin(&mut s, y, rhs ^ 3);
        let bad = pin(&mut s, y, if rhs == 3 { 1 } else { 0 });
        let wrong_x = pin(&mut s, x, 4);
        s.begin_family();
        // The checked model may use the known boundary value of x, but
        // the original sixteen rows must fit before any optional import.
        let model = checked(&mut s, &[]);
        assert_eq!(model.eval_bv(&s, x), Some(BvVal::from_u64(3, 8)));
        assert_eq!(model.eval_bv(&s, y), Some(BvVal::from_u64(rhs ^ 3, 8)));
        assert_eq!(s.stats().linear_sat, 1);

        // A touching pin adds eight input rows. Check both direct outcomes
        // at exact capacity, then a contradiction needing the x=3 import.
        s.update_config(|cfg| cfg.linear.as_mut().unwrap().gf2.max_rows = 24);
        assert!(matches!(s.check_sat_assuming(&[wrong_x]), SolveResult::Unsat(_)));
        s.reset_engine();
        checked(&mut s, &[good]);
        s.update_config(|cfg| cfg.linear.as_mut().unwrap().gf2.max_rows = 32);
        assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Unsat(_)));
        s.update_config(|cfg| cfg.linear.as_mut().unwrap().gf2.max_rows = 16);
        let model = checked(&mut s, &[]);
        assert_eq!(model.eval_bv(&s, y), Some(BvVal::from_u64(rhs ^ 3, 8)));
        assert_eq!((s.stats().linear_unsat, s.stats().sat_calls, s.stats().gates), (2, 0, 0));

        // Without room for the import, a failed candidate is not a verdict.
        // Check the opposite outcome through the residual solver as well.
        s.update_config(|cfg| {
            cfg.linear.as_mut().unwrap().gf2.max_rows = 24;
            cfg.gate_limit = Config::default().gate_limit;
        });
        assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Unsat(_)));
        assert!(s.last_check_telemetry().cdcl_calls > 0);
        s.update_config(|cfg| cfg.linear.as_mut().unwrap().gf2.max_rows = 15);
        checked(&mut s, &[]);
        assert!(s.last_check_telemetry().cdcl_calls > 0);
    }
}

#[test]
fn uncached_visit_cap_declines_before_debiting_the_exhaustive_budget() {
    let mut s = solver();
    s.update_config(|cfg| {
        let linear = cfg.linear.as_mut().unwrap();
        linear.max_work = 0;
        linear.modular.max_visits = 16;
        cfg.exhaustive_limit = 512;
        cfg.gate_limit = 0;
    });
    let [x, u, v] = ["x", "u", "v"].map(|name| s.declare_bv(name, 3));
    let three = s.bv_u64(3, 3);
    let triple = s.bvmul(three, x);
    let root = pin(&mut s, triple, 1);
    let residual = s.bvult(u, v);
    let reverse = s.bvult(v, u);
    let impossible = s.and2(residual, reverse);
    let wrong = pin(&mut s, x, 2);
    s.assert(root);
    s.begin_family();
    checked(&mut s, &[]);
    let cost = s.last_check_telemetry().linear_work;
    assert!(cost > 0);

    // One prefix root plus sixteen probe roots cannot even enter the
    // extractor. Decline locally, leaving the last check tick untouched.
    s.set_tick_limit(Some(cost + 1));
    let mut probes = [residual; 16];
    let model = checked(&mut s, &probes);
    assert_eq!(model.eval_bv(&s, x), Some(BvVal::from_u64(3, 3)));
    assert_eq!(s.last_check_telemetry().linear_work, cost);
    assert_eq!(s.last_check_telemetry().exhaustive_points, 512);
    probes[0] = reverse;
    assert!(matches!(s.check_sat_assuming(&probes), SolveResult::Unsat(_)));
    assert!(s.last_check_telemetry().bounds_discharged > 0);
    assert_eq!(s.last_check_telemetry().exhaustive_points, 0);

    // Equality with the limit is allowed. A nested conjunction that would
    // exceed it is declined before charging its children.
    s.set_tick_limit(Some(cost + 15));
    let mut exact = [residual; 15];
    checked(&mut s, &exact);
    assert_eq!(s.last_check_telemetry().linear_work, cost + 15);
    exact[0] = impossible;
    assert!(matches!(s.check_sat_assuming(&exact), SolveResult::Unsat(_)));
    assert!(s.last_check_telemetry().bounds_discharged > 0);
    assert_eq!(s.last_check_telemetry().exhaustive_points, 0);

    let cancel = Arc::new(AtomicBool::new(true));
    s.set_terminate_flag(cancel.clone());
    assert!(
        matches!(s.check_sat_assuming(&probes), SolveResult::Unknown(Reason::Incomplete(why)) if why == "cancelled")
    );
    cancel.store(false, Ordering::Relaxed);
    s.set_tick_limit(None);
    s.set_exhaustive_limit(0);
    assert!(matches!(s.check_sat_assuming(&[wrong]), SolveResult::Unsat(_)));
    assert_eq!((s.stats().linear_unsat, s.stats().sat_calls), (1, 0));
    s.update_config(|cfg| cfg.gate_limit = Config::default().gate_limit);
    checked(&mut s, &[residual; 16]);
    assert!(s.last_check_telemetry().cdcl_calls > 0);
}

#[test]
fn nested_visit_cap_past_bounds_root_limit_declines_before_charging_children() {
    let mut s = solver();
    s.update_config(|cfg| {
        let linear = cfg.linear.as_mut().unwrap();
        linear.max_work = 0;
        linear.modular.max_visits = 16;
        cfg.exhaustive_limit = 512;
        cfg.gate_limit = 0;
    });
    let [x, u, v] = ["x", "u", "v"].map(|name| s.declare_bv(name, 3));
    let three = s.bv_u64(3, 3);
    let triple = s.bvmul(three, x);
    let root = pin(&mut s, triple, 1);
    let residual = s.bvult(u, v);
    let reverse = s.bvult(v, u);
    // Exceed B1's 512-conjunct root cap inside one nested And so execution
    // reaches `linear_bridge::has_row`'s child-visit check (1 base + 15 probes = 16).
    let mut parts = vec![residual, reverse];
    for a in 0..8 {
        for b in 0..8 {
            for c in 0..8 {
                let ua = pin(&mut s, u, a);
                let vb = pin(&mut s, v, b);
                let xc = pin(&mut s, x, c);
                parts.push(s.or(&[ua, vb, xc]));
            }
        }
    }
    let big_and = s.and(&parts);
    s.assert(root);
    s.begin_family();
    checked(&mut s, &[]);
    let cost = s.last_check_telemetry().linear_work;
    assert!(cost > 0);

    let mut exact = [residual; 15];
    exact[0] = big_and;
    // Fund the base retry, B1's bounded split before MAX_ROOTS, and exactly
    // 15 top-level probe visits; charging `big_and`'s 514 children would hit TickLimit.
    let model_probe = checked(&mut s, &[residual; 15]);
    assert_eq!(model_probe.eval_bv(&s, x), Some(BvVal::from_u64(3, 3)));
    let exact_base_plus_15 = s.last_check_telemetry().linear_work;
    assert_eq!(exact_base_plus_15, cost + 15);
    assert!(matches!(s.check_sat_assuming(&exact), SolveResult::Unsat(_)));
    let t = s.last_check_telemetry();
    assert_eq!((t.bounds_discharged, t.bounds_cap_exits), (0, 1));
    let bounds_work = t.bounds_work;
    assert_eq!(t.linear_work - bounds_work, cost + 15);
    assert_eq!(t.exhaustive_points, 512);
    assert_eq!(s.stats().sat_calls, 0);

    // Re-run tightly capped at `cost + 15 + bounds_work`: any child debit fails with TickLimit.
    s.set_tick_limit(Some(cost + 15 + bounds_work));
    assert!(matches!(s.check_sat_assuming(&exact), SolveResult::Unsat(_)));
    let t2 = s.last_check_telemetry();
    assert_eq!(t2.linear_work, cost + 15 + bounds_work);
    assert_eq!(t2.exhaustive_points, 512);
    assert_eq!(s.stats().sat_calls, 0);
}

#[test]
fn declined_closure_does_not_refactor_an_unchanged_matrix_before_exhaustion() {
    let mut s = solver();
    s.update_config(|cfg| {
        cfg.linear.as_mut().unwrap().max_facts = 0;
        cfg.exhaustive_limit = 512;
        cfg.gate_limit = 0;
    });
    let [x, u, v] = ["x", "u", "v"].map(|name| s.declare_bv(name, 3));
    let three = s.bv_u64(3, 3);
    let triple = s.bvmul(three, x);
    let root = pin(&mut s, triple, 1);
    let residual = s.bvult(u, v);
    s.assert(root);
    s.begin_family();
    checked(&mut s, &[]);
    let cost = s.last_check_telemetry().linear_work;
    let rounds = s.stats().linear_rounds;
    assert!(cost > 0 && rounds > 0);
    assert_eq!(s.stats().linear_basis_builds, 0);

    // Fund one extra visit; the already-completed base demand scan is skipped
    // (spending `cost`, not `cost + 1`), and exhaustion evaluates all 8^3 points.
    s.set_tick_limit(Some(cost + 1));
    let model = checked(&mut s, &[residual]);
    assert_eq!(model.eval_bv(&s, x), Some(BvVal::from_u64(3, 3)));
    assert_eq!(s.last_check_telemetry().linear_work, cost);
    assert_eq!(s.last_check_telemetry().exhaustive_points, 512);
    assert_eq!(s.stats().linear_rounds, 2 * rounds);
    assert_eq!(s.stats().sat_calls, 0);

    // A row under a positive conjunction must still trigger the retry.
    s.set_tick_limit(None);
    s.set_exhaustive_limit(0);
    let wrong = pin(&mut s, x, 2);
    let joint = s.and2(residual, wrong);
    assert!(matches!(s.check_sat_assuming(&[joint]), SolveResult::Unsat(_)));
    assert_eq!(s.stats().linear_unsat, 1);
}

#[test]
fn unrelated_cached_imports_do_not_crowd_out_a_full_gf2_matrix() {
    let mut s = solver();
    s.update_config(|cfg| {
        cfg.gate_limit = 0;
        cfg.linear.as_mut().unwrap().gf2.max_rows = 32;
    });
    let independent = s.declare_bv("independent", 8);
    let three = s.bv_u64(3, 8);
    let product = s.bvmul(three, independent);
    let root = pin(&mut s, product, 9);
    s.assert(root);
    let ([xy, yz], xz) = chain(&mut s);
    let bad = pin(&mut s, xz, EXPECTED ^ 1);
    s.begin_family();
    let model = checked(&mut s, &[]);
    assert_eq!(model.eval_bv(&s, independent), Some(BvVal::from_u64(3, 8)));
    assert!(s.stats().linear_exchanges > 0);
    // Eight base rows plus 24 probe rows fit exactly, but the optional
    // eight-row constant for `independent` belongs to another component.
    assert!(matches!(s.check_sat_assuming(&[xy, yz, bad]), SolveResult::Unsat(_)));
    assert_eq!((s.stats().linear_basis_builds, s.stats().linear_unsat, s.stats().sat_calls), (1, 1, 0));
    checked(&mut s, &[]);
}

#[test]
fn base_refutes_at_the_extraction_visit_limit_without_visiting_opaque_dependencies() {
    for contradictory in [true, false] {
        let mut s = solver();
        s.update_config(|cfg| {
            cfg.linear.as_mut().unwrap().gf2.max_visits = 60;
            if contradictory {
                cfg.gate_limit = 0;
            }
        });
        let ([xy, yz], xz) = chain(&mut s);
        let w = s.declare_bv("w", 8);
        let three = s.bv_u64(3, 8);
        let product = s.bvmul(three, w);
        // Four roots, 48 XOR entries and eight opaque product bits. A base
        // refutation must not pay to order those bits for model recovery.
        for row in [xy, yz, pin(&mut s, xz, EXPECTED ^ u64::from(contradictory)), pin(&mut s, product, 9)] {
            s.assert(row);
        }
        s.begin_family();
        if contradictory {
            assert!(matches!(s.check_sat_assuming(&[]), SolveResult::Unsat(_)));
            assert_eq!((s.stats().linear_unsat, s.stats().sat_calls), (1, 0));
        } else {
            let model = checked(&mut s, &[]);
            assert_eq!(model.eval_bv(&s, w), Some(BvVal::from_u64(3, 8)));
        }
    }
}

#[test]
fn cached_pivots_keep_the_first_mixed_model_candidate() {
    let mut s = solver();
    s.update_config(|cfg| cfg.gate_limit = 0);
    let [x, y, z] = ["x", "y", "z"].map(|name| s.declare_bv(name, 8));
    let [three, five] = [3, 5].map(|n| s.bv_u64(n, 8));
    let tx = s.bvmul(three, x);
    let ty = s.bvmul(five, y);
    let sum = s.bvadd(tx, ty);
    let parity = s.bvxor(x, z);
    for row in [pin(&mut s, sum, 3), pin(&mut s, parity, 1)] {
        s.assert(row);
    }
    let impossible = [pin(&mut s, x, 2), pin(&mut s, y, 0)];
    s.begin_family();
    let model = checked(&mut s, &[]);
    for (t, value) in [(x, 1), (y, 0), (z, 0)] {
        assert_eq!(model.eval_bv(&s, t), Some(BvVal::from_u64(value, 8)));
    }
    s.reset_engine();
    assert!(matches!(s.check_sat_assuming(&impossible), SolveResult::Unsat(_)));
    checked(&mut s, &[]);
    assert_eq!((s.stats().linear_basis_builds, s.stats().linear_sat, s.stats().sat_calls), (1, 2, 0));
}

#[test]
fn local_recovery_visit_decline_still_allows_the_cached_refutation() {
    let mut s = solver();
    s.update_config(|cfg| {
        cfg.gate_limit = 0;
        let linear = cfg.linear.as_mut().unwrap();
        linear.max_rounds = 1;
        linear.gf2.max_visits = 132;
    });
    let [x, y] = ["x", "y"].map(|name| s.declare_bv(name, 8));
    let three = s.bv_u64(3, 8);
    let triple = s.bvmul(three, x);
    let xy = s.bvxor(x, y);
    let [a, b, c, d, e] = ["a", "b", "c", "d", "e"].map(|name| s.declare_bv(name, 8));
    let independent = [b, c, d, e].into_iter().fold(a, |lhs, rhs| s.bvxor(lhs, rhs));
    for row in [pin(&mut s, triple, 9), pin(&mut s, xy, 5), pin(&mut s, independent, 0x20)] {
        s.assert(row);
    }
    let bad = pin(&mut s, y, 0);
    let good = pin(&mut s, y, 6);
    s.begin_family();
    // Recovering the independent pivot costs 32 visits after the raw 107.
    // The refutation with the touched imports needs exactly 132, no plan.
    assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Unsat(_)));
    s.reset_engine();
    assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Unsat(_)));
    let warm = s.last_check_telemetry().linear_work;
    assert_eq!((s.stats().linear_basis_builds, s.stats().linear_unsat, s.stats().sat_calls), (1, 2, 0));

    // The optional local cap must not swallow a check-wide interruption.
    s.set_tick_limit(Some(warm - 1));
    assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Unknown(Reason::TickLimit)));
    s.set_tick_limit(None);
    let stop = Arc::new(AtomicBool::new(true));
    s.set_terminate_flag(stop.clone());
    assert!(
        matches!(s.check_sat_assuming(&[bad]), SolveResult::Unknown(Reason::Incomplete(why)) if why == "cancelled")
    );
    stop.store(false, Ordering::Relaxed);
    s.update_config(|cfg| cfg.gate_limit = Config::default().gate_limit);
    let model = checked(&mut s, &[good]);
    assert_eq!(model.eval_bv(&s, x), Some(BvVal::from_u64(3, 8)));
}

#[test]
fn touched_exchange_gets_the_last_fact_before_inactive_recovery() {
    let mut s = solver();
    s.update_config(|cfg| {
        cfg.gate_limit = 0;
        cfg.linear.as_mut().unwrap().max_facts = 4;
    });
    let [x, y, z] = ["x", "y", "z"].map(|name| s.declare_bv(name, 8));
    let d = s.declare_bv("d", 7);
    let six = s.bv_u64(6, 8);
    let product = s.bvmul(six, x);
    let xy = s.bvxor(x, y);
    let xz = s.bvxor(x, z);
    for row in [pin(&mut s, product, 18), pin(&mut s, xy, 5), pin(&mut s, d, 7)] {
        s.assert(row);
    }
    let probe = pin(&mut s, xz, 2);
    let wrong = pin(&mut s, d, 8);
    s.begin_family();
    let model = checked(&mut s, &[probe]);
    for (term, value) in [(x, 3), (y, 6), (z, 1), (d, 7)] {
        assert_eq!(model.eval_bv(&s, term), Some(BvVal::from_u64(value, s.width(term))));
    }
    s.reset_engine();
    assert!(matches!(s.check_sat_assuming(&[probe, wrong]), SolveResult::Unsat(_)));
    checked(&mut s, &[probe]);
    assert_eq!((s.stats().linear_basis_builds, s.stats().linear_sat, s.stats().sat_calls), (1, 2, 0));
}

#[test]
fn direct_family_refutations_need_no_optional_exchange_work() {
    for joint in [false, true] {
        let mut s = solver();
        s.update_config(|cfg| {
            cfg.gate_limit = 0;
            cfg.linear.as_mut().unwrap().max_work = 0;
        });
        let (premises, xz) = chain(&mut s);
        let bad = pin(&mut s, xz, EXPECTED ^ 1);
        for p in premises {
            s.assert(p);
        }
        if !joint {
            s.assert(bad);
        }
        s.begin_family();
        // In the joint case optional closure construction on the consistent
        // prefix declines. The uncached delta still has a direct witness.
        let assumptions = if joint { std::slice::from_ref(&bad) } else { &[] };
        assert!(matches!(s.check_sat_assuming(assumptions), SolveResult::Unsat(_)));
        assert_eq!((s.stats().linear_unsat, s.stats().sat_calls, s.stats().gates), (1, 0, 0));
    }
}

#[test]
fn prefix_only_and_refuting_sibling_rewrites_do_not_intern_residual_disjunctions() {
    let mut s = solver();
    let mut alternatives = vec![s.declare_bool("a")];
    let mut pins = Vec::new();
    let mut conflicts = Vec::new();
    for i in 0..8 {
        let x = s.declare_bv(&format!("x{i}"), 8);
        alternatives.push(pin(&mut s, x, 0));
        pins.push(pin(&mut s, x, 1));
        let two = pin(&mut s, x, 2);
        let three = pin(&mut s, x, 3);
        conflicts.push(s.or2(two, three));
    }
    let prefix = s.or(&alternatives);
    s.assert(prefix);
    s.begin_family();
    checked(&mut s, &[]);
    let before = s.len();
    for n in 1..pins.len() {
        let mut refuting = pins[..n].to_vec();
        refuting.push(conflicts[n - 1]);
        // Rebuilding the prefix creates a smaller OR before the suffix
        // refutes. Neither that OR nor a prefix-only rewrite may survive.
        assert!(matches!(s.check_sat_assuming(&refuting), SolveResult::Unsat(_)));
        assert_eq!(s.last_check_telemetry().cdcl_calls, 0);
        assert_eq!(s.len(), before, "refuting probe {n}");
        checked(&mut s, &pins[..n]);
        assert_eq!(s.len(), before, "prefix-only probe {n}");
    }
    assert_eq!(s.stats().linear_unsat, (pins.len() - 1) as u64);
}

#[test]
fn a_false_disjunct_is_not_a_refutation_and_a_late_fixed_difference_beats_a_free_low_bit() {
    let mut s = solver();
    let (premises, xz) = chain(&mut s);
    for p in premises {
        s.assert(p);
    }
    let eq = pin(&mut s, xz, EXPECTED);
    let impossible = s.not(eq);
    let guard = s.declare_bool("guard");
    let choice = s.or2(impossible, guard);
    let u = s.declare_bv("u", 8);
    let one = s.bv_u64(1, 8);
    let free = s.bvand(u, one);
    let changed = s.bvxor(xz, free);
    let different = pin(&mut s, changed, EXPECTED ^ 0x80);
    let other = s.declare_bool("other");
    let late = s.or2(different, other);
    let model = checked(&mut s, &[choice, late]);
    assert_eq!(model.eval_bool(&s, guard), Some(true));
    assert_eq!(model.eval_bool(&s, other), Some(true));
    assert!(s.last_check_telemetry().obligation_rewrites >= 2);
    assert_eq!(s.last_check_telemetry().cdcl_calls, 0);

    // Same unknown bit without the differing high bit: either polarity is
    // satisfiable. A particular solution must not become a contextual fact.
    let unknown = pin(&mut s, changed, EXPECTED);
    let neg = s.not(unknown);
    checked(&mut s, &[unknown]);
    let model = checked(&mut s, &[neg]);
    assert!(model.eval_bv(&s, u).unwrap().bit(0));
}

#[test]
fn mutated_constant_keeps_both_nonzero_premises_and_yields_a_counterexample() {
    let mut s = solver();
    let (premises, xz) = chain(&mut s);
    let mutated = pin(&mut s, xz, EXPECTED ^ 4);
    let miter = s.not(mutated);
    // One asserted And keeps the two anchors and the goal in the same DAG.
    let assertion = s.and(&[premises[0], premises[1], miter]);
    s.assert(assertion);
    let model = checked(&mut s, &[]);
    for p in premises {
        assert_eq!(model.eval_bool(&s, p), Some(true));
    }
    assert_eq!(model.eval_bv(&s, xz), Some(BvVal::from_u64(EXPECTED, 8)));
    assert_eq!(model.eval_bool(&s, mutated), Some(false));
    assert!(s.last_check_telemetry().obligation_rewrites > 0);
    assert_eq!(s.stats().sat_calls, 0);
}

#[test]
fn probe_equations_and_disjuncts_do_not_leak_into_the_base() {
    let mut s = solver();
    let ([a, b], xz) = chain(&mut s);
    let eq = pin(&mut s, xz, EXPECTED);
    let bad = s.not(eq);
    let joined = s.and2(b, bad);
    let either = s.or2(b, bad);
    s.assert(a);
    s.begin_family();
    assert!(matches!(s.check_sat_assuming(&[joined]), SolveResult::Unsat(_)));
    assert_eq!((s.stats().sat_calls, s.stats().linear_unsat), (0, 1));
    let model = checked(&mut s, &[bad, either]);
    assert_eq!(model.eval_bool(&s, b), Some(false));
    s.reset_engine();
    checked(&mut s, &[b, eq]);
    assert!(matches!(s.check_sat_assuming(&[joined]), SolveResult::Unsat(_)));
    assert_eq!(s.last_check_telemetry().cdcl_calls, 0);
    checked(&mut s, &[bad]);
}

#[derive(Default)]
struct Sink {
    last: Option<ProofResult>,
}

impl ProofSink for Sink {
    fn begin_query(&mut self, query: &ProofQuery) -> Result<QueryId, ProofError> {
        assert_eq!((query.assertions().len(), query.assumptions().len()), (2, 1));
        Ok(QueryId(1))
    }

    fn expression(&mut self, event: ExpressionEvent<'_>) -> Result<OriginExprId, ProofError> {
        Ok(event.id)
    }

    fn derive(&mut self, _: DerivationEvent<'_>) -> Result<ProofNodeId, ProofError> {
        panic!("a contextual simplification is not a portable proof")
    }

    fn finish_query(&mut self, result: ProofResult) -> Result<(), ProofError> {
        self.last = Some(result);
        Ok(())
    }
}

#[test]
fn proof_sink_bypasses_both_shortcuts_even_after_an_ordinary_family_check() {
    let mut s = solver();
    let (premises, xz) = chain(&mut s);
    for p in premises {
        s.assert(p);
    }
    let eq = pin(&mut s, xz, EXPECTED);
    let bad = s.not(eq);
    let mutant = pin(&mut s, xz, EXPECTED ^ 1);
    let good = s.not(mutant);
    s.begin_family();
    checked(&mut s, &[]);
    assert_eq!(s.stats().linear_basis_builds, 1);
    assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Unsat(_)));
    assert_eq!(s.last_check_telemetry().cdcl_calls, 0);
    let cached = s.stats().linear_basis_reuses;
    let mut sink = Sink::default();
    let proof = s.check_sat_with_proof(&[bad], &[], ProofProfile::default(), Some(&mut sink));
    assert!(matches!(proof.solve(), SolveResult::Unsat(_)));
    assert!(s.last_check_telemetry().cdcl_calls > 0);
    assert!(matches!(proof.evidence(), EvidenceResult::Unsupported(Unsupported::NoAlgebraicRefutation)));
    assert!(matches!(sink.last, Some(ProofResult::Unsupported { .. })));
    let proof = s.check_sat_with_proof(&[good], &[], ProofProfile::default(), Some(&mut sink));
    assert!(matches!(proof.evidence(), EvidenceResult::ValidatedModel));
    assert_eq!(sink.last, Some(ProofResult::ValidatedModel(QueryId(1))));
    let model = proof.solve().model().unwrap();
    for t in [premises[0], premises[1], good] {
        assert_eq!(model.eval_bool(&s, t), Some(true));
    }
    assert_eq!((s.stats().linear_basis_reuses, s.stats().linear_basis_builds), (cached, 1));
    let off = s.check_sat_with_proof(&[bad], &[], ProofProfile::default(), None);
    assert!(matches!(off.evidence(), EvidenceResult::NotRequested));
    assert!(matches!(off.solve(), SolveResult::Unsat(_)));
    assert_eq!(s.last_check_telemetry().cdcl_calls, 0);
}

#[test]
fn rich_base_residual_probes_pay_only_for_the_delta_even_after_engine_reset() {
    let mut s = solver();
    let mut xs = Vec::new();
    for i in 0..14 {
        let x = s.declare_bv(&format!("x{i}"), 8);
        let y = s.declare_bv(&format!("y{i}"), 8);
        let parity = s.bvxor(x, y);
        let row = pin(&mut s, parity, 0x5a);
        s.assert(row);
        xs.push(x);
    }
    let top = s.bv_u64(128, 8);
    let address = s.declare_bv("address", 8);
    let array = s.declare_array("table", 8, 8);
    let byte = s.select(array, address);
    let a = s.bvult(address, top);
    let b = s.bvult(byte, top);
    s.begin_family();
    checked(&mut s, &[a]);
    let base_cost = s.last_check_telemetry().linear_work;
    let limb_cost = s.stats().linear_limb_work;
    let rounds = s.stats().linear_rounds;
    let exports = s.stats().linear_exchanges;
    assert!(rounds >= 2 && exports >= 105, "{:?}", s.stats());
    assert_eq!(s.stats().linear_basis_builds, 1);
    for probe in [a, b, a, b] {
        let conflicts = s.stats().conflicts;
        checked(&mut s, &[probe]);
        assert_eq!(s.stats().conflicts, conflicts);
        assert_eq!((s.stats().linear_rounds, s.stats().linear_exchanges), (rounds, exports));
        let delta = s.last_check_telemetry().linear_work;
        assert!(delta <= 8 && 10 * delta < base_cost, "{delta} vs {base_cost}");
        s.reset_engine();
    }
    assert_eq!(s.stats().linear_basis_builds, 1);
    // A pin changes one of fourteen same-width components. It must not cause
    // a second all-pairs set of modular prefix proofs on the other thirteen.
    let change = pin(&mut s, xs[0], 7);
    checked(&mut s, &[change]);
    assert!(s.stats().linear_rounds > rounds);
    assert!(4 * (s.stats().linear_limb_work - limb_cost) < limb_cost, "{:?}", s.stats());
    assert_eq!(s.last_check_telemetry().cdcl_calls, 0);
}

#[test]
fn a_probe_merges_two_components_without_exporting_its_facts_to_siblings() {
    let mut s = solver();
    let [x, u, y, v] = ["x", "u", "y", "v"].map(|name| s.declare_bv(name, 5));
    let three = s.bv_u64(3, 5);
    s.push();
    // The base proves x=3 and y=5 in the ring. GF then knows u=6 and
    // v=2, but the modular columns u,v exist only after the probe merges them.
    for (a, b, target, parity) in [(x, u, 9, 5), (y, v, 15, 7)] {
        let product = s.bvmul(three, a);
        let xor = s.bvxor(a, b);
        for row in [pin(&mut s, product, target), pin(&mut s, xor, parity)] {
            s.assert(row);
        }
    }
    let triple = s.bvmul(three, u);
    let merged = s.bvadd(triple, v);
    let bad = pin(&mut s, merged, 22);
    let good = pin(&mut s, merged, 20);
    s.begin_family();
    let flag = Arc::new(AtomicBool::new(false));
    s.set_terminate_flag(flag.clone());
    for _ in 0..2 {
        assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Unsat(_)));
        let model = checked(&mut s, &[good]);
        for (t, value) in [(x, 3), (u, 6), (y, 5), (v, 2)] {
            assert_eq!(model.eval_bv(&s, t), Some(BvVal::from_u64(value, 5)));
        }
        s.reset_engine();
        flag.store(true, Ordering::Relaxed);
        assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Unknown(Reason::Incomplete(_))));
        flag.store(false, Ordering::Relaxed);
    }
    assert_eq!((s.stats().linear_basis_builds, s.stats().linear_unsat), (1, 2));
    assert_eq!((s.stats().sat_calls, s.stats().conflicts), (0, 0));
    s.pop(1);
    s.begin_family();
    checked(&mut s, &[bad]);
}

#[test]
fn partial_domain_uncached_delta_inspects_raw_assumptions_not_bounded_probe() {
    let mut s = solver();
    s.update_config(|cfg| {
        cfg.linear.as_mut().unwrap().max_facts = 0;
        cfg.exhaustive_limit = 0;
    });
    let x = s.declare_bv("x", 8);
    let [a, b, c, z, w] = ["a", "b", "c", "z", "w"].map(|name| s.declare_bv(name, 8));
    let [four, high] = [4, 128].map(|v| s.bv_u64(v, 8));
    let quadruple = s.bvmul(four, x);
    let ge = s.bvuge(x, high);
    let ab = s.bvult(a, b);
    let bc = s.bvult(b, c);
    let ac = s.bvult(a, c);
    for root in [pin(&mut s, quadruple, 4), ge, ab, bc] {
        s.assert(root);
    }
    s.begin_family();
    let base_model = checked(&mut s, &[]);
    let xv = base_model.eval_bv(&s, x).unwrap().to_u64().unwrap();
    assert!(xv >= 128 && xv.wrapping_mul(4) & 0xff == 4);
    assert_eq!(s.stats().linear_basis_builds, 0);
    let rounds = s.stats().linear_rounds;
    assert!(rounds > 0);

    // B1 simplifies `ite(a < c, z == w, a == b)` to a linear row `z == w`,
    // whereas `raw_assumptions` is an ITE (not a linear row). Scope::Base
    // retries once (context.linear is None), and Scope::Probe must NOT run.
    let zw = s.eq(z, w);
    let ab_eq = s.eq(a, b);
    let hidden_row = s.ite(ac, zw, ab_eq);
    checked(&mut s, &[hidden_row]);
    assert!(s.last_check_telemetry().bounds_discharged > 0);
    let after_hidden = s.stats().linear_rounds;
    assert_eq!(after_hidden, 2 * rounds);

    // Conversely, B1 simplifies `xor(a < c, z < w)` to `not(z < w)` (no row),
    // while `raw_assumptions` itself is a linear Xor row. Both Base and Probe run.
    let zw_lt = s.bvult(z, w);
    let folded_away = s.xor(ac, zw_lt);
    checked(&mut s, &[folded_away]);
    assert!(s.last_check_telemetry().bounds_discharged > 0);
    assert!(s.stats().linear_rounds >= after_hidden + 2 * rounds);
}

#[test]
fn cached_probe_visit_cap_fires_before_charging_check_ticks() {
    let mut s = solver();
    s.update_config(|cfg| {
        cfg.linear.as_mut().unwrap().modular.max_visits = 16;
        cfg.exhaustive_limit = 512;
        cfg.gate_limit = 0;
    });
    let [x, u, v] = ["x", "u", "v"].map(|name| s.declare_bv(name, 3));
    let three = s.bv_u64(3, 3);
    let triple = s.bvmul(three, x);
    let root = pin(&mut s, triple, 1);
    let residual = s.bvult(u, v);
    s.assert(root);
    s.begin_family();
    let model = checked(&mut s, &[]);
    assert_eq!(model.eval_bv(&s, x), Some(BvVal::from_u64(3, 3)));
    assert_eq!(s.stats().linear_basis_builds, 1);

    // One base root leaves 15 visits for probes. Charging 4097 before the
    // visit check would exhaust tick_limit=1 instead of declining locally.
    s.set_tick_limit(Some(1));
    let probes = vec![residual; 4097];
    let model = checked(&mut s, &probes);
    assert_eq!(model.eval_bv(&s, x), Some(BvVal::from_u64(3, 3)));
    assert_eq!(s.last_check_telemetry().linear_work, 0);
    assert_eq!(s.last_check_telemetry().exhaustive_points, 512);
    assert_eq!(s.stats().sat_calls, 0);
}

#[test]
fn active_cached_imports_do_not_crowd_out_a_full_gf2_matrix() {
    let mut s = solver();
    s.update_config(|cfg| {
        cfg.gate_limit = 0;
        cfg.linear.as_mut().unwrap().gf2.max_rows = 32;
    });
    let [x, y, z] = ["x", "y", "z"].map(|name| s.declare_bv(name, 8));
    let three = s.bv_u64(3, 8);
    let product = s.bvmul(three, x);
    let xy = s.bvxor(x, y);
    let yz = s.bvxor(y, z);
    let xz = s.bvxor(x, z);
    // Base proves x = 3 (8 GF(2) rows in base.gf2 AND an active ModToGf2 fact
    // in base.closure). Three 8-bit probe equations touching `x` add 24 rows
    // (8 + 24 = 32 exact). Step 1 must solve before re-importing `x = 3`.
    let p_prod = pin(&mut s, product, 9);
    s.assert(p_prod);
    s.begin_family();
    let model = checked(&mut s, &[]);
    assert_eq!(model.eval_bv(&s, x), Some(BvVal::from_u64(3, 8)));
    assert!(s.stats().linear_exchanges > 0);
    let p_xy = pin(&mut s, xy, 5);
    let p_yz = pin(&mut s, yz, 0x0f);
    let p_xz_bad = pin(&mut s, xz, 0x0a ^ 1);
    assert!(matches!(s.check_sat_assuming(&[p_xy, p_yz, p_xz_bad]), SolveResult::Unsat(_)));
    assert_eq!((s.stats().linear_basis_builds, s.stats().linear_unsat, s.stats().sat_calls), (1, 1, 0));
    checked(&mut s, &[]);
}

#[test]
fn declined_base_demand_rechecks_after_option_change() {
    let mut s = solver();
    s.update_config(|cfg| {
        cfg.gate_limit = 0;
        cfg.linear.as_mut().unwrap().max_rounds = 0;
    });
    let (premises, xz) = chain(&mut s);
    let goal = pin(&mut s, xz, EXPECTED);
    let bad = s.not(goal);
    for root in [premises[0], premises[1], bad] {
        s.assert(root);
    }
    s.begin_family();
    assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::GateLimit)));
    assert_eq!(s.stats().linear_unsat, 0);

    // Raising max_rounds while basis is still absent must re-check base demands.
    s.update_config(|cfg| cfg.linear.as_mut().unwrap().max_rounds = 3);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
    assert_eq!((s.stats().linear_unsat, s.stats().sat_calls), (1, 0));
}
