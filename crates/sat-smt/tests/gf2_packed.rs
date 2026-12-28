//! Regression for the industrial CRC32C projection and the exact boundary
//! between packed identities, counterexample hints and ordinary residuals.

use sat_smt::{
    BvVal, Config, Gf2PackedDecline as Decline, Gf2PackedOptions, Reason, SolveResult, Solver, Term, Terms, UnsatCert,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

fn times(s: &mut Terms, x: Term, mut k: u64) -> Term {
    let x = s.zext(x, 128 - s.width(x));
    let mut result = s.bv_zero(128);
    while k != 0 {
        let count = s.bv_u64(u64::from(k.trailing_zeros()), 128);
        let product = s.bvshl(x, count);
        result = s.bvxor(result, product);
        k &= k - 1;
    }
    result
}

fn pair(s: &mut Terms, x: Term, lo: u64, hi: u64) -> Term {
    let a = s.extract(x, 63, 0);
    let b = s.extract(x, 127, 64);
    let a = times(s, a, lo);
    let b = times(s, b, hi);
    s.bvxor(a, b)
}

// Four lanes, three folds, two narrowing folds and reflected Barrett reduction.
fn compact(s: &mut Terms, z: Term, correction: u64) -> Term {
    const K4: u64 = 0x1_4cd0_0bd6;
    let [mut x, b, c, d] = std::array::from_fn(|i| {
        let lo = i as u32 * 128;
        s.extract(z, lo + 127, lo)
    });
    for next in [b, c, d] {
        let folded = pair(s, x, 0xf20c_0dfe, K4);
        x = s.bvxor(folded, next);
    }
    let n64 = s.bv_u64(64, 128);
    let n32 = s.bv_u64(32, 128);
    let hi = s.bvlshr(x, n64);
    let lo = s.extract(x, 63, 0);
    let product = times(s, lo, K4);
    let y = s.bvxor(product, hi);
    let hi = s.bvlshr(y, n32);
    let lo = s.extract(y, 31, 0);
    let product = times(s, lo, 0xdd45_aab8);
    let r = s.bvxor(hi, product);
    let r64 = s.extract(r, 63, 0);
    let quotient = times(s, r64, 0xdea7_13f1);
    let q = s.extract(quotient, 31, 0);
    let correction = times(s, q, correction);
    let reduced = s.bvxor(r, correction);
    s.extract(reduced, 63, 32)
}

// Independent low-bit-first LFSR. Bit j has 512-j clocks left. Apply by
// left-deep XOR of selectors, including the builder's folded 16-leaf prefix.
fn projection(s: &mut Terms, z: Term, flip_column: bool, flip_selector: bool) -> Term {
    let mut residue = 1u32;
    let mut columns = [0; 512];
    for c in columns.iter_mut().rev() {
        residue = (residue >> 1) ^ (0x82f6_3b78 & 0u32.wrapping_sub(residue & 1));
        *c = residue;
    }
    if flip_column {
        columns[257] ^= 1 << 11;
    }
    let one = s.bv_u64(1, 1);
    let zero = s.bv_zero(32);
    let mut sum = zero;
    for (i, column) in columns.into_iter().enumerate() {
        let j = if flip_selector && i == 511 { 510 } else { i as u32 };
        let bit = s.extract(z, j, j);
        let set = s.eq(bit, one);
        let value = s.bv_u64(u64::from(column), 32);
        let part = s.ite(set, value, zero);
        sum = s.bvxor(sum, part);
    }
    sum
}

fn packed_unsat(s: &mut Solver, roots: &[Term]) {
    let result = s.check_sat_assuming(roots);
    let t = s.last_check_telemetry();
    assert!(matches!(result, SolveResult::Unsat(_)), "{result:?}: {t:?}");
    assert_eq!((t.fresh_gates, t.cdcl_calls, t.cdcl_ticks), (0, 0, 0));
    assert!(t.gf2_packed_attempts > 0 && t.gf2_packed_proofs > 0 && t.gf2_packed_work > 0, "{t:?}");
    assert!(t.linear_work >= t.gf2_packed_work);
}

fn checked_sat(s: &mut Solver, roots: &[Term]) {
    let result = s.check_sat_assuming(roots);
    let SolveResult::Sat(m) = result else {
        panic!("expected SAT, got {result:?}: {:?}", s.last_check_telemetry());
    };
    let mut ev = m.evaluator(s.terms());
    for &r in s.assertions().iter().chain(roots) {
        assert_eq!(ev.eval_bool(r), Some(true));
    }
}

#[test]
fn reflected_barrett_equals_dense_crc32c_and_mutants_have_valid_counterexamples() {
    const CORRECTION: u64 = 0x1_05ec_76f1;
    let mut s = Solver::with_config(Config { gate_limit: 0, tick_limit: Some(8_000_000_000), ..Config::default() });
    let z = s.declare_bv("z", 512);
    let lhs = compact(&mut s, z, CORRECTION);
    let rhs = projection(&mut s, z, false, false);
    let eq = s.eq(lhs, rhs);
    let bad = s.not(eq);
    let guard = s.declare_bool("guard");
    let implication = s.implies(guard, eq);
    let violation = s.not(implication);
    let flip = s.bv_u64(1 << 13, 32);
    let wrong = s.bvxor(rhs, flip);
    let positive = s.eq(lhs, wrong);
    let before = s.len();
    packed_unsat(&mut s, &[bad]);
    let work = s.last_check_telemetry().gf2_packed_work;
    eprintln!("CRC32C: {} equation DAG nodes; packed work {work}", s.topological(&[eq]).len());
    assert_eq!(s.len(), before);
    assert_eq!(s.stats().gf2_packed_proofs, 1);
    assert_eq!(s.stats().linear_work, work);
    checked_sat(&mut s, &[eq]);
    assert_eq!(s.last_check_telemetry().gf2_packed_proofs, 1);
    packed_unsat(&mut s, &[violation]);
    packed_unsat(&mut s, &[positive]);

    let column = projection(&mut s, z, true, false);
    let selector = projection(&mut s, z, false, true);
    let reduction = compact(&mut s, z, CORRECTION ^ (1 << 25));
    let column_eq = s.eq(lhs, column);
    let reduction_eq = s.eq(reduction, rhs);
    let selector_eq = s.eq(lhs, selector);
    for mutant in [column_eq, reduction_eq, selector_eq] {
        let difference = s.not(mutant);
        checked_sat(&mut s, &[difference]);
        let t = s.last_check_telemetry();
        assert_eq!(t.gf2_packed_last_decline, Some(Decline::NotEqual));
        assert_eq!(t.gf2_packed_proofs, 0);
        assert_eq!(t.gf2_packed_attempts, 1);
    }
    s.begin_family();
    let difference = s.not(column_eq);
    checked_sat(&mut s, &[difference]);
    packed_unsat(&mut s, &[bad]);
    assert_eq!(s.last_check_telemetry().gf2_packed_work, work);
    assert_eq!(s.last_check_telemetry().gf2_packed_last_decline, None);
    assert_eq!(s.telemetry().gf2_packed_last_decline, Some(Decline::NotEqual));
    assert_eq!(s.stats().gf2_packed_work, s.telemetry().gf2_packed_work);
    assert_eq!(s.stats().gf2_packed_last_decline, s.telemetry().gf2_packed_last_decline);
}

#[test]
fn crc32c_lane_transition_matches_its_128_basis_columns() {
    // The block step uses different multipliers from the final compact fold.
    let mut s = residual_solver();
    let lane = s.declare_bv("lane", 128);
    let lo = 0x740e_ef02;
    let hi = 0x9e4a_ddf8;
    let folded = pair(&mut s, lane, lo, hi);
    let one = s.bv_u64(1, 1);
    let zero = s.bv_zero(128);
    let mut dense = zero;
    for j in 0..128 {
        let key = if j < 64 { lo } else { hi };
        let column = s.bv(BvVal::from_u128(u128::from(key) << (j % 64), 128));
        let bit = s.extract(lane, j, j);
        let set = s.eq(bit, one);
        let part = s.ite(set, column, zero);
        dense = s.bvxor(dense, part);
    }
    let eq = s.eq(folded, dense);
    let bad = s.not(eq);
    packed_unsat(&mut s, &[bad]);
}

fn parity_pair(s: &mut Terms, width: u32) -> (Term, Term) {
    let xs: Vec<_> = (0..257).map(|i| s.declare_bv(&format!("p{i}"), width)).collect();
    let left = xs.iter().copied().reduce(|a, b| s.bvxor(a, b)).unwrap();
    let right = xs.iter().rev().copied().reduce(|a, b| s.bvxor(a, b)).unwrap();
    (left, right)
}

fn residual_solver() -> Solver {
    Solver::with_config(Config {
        linear: None,
        exhaustive_limit: 0,
        prop_steps: 0,
        eliminate_unconstrained: false,
        ..Config::default()
    })
}

#[test]
fn affine_ite_and_masked_sign_extension_agree_but_variable_differences_stay_opaque() {
    let mut s = residual_solver();
    let (p, q) = parity_pair(&mut s, 4);
    let g = s.declare_bool("g");
    let h = s.declare_bool("h");
    let gh = s.xor(g, h);
    let off = s.ff();
    let gh = s.or2(gh, off);
    let on = s.tt();
    let gh = s.and2(gh, on);
    let neg = s.not(gh);
    let mask = s.bv_u64(0b1010, 4);
    let zero = s.bv_zero(4);
    let changed = s.bvxor(p, mask);
    let selected = s.ite(neg, changed, q);
    let selector = s.ite(gh, zero, mask);
    let reference = s.bvxor(p, selector);
    let eq = s.eq(selected, reference);
    let bad = s.not(eq);
    packed_unsat(&mut s, &[bad]);

    let shift = s.bv_u64(3, 4);
    let sign = s.bvashr(p, shift);
    let masked = s.bvand(sign, mask);
    let low = s.bv_u64(1, 4);
    let lhs = s.bvor(masked, low);
    let bit = s.extract(q, 3, 3);
    let one = s.bv_u64(1, 1);
    let set = s.eq(bit, one);
    let both = s.bv_u64(0b1011, 4);
    let rhs = s.ite(set, both, low);
    let eq = s.eq(lhs, rhs);
    let bad = s.not(eq);
    packed_unsat(&mut s, &[bad]);

    let x = s.declare_bv("x", 4);
    let y = s.declare_bv("y", 4);
    let xy = s.bvxor(x, y);
    let nonlinear = s.ite(gh, xy, x);
    let product = s.bvmul(x, y);
    let sum = s.bvadd(x, y);
    for (op, other) in [(nonlinear, x), (product, xy), (sum, xy)] {
        let a = s.bvxor(p, op);
        let b = s.bvxor(p, other);
        let eq = s.eq(a, b);
        let bad = s.not(eq);
        for query in [bad, eq] {
            checked_sat(&mut s, &[query]);
            let t = s.last_check_telemetry();
            assert_eq!(t.gf2_packed_last_decline, Some(Decline::NonAffine), "{t:?}");
            assert_eq!(t.gf2_packed_proofs, 0);
        }
        // Identical opaque atoms can still cancel safely.
        let c = s.bvxor(q, op);
        let eq = s.eq(a, c);
        let bad = s.not(eq);
        packed_unsat(&mut s, &[bad]);
    }
}

#[test]
fn packed_caps_retain_the_residual_and_ticks_are_shared_with_search() {
    let mut s = residual_solver();
    let (p, q) = parity_pair(&mut s, 1);
    let same = s.eq(p, q);
    let bad = s.not(same);
    let extra = s.declare_bv("extra", 1);
    let different = s.bvxor(q, extra);
    let eq = s.eq(p, different);
    let mutant = s.not(eq);
    let defaults = Gf2PackedOptions::default();
    for (limits, expected) in [
        (Gf2PackedOptions { max_atoms: 256, ..defaults }, Decline::AtomCap),
        (Gf2PackedOptions { max_packed_nodes: 512, ..defaults }, Decline::NodeCap),
        (Gf2PackedOptions { max_work: 512, ..defaults }, Decline::WorkCap),
        (Gf2PackedOptions { max_packed_words: 4, ..defaults }, Decline::WordCap),
    ] {
        s.update_config(|config| config.gf2_packed = limits);
        checked_sat(&mut s, &[mutant]);
        let t = s.last_check_telemetry();
        assert_eq!(t.gf2_packed_last_decline, Some(expected));
        assert_eq!(t.gf2_packed_proofs, 0);
        assert!(t.gf2_packed_work > 0 && t.cdcl_calls > 0, "{t:?}");
        assert_eq!(t.linear_work, t.gf2_packed_work);
        assert!(t.gf2_packed_work <= limits.max_work);
    }
    let spent = s.last_check_telemetry().gf2_packed_work;
    s.set_tick_limit(Some(spent));
    assert!(matches!(s.check_sat_assuming(&[mutant]), SolveResult::Unknown(Reason::TickLimit)));
    assert_eq!(s.last_check_telemetry().gf2_packed_last_decline, Some(Decline::WordCap));
    s.update_config(|config| config.gf2_packed = defaults);
    s.set_tick_limit(None);
    packed_unsat(&mut s, &[bad]);
    let work = s.last_check_telemetry().gf2_packed_work;
    for tick_limit in [0, work - 1] {
        s.set_tick_limit(Some(tick_limit));
        assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Unknown(Reason::TickLimit)));
        let t = s.last_check_telemetry();
        assert_eq!(t.gf2_packed_last_decline, Some(Decline::TickLimit));
        assert_eq!(t.gf2_packed_work, tick_limit);
        assert_eq!(t.gf2_packed_proofs, 0);
    }
    s.set_tick_limit(Some(work));
    packed_unsat(&mut s, &[bad]);
    let stop = Arc::new(AtomicBool::new(true));
    s.set_terminate_flag(stop.clone());
    assert!(
        matches!(s.check_sat_assuming(&[bad]), SolveResult::Unknown(Reason::Incomplete(msg)) if msg == "cancelled")
    );
    stop.store(false, Ordering::Relaxed);
    packed_unsat(&mut s, &[bad]);
}

