//! Word-level miters and sibling checks from IR verification. Zero gates
//! distinguish an algebraic proof from an accidental small CDCL proof.
use sat_smt::{BvVal, Config, MAX_WIDTH, Reason, SolveResult, Solver, Term, UnsatCert};

fn engine() -> Solver {
    Solver::with_config(Config { exhaustive_limit: 0, prop_steps: 0, ..Config::default() })
}

fn prove(s: &mut Solver, a: Term, b: Term) {
    let eq = s.eq(a, b);
    let bad = s.not(eq);
    assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert_eq!(s.stats().gates, 0);
    assert_eq!(s.stats().sat_calls, 0);
}

#[test]
fn modular_identities_cross_limb_boundaries() {
    for w in [1, 2, 7, 8, 31, 32, 63, 64, 65, 127, 128, 129, MAX_WIDTH] {
        let mut s =
            Solver::with_config(Config { exhaustive_limit: 0, prop_steps: 0, gate_limit: 0, ..Config::default() });
        let (x, y) = (s.declare_bv("x", w), s.declare_bv("y", w));
        let one = s.bv_u64(1, w);
        let xor = s.bvxor(x, y);
        let common = s.bvand(x, y);
        let carry = s.bvshl(common, one);
        let sum = s.bvadd(x, y);
        let alternative = s.bvadd(xor, carry);
        prove(&mut s, sum, alternative);
        let nx = s.bvnot(x);
        let borrow = s.bvand(nx, y);
        let twice = s.bvshl(borrow, one);
        let difference = s.bvsub(x, y);
        let alternative = s.bvsub(xor, twice);
        prove(&mut s, difference, alternative);
        let k = s.bv_u64(0x5a5a, w);
        let nk = s.bvnot(k);
        let set = s.bvor(x, k);
        let clear = s.bvand(x, nk);
        let delta = s.bvsub(set, clear);
        prove(&mut s, delta, k);
        let left = s.bvmul(sum, x);
        let (xx, xy) = (s.bvmul(x, x), s.bvmul(x, y));
        let right = s.bvadd(xx, xy);
        prove(&mut s, left, right);
    }
}

#[test]
fn strided_difference_is_preserved_but_a_sparse_change_is_not() {
    let mut s = engine();
    let (p0, p, i0, i) =
        (s.declare_bv("base", 32), s.declare_bv("p", 32), s.declare_bv("initial", 32), s.declare_bv("i", 32));
    let (one, stride) = (s.bv_u64(1, 32), s.bv_u64(13, 32));
    let offset = s.bvsub(p, p0);
    let distance = s.bvsub(i, i0);
    let scaled = s.bvmul(distance, stride);
    let invariant = s.eq(offset, scaled);
    s.assert(invariant);
    s.begin_family();
    let next_i = s.bvadd(i, one);
    let next_p = s.bvadd(p, stride);
    let distance = s.bvsub(next_i, i0);
    let scaled = s.bvmul(stride, distance);
    let expected = s.bvadd(p0, scaled);
    prove(&mut s, next_p, expected);
    let target = s.bv_u64(0x1234_5678, 32);
    let trigger = s.eq(i, target);
    let changed = s.ite(trigger, p, next_p);
    let same = s.eq(next_p, changed);
    let bad = s.not(same);
    let result = s.check_sat_assuming(&[bad]);
    let model = result.model().expect("sparse counterexample");
    assert_eq!(model.eval_bool(&s, trigger), Some(true));
    assert_eq!(model.eval_bool(&s, invariant), Some(true));
}

