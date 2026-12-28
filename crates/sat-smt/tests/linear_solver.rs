//! End-to-end algebraic verdicts, rollback and recovery. No propagation probe
//! or enumeration can mask an unintended fall-through to SAT here.

use sat_smt::gf2_linear::Gf2Limit;
use sat_smt::linear_bridge::BridgeLimit;
use sat_smt::{BvVal, Config, Format, LinearFallback, Model, Reason, SolveResult, Solver, Term};
use sat_types::Status;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

fn solver() -> Solver {
    Solver::with_config(Config { exhaustive_limit: 0, prop_steps: 0, ..Config::default() })
}

fn pin(s: &mut Solver, term: Term, value: u64) -> Term {
    let width = s.width(term);
    let c = s.bv_u64(value, width);
    s.eq(term, c)
}

fn checked(s: &Solver, result: SolveResult, probes: &[Term]) -> Model {
    let SolveResult::Sat(m) = result else { panic!("expected SAT: {result:?}, {:?}", s.stats()) };
    for &root in s.assertions().iter().chain(probes) {
        assert_eq!(m.eval_bool(s, root), Some(true), "{root:?}");
    }
    m
}

fn no_engine(s: &Solver) {
    assert_eq!((s.stats().gates, s.stats().sat_calls, s.stats().cdcl_ticks), (0, 0, 0), "{:?}", s.stats());
}

#[test]
fn nonunit_preserves_the_unconstrained_high_bit() {
    for multiply in [true, false] {
        let mut s = solver();
        let x = s.declare_bv("x", 3);
        let two = s.bv_u64(2, 3);
        let twice = if multiply { s.bvmul(x, two) } else { s.bvadd(x, x) };
        let high = s.extract(x, 2, 2);
        let high_one = pin(&mut s, high, 1);
        let even = pin(&mut s, twice, 2);
        let odd = pin(&mut s, twice, 1);
        s.assert(high_one);
        s.push();
        s.assert(even);
        let result = s.check_sat();
        let m = checked(&s, result, &[]);
        assert_eq!(m.eval_bv(&s, x), Some(BvVal::from_u64(5, 3)));
        assert_eq!(s.stats().linear_sat, 1);
        s.pop(1);
        s.assert(odd);
        assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
        no_engine(&s);
    }
}

#[test]
fn mixed_carry_mba_needs_mod_to_gf2_and_back() {
    let mut s = solver();
    let [x, y, z] = ["x", "y", "z"].map(|name| s.declare_bv(name, 5));
    let three = s.bv_u64(3, 5);
    let two = s.bv_u64(2, 5);
    let tx = s.bvmul(x, three);
    let ty = s.bvmul(y, three);
    let xy = s.bvxor(x, y);
    let xz = s.bvxor(x, z);
    let parity = s.bvxor(ty, z);
    let both = s.bvand(ty, z);
    let carry = s.bvmul(both, two);
    let mba = s.bvadd(parity, carry);
    for (term, value) in [(tx, 9), (xy, 5), (xz, 4)] {
        let fact = pin(&mut s, term, value);
        s.assert(fact);
    }
    let good = pin(&mut s, mba, 25);
    let bad = pin(&mut s, mba, 27);
    s.push();
    s.assert(good);
    let result = s.check_sat();
    let m = checked(&s, result, &[]);
    for (t, v) in [(x, 3), (y, 6), (z, 7)] {
        assert_eq!(m.eval_bv(&s, t), Some(BvVal::from_u64(v, 5)));
    }
    assert_eq!(s.stats().linear_sat, 1);
    assert!(s.stats().linear_exchanges >= 3 && s.stats().linear_rounds >= 3);
    assert!(s.stats().linear_limb_work > 0 && s.stats().linear_row_ops > 0);
    assert_eq!(s.stats().linear_work, s.last_check_telemetry().linear_work);
    s.pop(1);
    assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Unsat(_)));
    assert_eq!(s.stats().linear_unsat, 1);
    assert_eq!(s.stats().linear_work, s.telemetry().linear_work);
    no_engine(&s);
}