#[test]
fn sibling_probes_do_not_share_hints_or_assertions_and_certification_keeps_the_circuit() {
    let mut s = residual_solver();
    let (p, q) = parity_pair(&mut s, 1);
    let eq = s.eq(p, q);
    let bad = s.not(eq);
    let extra = s.declare_bv("extra", 1);
    let other = s.bvxor(p, extra);
    let eq_extra = s.eq(p, other);
    let difference = s.not(eq_extra);
    let zero = s.bv_zero(1);
    let pin = s.eq(extra, zero);
    let guard = s.declare_bool("guard");
    let guarded = s.implies(guard, eq);
    s.assert(guarded);
    let before = s.certified_cnf(0).unwrap();
    assert!(before.cnf().num_vars() > 257);
    for family in [false, true] {
        if family {
            s.begin_family();
        }
        checked_sat(&mut s, &[difference]);
        // The single-column hint violates the pin. It cannot answer this check.
        assert!(matches!(s.check_sat_assuming(&[difference, pin]), SolveResult::Unsat(_)));
        checked_sat(&mut s, &[eq_extra, pin]);
        packed_unsat(&mut s, &[bad]);
        checked_sat(&mut s, &[difference]);
        assert_eq!(s.last_check_telemetry().family_active, family);
    }
    let after = s.certified_cnf(0).unwrap();
    assert_eq!(before.cnf(), after.cnf());
    s.update_config(|config| config.gate_limit = 0);
    assert_eq!(s.certified_cnf(0).err(), Some(Reason::GateLimit));
}