#[test]
fn no_cancellation_through_nonunits_extensions_or_shifts() {
    let mut s = engine();
    let x = s.declare_bv("x", 8);
    let (one, six) = (s.bv_u64(1, 8), s.bv_u64(6, 8));
    let six_x = s.bvmul(x, six);
    let next = s.bvadd(six_x, one);
    let zero = s.bv_zero(8);
    let impossible = s.eq(next, zero);
    assert!(matches!(s.check_sat_assuming(&[impossible]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert_eq!(s.stats().sat_calls, 0);
    let wraps = s.eq(six_x, zero);
    let eq = s.eq(x, zero);
    let nonzero = s.not(eq);
    let result = s.check_sat_assuming(&[wraps, nonzero]);
    assert_eq!(result.model().expect("nonunit").eval_bv(&s, x), Some(BvVal::from_u64(128, 8)));
    let low = s.extract(x, 6, 0);
    let logical = s.bvlshr(x, one);
    let arithmetic = s.bvashr(x, one);
    let dynamic = s.bvshl(x, x);
    for alternative in [s.zext(low, 1), s.sext(low, 1), logical, arithmetic, dynamic] {
        let equal = s.eq(x, alternative);
        let bad = s.not(equal);
        assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Sat(_)));
    }
}

#[test]
fn sibling_probes_share_gates_not_assumptions() {
    fn sweep() -> (u64, u64) {
        let mut s = engine();
        let (x, y) = (s.declare_bv("x", 32), s.declare_bv("y", 32));
        let sum = s.bvadd(x, y);
        let bound = s.bv_u64(12345, 32);
        let guard = s.bvult(sum, bound);
        s.push();
        s.assert(guard);
        s.begin_family();
        s.set_tick_limit(Some(0));
        let opposite = s.not(guard);
        assert!(matches!(s.check_sat_assuming(&[opposite]), SolveResult::Unknown(Reason::TickLimit)));
        s.set_tick_limit(Some(1_000_000));
        let above = s.bvugt(sum, bound);
        assert!(matches!(s.check_sat_assuming(&[above]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
        let zero = s.bv_zero(32);
        let at_zero = s.eq(sum, zero);
        let positive = s.not(at_zero);
        let mut gates = None;
        for probe in [at_zero, positive, at_zero] {
            let answer = s.check_sat_assuming(&[probe]);
            let m = answer.model().expect("probe must not leak");
            assert_eq!(m.eval_bool(&s, guard), Some(true));
            assert_eq!(m.eval_bool(&s, probe), Some(true));
            assert_eq!(*gates.get_or_insert(s.stats().gates), s.stats().gates);
        }
        s.pop(1);
        assert!(s.check_sat_assuming(&[opposite]).model().is_some());
        s.assert(opposite);
        s.begin_family();
        assert!(matches!(s.check_sat_assuming(&[guard]), SolveResult::Unsat(_)));
        s.reset_assertions();
        s.begin_family();
        assert!(s.check_sat_assuming(&[guard]).model().is_some());
        s.assert(opposite);
        assert!(matches!(s.check_sat_assuming(&[guard]), SolveResult::Unsat(_)));
        (s.stats().gates, s.stats().cdcl_ticks)
    }
    assert_eq!(sweep(), sweep());
}

#[test]
fn cancelled_exhaustive_family_probe_is_neither_a_refutation_nor_a_sibling_assumption() {
    use sat_smt::{CpuWordEvaluator, Program, WordEvaluator, WordSearch};
    use std::cell::Cell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    // Cancel during the real CPU search, deterministically after a batch.
    // Clear the flag before returning so the solver's postflight check
    // cannot mask a mistaken Interrupted -> Exhausted conversion.
    struct CancelAfterBatch(Arc<AtomicBool>);
    impl WordEvaluator for CancelAfterBatch {
        fn name(&self) -> &'static str {
            "cancel-after-batch"
        }

        fn search(&mut self, program: &Program, domains: &[Vec<u64>], cancelled: &dyn Fn() -> bool) -> WordSearch {
            let started = Cell::new(false);
            let result = CpuWordEvaluator.search(program, domains, &|| {
                if started.replace(true) {
                    self.0.store(true, Ordering::Relaxed);
                }
                cancelled()
            });
            self.0.store(false, Ordering::Relaxed);
            assert!(matches!(result, WordSearch::Interrupted { points: 1..65_536 }));
            result
        }
    }

    let setup = || {
        let mut s = Solver::new();
        let x = s.declare_bv("x", 32);
        let square = s.bvmul(x, x);
        let bound = s.bv_u64(65_536, 32);
        let small = s.bvult(x, bound);
        s.assert(small);
        let probes = [2, 3, 1].map(|n| {
            let value = s.bv_u64(n, 32);
            s.eq(square, value)
        });
        (s, probes)
    };
    let (mut s, [impossible, sibling, possible]) = setup();
    s.begin_family();
    let flag = Arc::new(AtomicBool::new(false));
    s.set_terminate_flag(flag.clone());
    s.set_word_evaluator(Box::new(CancelAfterBatch(flag)));
    assert!(matches!(
        s.check_sat_assuming(&[impossible]),
        SolveResult::Unknown(Reason::Incomplete(reason)) if reason == "cancelled"
    ));
    assert!((1..65_536).contains(&s.last_check_telemetry().exhaustive_points));
    assert_eq!(s.stats().sat_calls, 0);

    assert!(s.last_check_telemetry().family_active);
    s.set_word_evaluator(Box::new(CpuWordEvaluator));
    let (mut fresh, [_, fresh_sibling, _]) = setup();
    let SolveResult::Unsat(cert) = fresh.check_sat_assuming(&[fresh_sibling]) else { panic!("3 is not a square") };
    assert_eq!(cert, UnsatCert::Exhaustive { domain_size: 65_536 });
    assert!(matches!(s.check_sat_assuming(&[sibling]), SolveResult::Unsat(actual) if actual == cert));

    // Neither impossible sibling can remain in the evaluation or validation roots.
    let answer = s.check_sat_assuming(&[possible]);
    let m = answer.model().expect("a square of 1 after cancellation");
    assert_eq!(m.eval_bool(&s, possible), Some(true));
    assert_eq!(m.eval_bool(&s, s.assertions()[0]), Some(true));
    assert!(matches!(s.check_sat_assuming(&[impossible]), SolveResult::Unsat(actual) if actual == cert));
}

#[test]
fn family_exhaustion_and_eager_proofs_have_separate_roots() {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 4);
    let xx = s.bvmul(x, x);
    let two = s.bv_u64(2, 4);
    let impossible = s.eq(xx, two);
    s.begin_family();
    assert!(matches!(
        s.check_sat_assuming(&[impossible]),
        SolveResult::Unsat(UnsatCert::Exhaustive { domain_size: 16 })
    ));
    let cnf = s.certified_cnf(0).expect("base only");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::default());
    cdcl.add_cnf(cnf.cnf());
    assert_eq!(cdcl.solve(), sat_types::Status::Sat);
    s.end_family();
    assert!(s.check_sat().model().is_some());
}

#[test]
fn array_witnesses_are_not_public_probe_inputs() {
    let mut s = engine();
    let a = s.declare_array("a", 16, 8);
    let b = s.declare_array("b", 16, 8);
    // Internal-looking names are legal public declarations.
    let i = s.declare_bv("ext!2", 16);
    let j = s.declare_bv("generic!16", 16);
    let apart = s.bvult(i, j);
    let equal = s.eq(a, b);
    let different = s.not(equal);
    s.assert(apart);
    s.begin_family();
    let first = s.check_sat_assuming(&[equal]);
    let inputs = first.model().expect("equal arrays").assigned();
    let mut probes = vec![different];
    for &k in &inputs {
        if s.sort(k).is_bv() {
            let (ak, bk) = (s.select(a, k), s.select(b, k));
            probes.push(s.eq(ak, bk));
        }
    }
    let second = s.check_sat_assuming(&probes);
    let model = second.model().expect("arrays may differ at an unobserved index");
    assert!(probes.iter().all(|&p| model.eval_bool(&s, p) == Some(true)));
    assert_eq!(inputs, [a, b, i, j]);
    assert_eq!(model.assigned(), inputs);
}

#[test]
fn interrupted_store_discovery_and_cached_roots_respect_gate_limits() {
    for lifetime in [true, false] {
        let mut s = engine();
        if lifetime {
            s.update_config(|config| config.gate_limit = 0);
        } else {
            s.set_tick_limit(Some(2));
        }
        let a = s.declare_array("a", 16, 8);
        let (i, j) = (s.declare_bv("i", 16), s.declare_bv("j", 16));
        let (x, y) = (s.declare_bv("x", 8), s.declare_bv("y", 8));
        let v = s.bvxor(x, y);
        let updated = s.store(a, j, v);
        let read = s.select(updated, i);
        let zero = s.bv_zero(8);
        let goal = s.eq(read, zero);
        s.begin_family();
        if lifetime {
            for _ in 0..2 {
                assert!(matches!(s.check_sat_assuming(&[goal]), SolveResult::Unknown(Reason::GateLimit)));
                assert_eq!(s.stats().gates, 0);
            }
            assert!(s.check_sat().model().is_some(), "the empty sibling needs no gates");
        } else {
            assert!(matches!(s.check_sat_assuming(&[goal]), SolveResult::Unknown(Reason::TickLimit)));
            s.set_tick_limit(None);
            let hit = s.eq(i, j);
            let same = s.eq(x, y);
            let different = s.not(same);
            assert!(matches!(s.check_sat_assuming(&[goal, hit, different]), SolveResult::Unsat(_)));
            assert!(s.check_sat_assuming(&[goal, hit, same]).model().is_some());
        }
    }
    let mut s = engine();
    // Force the XOR through the blaster, not the closed parity solver.
    s.update_config(|config| {
        config.gate_limit = 0;
        config.linear = None;
    });
    let (a, b) = (s.declare_bool("a"), s.declare_bool("b"));
    let root = s.xor(a, b);
    s.begin_family();
    for _ in 0..2 {
        assert!(matches!(s.check_sat_assuming(&[root]), SolveResult::Unknown(Reason::GateLimit)));
    }
}

#[test]
fn an_interrupted_extensionality_lemma_is_completed_before_search() {
    let mut s = engine();
    let (a, b) = (s.declare_array("a", 16, 8), s.declare_array("b", 16, 8));
    let equal = s.eq(a, b);
    let different = s.not(equal);
    s.begin_family();
    s.set_tick_limit(Some(2));
    assert!(matches!(s.check_sat_assuming(&[different]), SolveResult::Unknown(Reason::TickLimit)));
    s.set_tick_limit(None);
    let result = s.check_sat_assuming(&[different]);
    let m = result.model().expect("completed witness");
    assert_eq!(m.eval_bool(&s, equal), Some(false));
    assert_eq!(m.assigned(), [a, b]);
}

#[test]
fn initialization_is_part_of_the_first_check_budget() {
    let mut s = engine();
    s.update_config(|config| config.linear = None); // Measure CDCL initialization, not algebraic work.
    let x = s.declare_bool("x");
    let nx = s.not(x);
    s.begin_family();
    s.set_tick_limit(Some(2));
    assert!(matches!(s.check_sat_assuming(&[x, nx]), SolveResult::Unknown(Reason::TickLimit)));
    assert!(s.stats().cdcl_ticks > 2);
    s.set_tick_limit(Some(1000));
    assert!(matches!(s.check_sat_assuming(&[x, nx]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
}

#[test]
fn family_rewrites_preserve_the_base_and_do_not_leak() {
    let mut s = engine();
    s.update_config(|config| config.gate_limit = 31);
    let (x, y, z) = (s.declare_bv("x", 32), s.declare_bv("y", 32), s.declare_bv("z", 32));
    let (zero, one) = (s.bv_zero(32), s.bv_u64(1, 32));
    let fixed = s.eq(x, zero);
    let next = s.bvadd(y, one);
    let definition = s.eq(z, next);
    let prod = s.bvmul(x, y);
    let impossible = s.eq(prod, one);
    s.assert(fixed);
    s.assert(definition);
    s.begin_family();
    assert!(matches!(s.check_sat_assuming(&[impossible]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    let back = s.bvsub(z, one);
    prove(&mut s, back, y);
    assert_eq!(s.assertions(), &[fixed, definition]);
    s.reset_assertions();
    s.begin_family();
    // Reset must retire the cached zero and the definition as well.
    let x_one = s.eq(x, one);
    let result = s.check_sat_assuming(&[x_one]);
    assert_eq!(result.model().expect("fresh base").eval_bool(&s, fixed), Some(false));
}

#[test]
fn family_caches_residual_products_after_cancellation() {
    let mut s = engine();
    s.update_config(|config| config.gate_limit = 0);
    let [a, b, c, d, e, k] = ["a", "b", "c", "d", "e", "k"].map(|name| s.declare_bv(name, 32));
    let sort = sat_smt::Sort::BitVec(32);
    let f = s.declare_fun("f", &[sort], sort);
    let fk = s.apply(f, &[k]);
    let (bc, de) = (s.bvmul(b, c), s.bvmul(d, e));
    for product in [bc, de] {
        let sum = s.bvadd(a, product);
        let root = s.eq(fk, sum);
        s.assert(root);
    }
    s.begin_family();
    prove(&mut s, bc, de);
}

#[test]
fn family_matches_before_expanding_a_large_definition() {
    let mut s = engine();
    s.update_config(|config| config.gate_limit = 0);
    let [x, y, z] = ["x", "y", "z"].map(|name| s.declare_bv(name, 32));
    let mut sum = s.bv_zero(32);
    for _ in 0..40 {
        let v = s.declare_bv("v", 32);
        sum = s.bvadd(sum, v);
    }
    let root = s.eq(x, sum);
    s.assert(root);
    s.begin_family();
    let (xz, yz) = (s.bvadd(x, z), s.bvsub(y, z));
    let (lhs, rhs) = (s.bvadd(xz, yz), s.bvadd(sum, y));
    prove(&mut s, lhs, rhs);
}