#[test]
fn immutable_bases_survive_conflict_different_pins_tick_limit_and_cancellation() {
    let mut s = solver();
    // The new column v sorts *before* existing columns but must extend both
    // systems without changing their cached pivot or provenance coordinates.
    let [v, x, y, z, u] = ["v", "x", "y", "z", "u"].map(|name| s.declare_bv(name, 5));
    let three = s.bv_u64(3, 5);
    let sum = s.bvxor(x, y);
    let tz = s.bvmul(three, z);
    let ring = s.bvadd(tz, u);
    let zv = s.bvadd(z, v);
    for (term, value) in [(sum, 5), (ring, 12)] {
        let base = pin(&mut s, term, value);
        s.assert(base);
    }
    s.begin_family();
    let cancel = Arc::new(AtomicBool::new(false));
    s.set_terminate_flag(cancel.clone());
    let mut probe =
        |xv, yv, zv_value| [pin(&mut s, x, xv), pin(&mut s, y, yv), pin(&mut s, z, zv_value), pin(&mut s, zv, 10)];
    let p1 = probe(1, 5, 3);
    let p2 = probe(1, 4, 3);
    let p3 = probe(7, 2, 2);
    let p4 = probe(3, 6, 4);
    let p5 = probe(6, 3, 1);
    assert!(matches!(s.check_sat_assuming(&p1), SolveResult::Unsat(_)));
    assert_eq!(s.stats().linear_unsat, 1);
    let check = |s: &mut Solver, p: &[Term], z_value: u64| {
        let result = s.check_sat_assuming(p);
        let m = checked(s, result, p);
        assert_eq!(m.eval_bv(s, u), Some(BvVal::from_u64(12 - 3 * z_value, 5)));
        assert_eq!(m.eval_bv(s, v), Some(BvVal::from_u64(10 - z_value, 5)));
    };
    check(&mut s, &p2, 3);
    check(&mut s, &p3, 2);
    let ticks = s.last_check_telemetry().linear_work;
    s.set_tick_limit(Some(ticks - 1));
    assert!(matches!(s.check_sat_assuming(&p3), SolveResult::Unknown(Reason::TickLimit)));
    assert_eq!(s.last_check_telemetry().linear_work, ticks - 1);
    assert_eq!(s.stats().linear_last_fallback, Some(LinearFallback::TickLimit));
    s.set_tick_limit(None);
    check(&mut s, &p5, 1);
    cancel.store(true, Ordering::Relaxed);
    assert!(matches!(s.check_sat_assuming(&p4), SolveResult::Unknown(Reason::Incomplete(why)) if why == "cancelled"));
    cancel.store(false, Ordering::Relaxed);
    check(&mut s, &p4, 4);
    let wrong = pin(&mut s, u, 1);
    assert!(matches!(s.check_sat_assuming(&[p4[2], wrong]), SolveResult::Unsat(_)));
    check(&mut s, &p3, 2);
    assert_eq!(s.last_check_telemetry().linear_work, ticks);
    assert_eq!(s.stats().linear_basis_builds, 1);
    assert_eq!(s.stats().linear_basis_reuses, 8);
    assert_eq!(s.stats().linear_sat, 5);
    assert_eq!(s.stats().linear_unsat, 2);
    no_engine(&s);
}

#[test]
fn family_re_pivots_lower_valuation_deltas_after_an_unfunded_first_probe() {
    let mut s = solver();
    let x = s.declare_bv("x", 3);
    let y = s.declare_bv("y", 3);
    let twice_x = s.bvadd(x, x);
    let twice_y = s.bvadd(y, y);
    let four_y = s.bvadd(twice_y, twice_y);
    let total = s.bvadd(twice_x, four_y);
    let base = pin(&mut s, total, 2);
    s.assert(base);
    s.begin_family();
    s.set_tick_limit(Some(0));
    assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::TickLimit)));
    s.set_tick_limit(None);
    for a in 0..8 {
        for b in 0..8 {
            let probes = [pin(&mut s, x, a), pin(&mut s, y, b)];
            let result = s.check_sat_assuming(&probes);
            if (2 * a + 4 * b) % 8 == 2 {
                checked(&s, result, &probes);
            } else {
                assert!(matches!(result, SolveResult::Unsat(_)), "{a}, {b}: {result:?}");
            }
            assert_eq!(s.last_check_telemetry().cdcl_calls, 0);
        }
    }
    assert_eq!(s.stats().linear_basis_builds, 1);
    assert_eq!(s.stats().linear_basis_reuses, 64);
}