#[test]
fn packed_counterexample_validation_spends_ticks_on_every_original_predicate() {
    let mut s = residual_solver();
    let (p, _) = parity_pair(&mut s, 1);
    let extra = s.declare_bv("extra", 1);
    let other = s.bvxor(p, extra);
    let eq = s.eq(p, other);
    let mutant = s.not(eq);
    checked_sat(&mut s, &[mutant]);
    let plain = s.last_check_telemetry().gf2_packed_work;
    let wide = s.declare_bv("wide", 4096);
    let one = s.bv_u64(1, 4096);
    let mut x = wide;
    for _ in 0..64 {
        x = s.bvxor(x, one);
    }
    let bound = s.bv_u64(42, 4096);
    let guard = s.bvult(x, bound);
    s.assert(guard);
    checked_sat(&mut s, &[mutant]);
    let full = s.last_check_telemetry().gf2_packed_work;
    assert!(full >= plain + 64 * 64);
    assert_eq!(s.last_check_telemetry().cdcl_calls, 0);
    for family in [false, true] {
        if family {
            s.begin_family();
        }
        for ticks in [plain, full - 1] {
            s.set_tick_limit(Some(ticks));
            assert!(matches!(s.check_sat_assuming(&[mutant]), SolveResult::Unknown(Reason::TickLimit)));
            let t = s.last_check_telemetry();
            assert_eq!(t.gf2_packed_last_decline, Some(Decline::TickLimit));
            assert_eq!((t.gf2_packed_work, t.linear_work, t.cdcl_calls), (ticks, ticks, 0));
        }
        s.set_tick_limit(Some(full));
        checked_sat(&mut s, &[mutant]);
        assert_eq!(s.last_check_telemetry().gf2_packed_work, full);
    }
    let stop = Arc::new(AtomicBool::new(true));
    s.set_terminate_flag(stop.clone());
    assert!(
        matches!(s.check_sat_assuming(&[mutant]), SolveResult::Unknown(Reason::Incomplete(msg)) if msg == "cancelled")
    );
    stop.store(false, Ordering::Relaxed);
    s.set_tick_limit(None);
    s.update_config(|config| config.gf2_packed.max_work = full - 1);
    checked_sat(&mut s, &[mutant]);
    let t = s.last_check_telemetry();
    assert_eq!(t.gf2_packed_last_decline, Some(Decline::WorkCap));
    assert_eq!(t.gf2_packed_work, full - 1);
    assert!(t.cdcl_calls > 0);

    // The single-column hint sets the unrelated wide input to zero. Once
    // that violates the original predicate, only ordinary search can answer.
    s.reset_assertions();
    s.update_config(|config| config.gf2_packed = Gf2PackedOptions::default());
    let opposite = s.not(guard);
    s.assert(opposite);
    checked_sat(&mut s, &[mutant]);
    assert!(s.last_check_telemetry().cdcl_calls > 0);
}

