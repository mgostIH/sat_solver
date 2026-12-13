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