#[test]
fn hard_normalizer_subcap_discards_the_whole_pass() {
    let mut s = solver();
    s.update_config(|config| {
        config.gate_limit = 0;
        config.eliminate_unconstrained = false;
    });
    let mut parity = s.declare_bv("x", 1);
    for i in 1..1500 {
        let v = s.declare_bv(&format!("v{i}"), 1);
        parity = s.bvxor(parity, v);
    }
    // Only 1501 columns, but the sorted intermediate forms allocate over
    // MAX_TOTAL_ATOMS entries before the final form can be published.
    let y = s.declare_bv("y", 1);
    let root = s.eq(parity, y);
    s.assert(root);
    assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::GateLimit)));
    assert_eq!(s.stats().linear_last_fallback, Some(LinearFallback::Limit(BridgeLimit::Gf2(Gf2Limit::Normalization))));
    assert_eq!((s.stats().linear_sat, s.stats().linear_unsat), (0, 0));
}

#[test]
fn opaque_product_can_refute_but_cannot_supply_a_closed_model() {
    let mut s = solver();
    let [x, y] = ["x", "y"].map(|name| s.declare_bv(name, 8));
    let product = s.bvmul(x, y);
    let three = s.bv_u64(3, 8);
    let tx = s.bvmul(x, three);
    let first = pin(&mut s, tx, 9);
    let second = pin(&mut s, tx, 6);
    let opaque = pin(&mut s, product, 12);
    s.assert(opaque);
    s.assert(first);
    assert!(matches!(s.check_sat_assuming(&[second]), SolveResult::Unsat(_)));
    assert_eq!(s.stats().linear_unsat, 1);
    no_engine(&s);
    let result = s.check_sat();
    let m = checked(&s, result, &[]);
    assert_eq!(m.eval_bv(&s, x), Some(BvVal::from_u64(3, 8)));
    assert_eq!(s.stats().linear_last_fallback, Some(LinearFallback::Open));
    assert_eq!(s.stats().linear_sat, 0);
    assert!(s.stats().sat_calls > 0);
}

#[test]
fn recovered_words_and_partial_pivots_preserve_nan_and_untouched_bits() {
    let mut s = solver();
    let nan = s.fp_nan(Format::F32);
    let bits = s.fp_to_ieee(nan);
    let x = s.declare_bv("x", 65);
    let y = s.declare_bv("y", 8);
    let three = s.bv_u64(3, 8);
    let ty = s.bvmul(y, three);
    let low = s.extract(x, 3, 0);
    let bound = s.bv_u64(u64::MAX, 65);
    let high = s.bvugt(x, bound);
    s.assert(high);
    for (term, value) in [(bits, 0xffc0_1234), (ty, 21)] {
        let root = pin(&mut s, term, value);
        s.assert(root);
    }
    for value in [10, 3] {
        let probe = pin(&mut s, low, value);
        let result = s.check_sat_assuming(&[probe]);
        let m = checked(&s, result, &[probe]);
        assert_eq!(m.assigned(), [x, y]);
        assert_eq!(m.eval_bv(&s, bits), Some(BvVal::from_u64(0xffc0_1234, 32)));
        assert_eq!(m.eval_bv(&s, y), Some(BvVal::from_u64(7, 8)));
        assert!(m.eval_bv(&s, x).unwrap().bit(64));
    }
    assert_eq!(s.stats().linear_eliminated_bits, 8);
    assert_eq!(s.stats().linear_eliminated_words, 2);
    assert_eq!(s.stats().linear_sat, 0);
    assert!(s.stats().sat_calls > 0);
}

#[test]
fn projection_charges_before_rebuilding_a_deep_residual_and_preserves_the_arena_limit() {
    use sat_smt::Sort;
    let mut s = solver();
    s.update_config(|config| config.gate_limit = 0);
    let x = s.declare_bv("x", 8);
    let y = s.declare_bv("y", 8);
    let three = s.bv_u64(3, 8);
    let triple = s.bvmul(x, three);
    let pivot = pin(&mut s, triple, 9);
    s.assert(pivot);
    let f = s.declare_fun("f", &[Sort::BitVec(8)], Sort::BitVec(8));
    let mut chain = x;
    for _ in 0..512 {
        chain = s.apply(f, &[chain]);
    }
    let guard = s.bvult(chain, y);
    s.assert(guard);

    // Price the same algebraic scope without applying its recovery plan.
    s.update_config(|config| config.eliminate_unconstrained = false);
    assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::GateLimit)));
    let bridge = s.last_check_telemetry().linear_work;
    s.update_config(|config| config.eliminate_unconstrained = true);
    let before = s.len();
    let budget = bridge + 64;
    s.set_tick_limit(Some(budget));
    assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::TickLimit)));
    assert_eq!(s.last_check_telemetry().linear_work, budget);
    assert_eq!(s.stats().linear_eliminated_words, 0);
    assert!(s.len() <= before + 1, "no f(3) chain should be built while still descending");

    // With ticks but very few slots, abandon the projection and reach the
    // residual gate limit. Even the interrupted substitution is charged.
    s.set_tick_limit(None);
    let cap = s.len() + 8;
    s.set_term_limit(Some(cap as u64));
    assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::GateLimit)));
    assert!(s.len() <= cap);
    assert!(s.last_check_telemetry().linear_work > budget);
    assert_eq!(s.stats().linear_eliminated_words, 0);

    s.set_term_limit(Some(Config::default().term_limit));
    assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::GateLimit)));
    assert_eq!(s.stats().linear_eliminated_words, 1);
    assert!(s.len() >= before + 512);
}