#[test]
fn disabled_packed_pass_leaves_zero_tick_exhaustive_search_available() {
    let mut s = Solver::with_config(Config {
        gf2_packed: Gf2PackedOptions { max_work: 0, ..Gf2PackedOptions::default() },
        tick_limit: Some(0),
        exhaustive_limit: 8,
        prop_steps: 0,
        eliminate_unconstrained: false,
        ..Config::default()
    });
    let x = s.declare_bv("x", 1);
    let y = s.declare_bv("y", 1);
    let z = s.declare_bv("z", 1);
    let mut parity = x;
    for _ in 0..17_000 {
        parity = s.bvxor(parity, y);
        parity = s.bvxor(parity, z);
    }
    let same = s.eq(parity, x);
    let bad = s.not(same);
    assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Unsat(UnsatCert::Exhaustive { domain_size: 8 })));
    let t = s.last_check_telemetry();
    assert!(t.gf2_cap_exits > 0);
    assert_eq!((t.gf2_packed_attempts, t.gf2_packed_proofs, t.gf2_packed_work), (0, 0, 0));
    assert_eq!(t.gf2_packed_last_decline, None);
    assert_eq!(t.exhaustive_points, 8);
}

#[test]
fn shared_oversized_cones_are_rejected_once_but_joint_overflow_is_pair_local() {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    let (p, q) = parity_pair(&mut s, 1);
    let mut probes = Vec::new();
    for i in 0..32 {
        let v = s.declare_bv(&format!("v{i}"), 1);
        let eq = s.eq(p, v);
        probes.push(s.not(eq));
    }
    s.update_config(|config| config.gf2_packed.max_atoms = 256);
    assert!(matches!(s.check_sat_assuming(&probes), SolveResult::Unknown(Reason::GateLimit)));
    let t = s.last_check_telemetry();
    assert_eq!(t.gf2_packed_attempts, 1);
    assert_eq!(t.gf2_packed_last_decline, Some(Decline::AtomCap));

    // p and q share their 257 atoms, but p and v together need 258.
    s.update_config(|config| config.gf2_packed.max_atoms = 257);
    let same = s.eq(p, q);
    let bad = s.not(same);
    packed_unsat(&mut s, &[probes[0], bad]);
    assert_eq!(s.last_check_telemetry().gf2_packed_last_decline, Some(Decline::AtomCap));
}

#[test]
fn a_flipped_bit_refutes_equality_even_with_other_symbolic_or_opaque_bits() {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    let (p, q) = parity_pair(&mut s, 2);
    let x = s.declare_bv("x", 1);
    let y = s.declare_bv("y", 1);
    let opaque = s.bvand(x, y);
    let one = s.bv_u64(1, 1);
    for bit in [x, opaque] {
        for diff in [s.concat(one, bit), s.concat(bit, one)] {
            let other = s.bvxor(q, diff);
            let eq = s.eq(p, other);
            packed_unsat(&mut s, &[eq]);
            let neq = s.not(eq);
            checked_sat(&mut s, &[neq]);
            assert_eq!(s.last_check_telemetry().fresh_gates, 0);
        }
    }
}

#[test]
fn a_positive_family_base_cannot_steal_the_probes_counterexample_hint() {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    let (p, q) = parity_pair(&mut s, 1);
    let base_var = s.declare_bv("base", 1);
    let a = s.bvxor(q, base_var);
    let base = s.eq(p, a);
    s.assert(base);
    let probe_var = s.declare_bv("probe", 1);
    let b = s.bvxor(q, probe_var);
    let eq = s.eq(p, b);
    let mutant = s.not(eq);
    s.begin_family();
    checked_sat(&mut s, &[mutant]);
    let t = s.last_check_telemetry();
    assert!(t.gf2_packed_attempts >= 2 && t.gf2_packed_proofs == 0);
    assert_eq!((t.fresh_gates, t.cdcl_calls), (0, 0));
}

#[test]
fn a_full_comparison_memo_cannot_drop_a_later_disequality_witness() {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    let (p, q) = parity_pair(&mut s, 1);
    let mut probes = Vec::new();
    for i in 0..256 {
        let marker = s.declare_bv(&format!("marker{i}"), 1);
        let lhs = s.bvxor(p, marker);
        let rhs = s.bvxor(q, marker);
        probes.push(s.eq(lhs, rhs));
    }
    let extra = s.declare_bv("extra", 1);
    let rhs = s.bvxor(q, extra);
    let eq = s.eq(p, rhs);
    probes.push(s.not(eq));
    s.begin_family();
    checked_sat(&mut s, &probes);
    let t = s.last_check_telemetry();
    assert!(t.gf2_packed_proofs >= 256 && t.gf2_packed_attempts > 256, "{t:?}");
    assert_eq!(t.gf2_packed_last_decline, Some(Decline::NotEqual));
    assert_eq!((t.fresh_gates, t.cdcl_calls), (0, 0));
}