#[test]
fn local_caps_fall_through_without_partial_recovery_or_lost_budget() {
    let mut s = solver();
    let x = s.declare_bv("x", 8);
    let three = s.bv_u64(3, 8);
    let product = s.bvmul(x, three);
    let root = pin(&mut s, product, 21);
    s.assert(root);
    s.update_config(|config| config.linear.as_mut().unwrap().gf2.max_nodes = 0);
    let result = s.check_sat();
    checked(&s, result, &[]);
    assert!(s.stats().sat_calls > 0 && s.stats().linear_work > 0);
    assert_eq!(s.stats().linear_eliminated_words, 0);
    assert_eq!(s.stats().linear_fallbacks, 1);
    assert_eq!(s.stats().linear_last_fallback, Some(LinearFallback::Limit(BridgeLimit::Gf2(Gf2Limit::Normalization))));
    let spent = s.last_check_telemetry().linear_work;
    s.set_tick_limit(Some(spent));
    assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::TickLimit)));
    s.set_tick_limit(None);
    s.update_config(|config| config.linear = Config::default().linear);
    let result = s.check_sat();
    checked(&s, result, &[]);
    assert_eq!(s.stats().linear_sat, 1);
    assert_eq!(s.last_check_telemetry().cdcl_calls, 0);
}

#[derive(Clone, Default)]
struct Proof(Arc<Mutex<Vec<u8>>>);

impl Write for Proof {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn certified_cnf_keeps_the_original_circuit_and_a_replayable_refutation() {
    let mut s = solver();
    let x = s.declare_bv("x", 5);
    let three = s.bv_u64(3, 5);
    let product = s.bvmul(x, three);
    let a = pin(&mut s, product, 9);
    let b = pin(&mut s, product, 12);
    s.assert(a);
    let before = s.certified_cnf(0).unwrap();
    s.begin_family();
    assert!(matches!(s.check_sat_assuming(&[b]), SolveResult::Unsat(_)));
    let after = s.certified_cnf(0).unwrap();
    assert_eq!(before.cnf(), after.cnf());
    let mut sat = sat_cdcl::Solver::default();
    sat.add_cnf(after.cnf());
    assert_eq!(sat.solve(), Status::Sat);
    let bits: Vec<bool> = (0..after.cnf().num_vars())
        .map(|i| sat.model_value(sat_types::Var::from_index(i).positive()) == Some(true))
        .collect();
    let model = s.certified_model(&after, &bits).unwrap();
    assert_eq!(model.eval_bool(&s, b), Some(false));
    s.assert(b);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
    assert_eq!(s.stats().linear_unsat, 2);
    no_engine(&s);
    s.update_config(|config| config.gate_limit = 0);
    assert_eq!(s.certified_cnf(0).err(), Some(Reason::GateLimit));
    s.update_config(|config| config.gate_limit = 10_000);
    let cert = s.certified_cnf(0).unwrap();
    let proof = Proof::default();
    let mut sat = sat_cdcl::Solver::new(sat_cdcl::Config::baseline());
    sat.set_proof(Box::new(proof.clone()), sat_cdcl::ProofFormat::Text);
    sat.add_cnf(cert.cnf());
    assert_eq!(sat.solve(), Status::Unsat);
    sat.finish_proof().unwrap();
    let bytes = proof.0.lock().unwrap();
    sat_testkit::rup::check_drup(cert.cnf(), std::str::from_utf8(&bytes).unwrap()).unwrap();
}