#[test]
fn a_probe_can_use_a_witness_first_computed_in_a_nested_base_equality() {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    let (p, q) = parity_pair(&mut s, 1);
    let extra = s.declare_bv("extra", 1);
    let rhs = s.bvxor(q, extra);
    let eq = s.eq(p, rhs);
    let neq = s.not(eq);
    let guard = s.declare_bool("guard");
    let base = s.implies(guard, eq);
    s.assert(base);
    s.begin_family();
    checked_sat(&mut s, &[neq]);
    let t = s.last_check_telemetry();
    assert_eq!((t.gf2_packed_attempts, t.fresh_gates, t.cdcl_calls), (1, 0, 0));
}

#[test]
fn a_forced_disequality_uses_a_metered_default_model_after_the_obligation_budget() {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    let (p, q) = parity_pair(&mut s, 2);
    let x = s.declare_bv("x", 1);
    let one = s.bv_u64(1, 1);
    let diff = s.concat(one, x);
    let rhs = s.bvxor(q, diff);
    let eq = s.eq(p, rhs);
    let off = s.declare_bool("off");
    let mut probes = vec![s.not(off); 4100];
    probes.push(s.not(eq));
    s.begin_family();
    checked_sat(&mut s, &probes);
    let t = s.last_check_telemetry();
    assert!(t.obligation_budget_exits > 0 && t.gf2_packed_proofs > 0);
    assert_eq!((t.gf2_attempts, t.fresh_gates, t.cdcl_calls, t.word_program_ops), (0, 0, 0, 0));
    let work = t.gf2_packed_work;
    s.set_tick_limit(Some(work - 1));
    assert!(matches!(s.check_sat_assuming(&probes), SolveResult::Unknown(Reason::TickLimit)));
    assert_eq!(s.last_check_telemetry().gf2_packed_last_decline, Some(Decline::TickLimit));
    s.set_tick_limit(Some(work));
    checked_sat(&mut s, &probes);
}

#[test]
fn a_rejected_one_bit_hint_leaves_the_default_model_available_on_the_same_meter() {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    let (p, q) = parity_pair(&mut s, 2);
    let one = s.bv_u64(1, 2);
    let fixed = s.bvxor(q, one);
    let first = s.eq(p, fixed);
    let x = s.declare_bv("x", 1);
    let y = s.declare_bv("y", 1);
    let not_y = s.bvnot(y);
    let delta = s.concat(x, not_y);
    let symbolic = s.bvxor(q, delta);
    let second = s.eq(p, symbolic);
    let zero = s.bv_u64(0, 1);
    // The high mismatch suggests x=1, which violates the final probe.
    let probes = [s.not(first), s.not(second), s.eq(x, zero)];
    s.begin_family();
    checked_sat(&mut s, &probes);
    let t = s.last_check_telemetry();
    assert_eq!(t.gf2_packed_last_decline, Some(Decline::NotEqual));
    assert_eq!((t.gf2_packed_proofs, t.fresh_gates, t.cdcl_calls, t.word_program_ops), (1, 0, 0, 0));
    let work = t.gf2_packed_work;
    s.set_tick_limit(Some(work - 1));
    assert!(matches!(s.check_sat_assuming(&probes), SolveResult::Unknown(Reason::TickLimit)));
    s.set_tick_limit(Some(work));
    checked_sat(&mut s, &probes);
}

fn saturated_disequality_query(include_guard_in_and: bool, extra_children: usize) -> (Solver, Vec<Term>) {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    let (p, q) = parity_pair(&mut s, 2);
    let mut probes = Vec::new();
    for i in 0..256 {
        let marker = s.declare_bv(&format!("marker{i}"), 2);
        let lhs = s.bvxor(p, marker);
        let rhs = s.bvxor(q, marker);
        probes.push(s.eq(lhs, rhs));
    }
    let [child, direct, nested] = [3, 1, 2].map(|mask| {
        let mask = s.bv_u64(mask, 2);
        let rhs = s.bvxor(q, mask);
        s.eq(p, rhs)
    });
    let off = s.declare_bool("off");
    let not_off = s.not(off);
    // Only the repeated term is a direct original disequality. The solver
    // can flatten the And and sort its children before the GF(2) scan.
    let mut children = vec![s.not(child)];
    for i in 0..extra_children {
        let marker = s.declare_bv(&format!("extra{i}"), 2);
        let lhs = s.bvxor(p, marker);
        let complement = s.bvnot(marker);
        let rhs = s.bvxor(q, complement);
        let eq = s.eq(lhs, rhs);
        children.push(s.not(eq));
    }
    let not_direct = s.not(direct);
    children.push(not_direct);
    if include_guard_in_and {
        children.push(not_off);
    }
    probes.push(s.and(&children));
    probes.push(not_direct);
    probes.push(s.or2(nested, not_off));
    (s, probes)
}

fn check_saturated_disequality(s: &mut Solver, probes: &[Term]) {
    checked_sat(s, probes);
    let t = s.last_check_telemetry();
    assert!(t.gf2_packed_proofs >= 259, "{t:?}");
    assert_eq!((t.fresh_gates, t.cdcl_calls, t.word_program_ops), (0, 0, 0));
}

#[test]
fn a_later_disjunction_cannot_displace_an_uncached_direct_disequality() {
    let (mut s, probes) = saturated_disequality_query(true, 0);
    s.begin_family();
    check_saturated_disequality(&mut s, &probes);
}

#[test]
fn astra_r94_audit_sat() {
    let (mut s, probes) = saturated_disequality_query(false, 0);
    check_saturated_disequality(&mut s, &probes);
}

#[test]
fn a_flattened_family_base_cannot_pin_an_ineligible_disequality() {
    let (mut s, roots) = saturated_disequality_query(false, 0);
    for root in roots {
        s.assert(root);
    }
    s.begin_family();
    check_saturated_disequality(&mut s, &[]);
}

#[test]
fn more_than_a_full_memo_of_flattened_children_cannot_evict_the_original_disequality() {
    let (mut s, probes) = saturated_disequality_query(false, 257);
    check_saturated_disequality(&mut s, &probes);
    assert!(s.last_check_telemetry().gf2_packed_proofs >= 259 + 257);
}

#[test]
fn default_hint_finds_an_original_disequality_beyond_both_boolean_scans() {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    let (p, q) = parity_pair(&mut s, 2);
    let mask = s.bv_u64(1, 2);
    let rhs = s.bvxor(q, mask);
    let eq = s.eq(p, rhs);
    let off = s.declare_bool("off");
    let base = s.implies(off, eq);
    s.assert(base);
    let mut probes = vec![s.not(off); 16_384];
    probes.push(s.not(eq));
    s.begin_family();
    checked_sat(&mut s, &probes);
    let t = s.last_check_telemetry();
    assert!(t.obligation_budget_exits > 0);
    assert_eq!((t.gf2_packed_proofs, t.fresh_gates, t.cdcl_calls, t.word_program_ops), (1, 0, 0, 0));
}

#[test]
fn a_complete_sparse_miss_leaves_zero_tick_exhaustive_search_available() {
    let mut s = residual_solver();
    s.set_tick_limit(Some(0));
    s.set_exhaustive_limit(32);
    let x = s.declare_bv("x", 2);
    let y = s.declare_bv("y", 2);
    // or2 orders by term id. Reach the equality before the guard.
    let eq = s.eq(x, y);
    let off = s.declare_bool("off");
    let mut probes = vec![s.not(off); 4100];
    probes.push(s.or2(eq, off));
    s.begin_family();
    checked_sat(&mut s, &probes);
    let t = s.last_check_telemetry();
    assert!(t.obligation_budget_exits > 0 && t.exhaustive_points > 0);
    assert_eq!((t.gf2_packed_attempts, t.linear_work, t.cdcl_calls), (0, 0, 0));
}

#[test]
fn a_wide_positive_cannot_exhaust_the_sparse_disequality_scan() {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    let u = s.declare_bv("u", 16_385);
    let v = s.declare_bv("v", 16_385);
    let wide = s.eq(u, v);
    let a = s.declare_bv("a", 2048);
    let b = s.declare_bv("b", 2048);
    let c = s.declare_bv("c", 2048);
    let ab = s.bvxor(a, b);
    let bc = s.bvxor(b, c);
    let lhs = s.bvxor(ab, c);
    let rhs = s.bvxor(a, bc);
    let same = s.eq(lhs, rhs);
    let guard = s.declare_bool("guard");
    let mut probes = vec![guard; 4100];
    probes.extend([wide, s.not(same)]);
    s.begin_family();
    assert!(matches!(s.check_sat_assuming(&probes), SolveResult::Unsat(_)));
    let t = s.last_check_telemetry();
    assert!(t.obligation_budget_exits > 0);
    assert_eq!((t.gf2_attempts, t.gf2_packed_attempts, t.fresh_gates, t.cdcl_calls), (0, 0, 0, 0));
}

#[test]
fn deferred_positive_leaves_must_refute_the_whole_disjunction() {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    let (p, q) = parity_pair(&mut s, 2);
    let [first, second] = [1, 2].map(|mask| {
        let mask = s.bv_u64(mask, 2);
        let flipped = s.bvxor(q, mask);
        s.eq(p, flipped)
    });
    let either = s.or2(first, second);
    let off = s.declare_bool("off");
    let mut probes = vec![s.not(off); 4100];
    probes.push(either);
    s.begin_family();
    packed_unsat(&mut s, &probes);
    let t = s.last_check_telemetry();
    assert!(t.obligation_budget_exits > 0);
    assert_eq!((t.gf2_attempts, t.gf2_packed_proofs), (0, 2));

    // The first disjunct is still false. The second now has the opposite
    // polarity, and its assertion independently supplies a validated model.
    probes.pop();
    let not_second = s.not(second);
    probes.push(s.or2(first, not_second));
    probes.push(not_second);
    checked_sat(&mut s, &probes);
    assert_eq!(s.last_check_telemetry().cdcl_calls, 0);
}

#[test]
fn deferred_sparse_comparison_can_prove_a_single_wide_msb_flip() {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    let a = s.declare_bv("a", 2048);
    let b = s.declare_bv("b", 2048);
    let c = s.declare_bv("c", 2048);
    let ab = s.bvxor(a, b);
    let bc = s.bvxor(b, c);
    let lhs = s.bvxor(ab, c);
    let rhs = s.bvxor(a, bc);
    let one = s.bv_u64(1, 2048);
    let amount = s.bv_u64(2047, 2048);
    let mask = s.bvshl(one, amount);
    let flipped = s.bvxor(rhs, mask);
    let eq = s.eq(lhs, flipped);
    let guard = s.declare_bool("guard");
    let mut probes = vec![guard; 4100];
    probes.push(eq);
    s.begin_family();
    assert!(matches!(s.check_sat_assuming(&probes), SolveResult::Unsat(_)));
    let t = s.last_check_telemetry();
    assert!(t.obligation_budget_exits > 0);
    // Packing all 6144 input bits would hit the atom cap.
    assert_eq!((t.gf2_attempts, t.gf2_packed_attempts, t.fresh_gates, t.cdcl_calls), (0, 0, 0, 0));
}

#[test]
fn anchor_membership_exhaustion_does_not_skip_the_next_positive_equality() {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    for i in 0..16 {
        let a = s.declare_bv(&format!("a{i}"), 1);
        let b = s.declare_bv(&format!("b{i}"), 1);
        let eq = s.eq(a, b);
        let negative = s.not(eq);
        s.assert(negative);
    }
    let guard = s.declare_bool("guard");
    let mut probes = vec![guard; 4100];
    // Two bit comparisons and 16 mismatched anchor sorts per Eq. After
    // 3640 complete queries the 65536th comparison falls inside contains_anchor.
    for i in 0..3641 {
        let x = s.declare_bv(&format!("x{i}"), 2);
        let y = s.declare_bv(&format!("y{i}"), 2);
        probes.push(s.eq(x, y));
    }
    let (p, q) = parity_pair(&mut s, 2);
    let mask = s.bv_u64(1, 2);
    let flipped = s.bvxor(q, mask);
    probes.push(s.eq(p, flipped));
    s.begin_family();
    packed_unsat(&mut s, &probes);
    assert!(s.last_check_telemetry().obligation_budget_exits > 0);
}

#[test]
fn contradiction_scan_refutes_a_capped_positive_word_equality_after_the_obligation_budget() {
    let mut s = residual_solver();
    s.update_config(|config| config.gate_limit = 0);
    let (p, q) = parity_pair(&mut s, 2);
    let mask = s.bv_u64(1, 2);
    let flipped = s.bvxor(q, mask);
    let eq = s.eq(p, flipped);
    let guard = s.declare_bool("guard");
    let mut probes = vec![guard; 4100];
    probes.push(eq);
    s.begin_family();
    packed_unsat(&mut s, &probes);
    let t = s.last_check_telemetry();
    assert!(t.obligation_budget_exits > 0);
    assert_eq!((t.gf2_attempts, t.word_program_ops), (0, 0));
}

#[test]
fn contradiction_scan_reaches_a_disequality_beyond_the_boolean_obligation_budget() {
    let mut s = residual_solver();
    let (p, q) = parity_pair(&mut s, 1);
    let eq = s.eq(p, q);
    let bad = s.not(eq);
    let guard = s.declare_bool("guard");
    let mut probes = vec![guard; 4100];
    probes.push(bad);
    s.begin_family();
    packed_unsat(&mut s, &probes);
    let t = s.last_check_telemetry();
    assert!(t.obligation_budget_exits > 0);
    assert_eq!(t.gf2_attempts, 0);
}

#[test]
fn deep_left_deep_xor_uses_four_live_words_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(256 << 10)
        .spawn(|| {
            let mut s = residual_solver();
            s.update_config(|config| config.gf2_packed.max_packed_words = 4);
            let seed = s.declare_bv("seed", 1);
            let a = s.declare_bv("a", 1);
            let b = s.declare_bv("b", 1);
            let mut x = seed;
            for _ in 0..50_000 {
                x = s.bvxor(x, a);
                x = s.bvxor(x, b);
            }
            let eq = s.eq(x, seed);
            let bad = s.not(eq);
            packed_unsat(&mut s, &[bad]);
            assert!(s.last_check_telemetry().gf2_packed_work >= 100_000);
        })
        .unwrap()
        .join()
        .unwrap();
}
