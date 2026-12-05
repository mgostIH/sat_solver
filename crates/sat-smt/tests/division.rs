//! Division and remainder against the SMT-LIB2 definitions in `BvVal`.
//!
//! Every operand shape the rewriter or the divider treats specially (constant divisors
//! and dividends, zero- and sign-extended operands, equal operands) is compared with a
//! full input table at small widths, and edge values (zero, one, `-1`, `INT_MIN`,
//! non-power-of-two constants, leading-zero operands) are compared at widths up to 128
//! bits. Each comparison runs in the incremental engine with lazy dividers, with eager
//! dividers, and through the eager certified CNF with a checked DRAT proof.

use sat_cdcl::ProofFormat;
use sat_smt::{BvVal, Config, SolveResult, Solver, Term};
use sat_testkit::rup::check_drat;
use std::io::Write;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug)]
enum Op {
    Udiv,
    Urem,
    Sdiv,
    Srem,
    Smod,
}

const OPS: [Op; 5] = [Op::Udiv, Op::Urem, Op::Sdiv, Op::Srem, Op::Smod];

impl Op {
    fn term(self, s: &mut Solver, a: Term, b: Term) -> Term {
        match self {
            Op::Udiv => s.bvudiv(a, b),
            Op::Urem => s.bvurem(a, b),
            Op::Sdiv => s.bvsdiv(a, b),
            Op::Srem => s.bvsrem(a, b),
            Op::Smod => s.bvsmod(a, b),
        }
    }

    fn eval(self, a: &BvVal, b: &BvVal) -> BvVal {
        match self {
            Op::Udiv => a.udiv(b),
            Op::Urem => a.urem(b),
            Op::Sdiv => a.sdiv(b),
            Op::Srem => a.srem(b),
            Op::Smod => a.smod(b),
        }
    }
}

/// Exhaustive evaluation and unconstrained elimination off: the divider decides.
fn engine(lazy_division_width: u32) -> Config {
    Config {
        exhaustive_limit: 0,
        prop_steps: 0,
        eliminate_unconstrained: false,
        lazy_division_width,
        ..Config::default()
    }
}

/// Lazy dividers at every width, then eager ones.
const ENGINES: [u32; 2] = [1, u32::MAX];

#[derive(Clone, Default)]
struct Proof(Arc<Mutex<Vec<u8>>>);

impl Write for Proof {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The assertions are UNSAT through the eager CNF, with a checked DRAT proof.
fn assert_certified_unsat(s: &mut Solver, what: &str) {
    let cert = s.certified_cnf(0).expect("eager encoding");
    let proof = Proof::default();
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::default());
    cdcl.set_proof(Box::new(proof.clone()), ProofFormat::Text);
    cdcl.add_cnf(cert.cnf());
    assert_eq!(cdcl.solve(), sat_types::Status::Unsat, "{what}");
    cdcl.finish_proof().unwrap();
    let text = String::from_utf8(proof.0.lock().unwrap().clone()).unwrap();
    check_drat(cert.cnf(), &text).unwrap_or_else(|e| panic!("{what}: bad proof: {e}"));
}

/// An operand built from a declared input: the shapes the encoder special-cases.
#[derive(Clone, Copy, Debug)]
enum Shape {
    /// A declared constant of the operation's width.
    Free,
    /// A declared constant of `width - k` bits, zero-extended.
    Zext(u32),
    /// A declared constant of `width - k` bits, sign-extended.
    Sext(u32),
    /// The constant `v`.
    Const(u64),
}

impl Shape {
    fn input_width(self, w: u32) -> u32 {
        match self {
            Shape::Free => w,
            Shape::Zext(k) | Shape::Sext(k) => w - k,
            Shape::Const(_) => 0,
        }
    }

    fn term(self, s: &mut Solver, input: Option<Term>, w: u32) -> Term {
        match (self, input) {
            (Shape::Free, Some(x)) => x,
            (Shape::Zext(k), Some(x)) => s.zext(x, k),
            (Shape::Sext(k), Some(x)) => s.sext(x, k),
            (Shape::Const(v), _) => s.bv_u64(v, w),
            _ => unreachable!("an input shape needs its input"),
        }
    }

    fn value(self, input: u64, w: u32) -> BvVal {
        match self {
            Shape::Free => BvVal::from_u64(input, w),
            Shape::Zext(k) => BvVal::from_u64(input, w - k).zero_extend(k),
            Shape::Sext(k) => BvVal::from_u64(input, w - k).sign_extend(k),
            Shape::Const(v) => BvVal::from_u64(v, w),
        }
    }
}

/// `op(shape_a(x), shape_b(y))` (or `op(x, x)` when `same`) differs from a table of
/// the reference values over every input: UNSAT in every engine.
fn table_agrees(w: u32, op: Op, sa: Shape, sb: Shape, same: bool, certify: bool) {
    let what = format!("{op:?} at {w} bits on {sa:?}, {sb:?} (same: {same})");
    let wa = sa.input_width(w);
    let wb = if same { 0 } else { sb.input_width(w) };
    let build = |s: &mut Solver| -> Term {
        let x = (wa > 0).then(|| s.declare_bv("x", wa));
        let y = (wb > 0).then(|| s.declare_bv("y", wb));
        let a = sa.term(s, x, w);
        let b = if same { a } else { sb.term(s, y, w) };
        let t = op.term(s, a, b);
        // The table: nested ite over every input pair, last pair as the default.
        let mut table: Option<Term> = None;
        for i in 0..1u64 << wa {
            for j in 0..1u64 << wb {
                let av = sa.value(i, w);
                let bv = if same { av.clone() } else { sb.value(j, w) };
                let want = s.bv(op.eval(&av, &bv));
                table = Some(match table {
                    None => want,
                    Some(rest) => {
                        let mut hit = s.tt();
                        if let Some(x) = x {
                            let c = s.bv_u64(i, wa);
                            let e = s.eq(x, c);
                            hit = s.and2(hit, e);
                        }
                        if let Some(y) = y {
                            let c = s.bv_u64(j, wb);
                            let e = s.eq(y, c);
                            hit = s.and2(hit, e);
                        }
                        s.ite(hit, want, rest)
                    }
                });
            }
        }
        let equal = s.eq(t, table.expect("at least one row"));
        s.not(equal)
    };
    for lazy in ENGINES {
        let mut s = Solver::with_config(engine(lazy));
        let differ = build(&mut s);
        s.assert(differ);
        let r = s.check_sat();
        assert!(matches!(r, SolveResult::Unsat(_)), "{what}, lazy width {lazy}: {r:?}");
    }
    if certify {
        let mut s = Solver::with_config(engine(u32::MAX));
        let differ = build(&mut s);
        s.assert(differ);
        assert_certified_unsat(&mut s, &what);
    }
}

#[test]
fn small_widths_agree_with_the_reference_on_every_input() {
    for w in [1u32, 2, 3, 5] {
        let certify = w <= 3;
        let mut shapes = vec![(Shape::Free, Shape::Free)];
        // Every constant divisor and dividend.
        for c in 0..1u64 << w {
            shapes.push((Shape::Free, Shape::Const(c)));
            shapes.push((Shape::Const(c), Shape::Free));
        }
        // Leading zeros and sign copies on either side or both.
        for k in 1..w {
            shapes.push((Shape::Zext(k), Shape::Zext(k)));
            shapes.push((Shape::Zext(k), Shape::Free));
            shapes.push((Shape::Free, Shape::Zext(k)));
            shapes.push((Shape::Sext(k), Shape::Sext(k)));
            shapes.push((Shape::Sext(k), Shape::Free));
            shapes.push((Shape::Free, Shape::Sext(k)));
            shapes.push((Shape::Zext(k), Shape::Sext(k)));
        }
        for op in OPS {
            table_agrees(w, op, Shape::Free, Shape::Free, true, certify);
            for &(sa, sb) in &shapes {
                table_agrees(w, op, sa, sb, false, certify);
            }
        }
    }
}

fn edge_values(w: u32) -> Vec<BvVal> {
    let ones = BvVal::ones(w);
    let int_min = BvVal::zero(w).not().lshr_const(1).not();
    let int_max = int_min.not();
    let mut values = vec![
        BvVal::zero(w),
        BvVal::from_u64(1, w),
        BvVal::from_u64(3, w),
        BvVal::from_u64(10, w),
        ones.clone(),
        ones.sub(&BvVal::from_u64(6, w)),
        int_min.clone(),
        int_min.add(&BvVal::from_u64(1, w)),
        int_max,
        // A non-power-of-two constant with leading zeros, and a wide odd one.
        BvVal::from_u64(0x9e37_79b9, w).lshr_const(w / 2),
        BvVal::from_limbs(w, &[0x9e37_79b9_7f4a_7c15, 0xc2b2_ae3d_27d4_eb4f]),
    ];
    values.dedup();
    values
}

/// `x` and `y` pinned through `3x = 3a`, which the rewriter does not solve, so the
/// divider (lazy or eager) computes the value; `op(x, y)` is forced to the reference.
#[test]
fn edge_values_are_forced_up_to_128_bits() {
    for w in [7u32, 8, 32, 64, 128] {
        let values = edge_values(w);
        let three = BvVal::from_u64(3, w);
        for op in OPS {
            for lazy in ENGINES {
                let mut s = Solver::with_config(engine(lazy));
                let (x, y) = (s.declare_bv("x", w), s.declare_bv("y", w));
                let k3 = s.bv(three.clone());
                let (x3, y3) = (s.bvmul(x, k3), s.bvmul(y, k3));
                let t = op.term(&mut s, x, y);
                for a in &values {
                    for b in &values {
                        let what = format!("{op:?} at {w} bits, lazy width {lazy}: {a:?} {b:?}");
                        let want = op.eval(a, b);
                        let ca = s.bv(a.mul(&three));
                        let cb = s.bv(b.mul(&three));
                        let pa = s.eq(x3, ca);
                        let pb = s.eq(y3, cb);
                        let r = s.check_sat_assuming(&[pa, pb]);
                        let value = r.model().and_then(|m| m.eval_bv(&s, t));
                        assert_eq!(value.as_ref(), Some(&want), "{what}: {r:?}");
                        let k = s.bv(want);
                        let same = s.eq(t, k);
                        let other = s.not(same);
                        let r = s.check_sat_assuming(&[pa, pb, other]);
                        assert!(matches!(r, SolveResult::Unsat(_)), "{what}: {r:?}");
                    }
                }
            }
        }
    }
}

/// The eager CNF of pinned operands proves the reference value with a checked proof,
/// for symbolic, constant and leading-zero divisors.
#[test]
fn certified_dividers_prove_edge_values() {
    for w in [32u32, 64, 128] {
        let values = edge_values(w);
        let pairs = [
            (BvVal::zero(w), BvVal::zero(w)),
            (values[4].clone(), BvVal::zero(w)),
            (values[6].clone(), values[4].clone()),
            (values[10].clone(), values[3].clone()),
            (values[9].clone(), values[2].clone()),
            (values[7].clone(), values[10].clone()),
        ];
        for op in OPS {
            for (a, b) in &pairs {
                let want = op.eval(a, b);
                for (shape, half) in [("free", w), ("zero-extended", w / 2)] {
                    if half < w && (!a.lshr_const(half).is_zero() || !b.lshr_const(half).is_zero()) {
                        continue;
                    }
                    for constant_divisor in [false, true] {
                        let what = format!("{op:?} at {w} bits, {shape}, constant divisor {constant_divisor}");
                        let mut s = Solver::with_config(engine(u32::MAX));
                        let x = s.declare_bv("x", half);
                        let xa = s.zext(x, w - half);
                        let ca = s.bv(a.extract(half - 1, 0));
                        let pin = s.eq(x, ca);
                        s.assert(pin);
                        let yb = if constant_divisor {
                            s.bv(b.clone())
                        } else {
                            let y = s.declare_bv("y", half);
                            let cb = s.bv(b.extract(half - 1, 0));
                            let pin = s.eq(y, cb);
                            s.assert(pin);
                            s.zext(y, w - half)
                        };
                        let t = op.term(&mut s, xa, yb);
                        let k = s.bv(want.clone());
                        let same = s.eq(t, k);
                        let other = s.not(same);
                        s.assert(other);
                        assert_certified_unsat(&mut s, &what);
                    }
                }
            }
        }
    }
}

/// Equivalent dividends built differently: congruence settles the lazy dividers, and a
/// search through quotient and remainder constraints finds a validated model.
#[test]
fn lazy_dividers_are_congruent_and_refined_on_demand() {
    for w in [32u32, 64, 128] {
        let mut s = Solver::with_config(engine(32));
        let (x, y, z) = (s.declare_bv("x", w), s.declare_bv("y", w), s.declare_bv("z", w));
        let sum = s.bvadd(x, y);
        let minus = s.bvneg(x);
        let same_sum = s.bvsub(y, minus);
        assert_ne!(sum, same_sum, "two terms for one value");
        for op in OPS {
            let (l, r) = (op.term(&mut s, sum, z), op.term(&mut s, same_sum, z));
            let equal = s.eq(l, r);
            let differ = s.not(equal);
            let res = s.check_sat_assuming(&[differ]);
            assert!(matches!(res, SolveResult::Unsat(_)), "{op:?} at {w}: {res:?}");
        }
        // x / z = 7 and x % z = 3 with z > 5: a model must satisfy the real division.
        let q = s.bvudiv(x, z);
        let r = s.bvurem(x, z);
        let (seven, three, five) = (s.bv_u64(7, w), s.bv_u64(3, w), s.bv_u64(5, w));
        let (eq_q, eq_r, big) = (s.eq(q, seven), s.eq(r, three), s.bvult(five, z));
        let res = s.check_sat_assuming(&[eq_q, eq_r, big]);
        let m = res.model().unwrap_or_else(|| panic!("at {w}: {res:?}"));
        let (xv, zv) = (m.eval_bv(&s, x).unwrap(), m.eval_bv(&s, z).unwrap());
        assert_eq!(xv.udiv(&zv), BvVal::from_u64(7, w));
        assert_eq!(xv.urem(&zv), BvVal::from_u64(3, w));
        // Signed: x sdiv z = -2, x srem z = -1 (x = 2z' + ... with signs) is satisfiable.
        let (qs, rs) = (s.bvsdiv(x, z), s.bvsrem(x, z));
        let (m2, m1) = (s.bv(BvVal::from_u64(2, w).neg()), s.bv(BvVal::ones(w)));
        let (eq_qs, eq_rs) = (s.eq(qs, m2), s.eq(rs, m1));
        let res = s.check_sat_assuming(&[eq_qs, eq_rs, big]);
        let m = res.model().unwrap_or_else(|| panic!("signed at {w}: {res:?}"));
        let (xv, zv) = (m.eval_bv(&s, x).unwrap(), m.eval_bv(&s, z).unwrap());
        assert_eq!(xv.sdiv(&zv), BvVal::from_u64(2, w).neg());
        assert_eq!(xv.srem(&zv), BvVal::ones(w));
    }
}

/// Divisions from an earlier check stay encoded but do not take this check's refinements.
#[test]
fn retired_lazy_divisions_do_not_consume_later_refinements() {
    let config = Config { max_refinements: 0, cdcl: sat_cdcl::Config::baseline(), ..engine(32) };
    let mut s = Solver::with_config(config);
    let (x, y) = (s.declare_bv("x", 65), s.declare_bv("y", 65));
    let zero = s.bv_zero(65);
    let y_zero = s.eq(y, zero);
    s.assert(y_zero);
    s.push();
    let x_zero = s.eq(x, zero);
    let rem = s.bvurem(x, y);
    let rem_zero = s.eq(rem, zero);
    s.assert(x_zero);
    s.assert(rem_zero);
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));
    s.pop(1);
    let one = s.bv_u64(1, 65);
    let x_one = s.eq(x, one);
    s.assert(x_one);
    let r = s.check_sat();
    assert!(matches!(r, SolveResult::Sat(_)), "{r:?}");
}

/// Reads of nested ite arrays whose branches share one array stay linear in the depth.
#[test]
fn shared_ite_array_reads_stay_linear() {
    for certified in [false, true] {
        let mut s = Solver::with_config(engine(32));
        let base = s.declare_array("A", 2, 1);
        let (zero, one, bit) = (s.bv_u64(0, 2), s.bv_u64(1, 2), s.bv_u64(1, 1));
        let mut a = base;
        for k in 0..40 {
            let c = s.declare_bool(&format!("c{k}"));
            let stored = s.store(a, one, bit);
            a = s.ite(c, stored, a);
        }
        let x = s.declare_bv("x", 2);
        let x_zero = s.eq(x, zero);
        let nonzero = s.not(x_zero);
        let low = s.bv_u64(0, 1);
        let before = s.select(base, zero);
        let before_low = s.eq(before, low);
        let written = s.store(a, x, bit);
        let after = s.select(written, zero);
        let after_low = s.eq(after, low);
        for t in [nonzero, before_low, after_low] {
            s.assert(t);
        }
        if certified {
            let cert = s.certified_cnf(0).expect("eager encoding");
            let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::default());
            cdcl.add_cnf(cert.cnf());
            assert_eq!(cdcl.solve(), sat_types::Status::Sat);
        } else {
            let r = s.check_sat();
            assert!(matches!(r, SolveResult::Sat(_)), "{r:?}");
        }
    }
}

/// A division from an earlier check still keys a function entry of the model, so its
/// value is refined even though no current assertion mentions it.
#[test]
fn retired_lazy_divisions_keep_model_entries_consistent() {
    let config = Config { cdcl: sat_cdcl::Config::baseline(), ..engine(2) };
    let mut s = Solver::with_config(config);
    let f = s.declare_fun("f", &[sat_smt::Sort::BitVec(2)], sat_smt::Sort::Bool);
    let y = s.declare_bv("y", 2);
    let (zero, three) = (s.bv_zero(2), s.bv_u64(3, 2));
    let d = s.bvudiv(three, y);
    let at_zero = s.apply(f, &[zero]);
    let at_d = s.apply(f, &[d]);
    s.push();
    s.assert(at_zero);
    s.assert(at_d);
    s.set_tick_limit(Some(0));
    assert!(matches!(s.check_sat(), SolveResult::Unknown(_)));
    s.pop(1);
    s.set_tick_limit(None);
    s.assert(at_zero);
    let r = s.check_sat();
    assert!(matches!(r, SolveResult::Sat(_)), "{r:?}");
}

#[test]
fn congruence_lemmas_that_simplify_away_still_make_progress() {
    // The first candidate gives the remainder `d` the raw value 3, which no remainder by
    // 2 or 3 takes, so the congruence lemma between `d / v` and `3 / v` simplifies to true.
    let cdcl = sat_cdcl::Config { initial_phase: true, ..sat_cdcl::Config::baseline() };
    let mut s = Solver::with_config(Config { cdcl, max_refinements: 0, ..engine(2) });
    let (x, v) = (s.declare_bv("x", 2), s.declare_bv("v", 2));
    let c = s.declare_bool("c");
    let (zero, two, three) = (s.bv_zero(2), s.bv_u64(2, 2), s.bv_u64(3, 2));
    let divisor = s.ite(c, two, three);
    let d = s.bvurem(x, divisor);
    let u = s.bvudiv(d, v);
    let t = s.bvudiv(three, v);
    let (u0, t3) = (s.eq(u, zero), s.eq(t, three));
    s.push();
    s.assert(u0);
    s.assert(t3);
    let r = s.check_sat();
    assert!(!matches!(r, SolveResult::Unsat(_)), "{r:?}");
    // The same candidate again, now outside the current roots.
    s.pop(1);
    let r = s.check_sat();
    assert!(matches!(r, SolveResult::Sat(_)), "{r:?}");
}

/// Review regression: each division fact's candidate value was computed with a fresh
/// memo, so facts sharing one long divisor guard cost quadratic time per round.
#[test]
fn division_facts_share_candidate_evaluation() {
    let run = |quotients: usize| {
        let mut s = Solver::with_config(engine(1));
        let wide = s.declare_bv("wide", 65);
        let zero = s.bv_u64(0, 65);
        let pinned = s.eq(wide, zero);
        s.assert(pinned);
        let mut divisor = s.extract(wide, 0, 0);
        for i in 0..20_000 {
            let leaf = s.declare_bv(&format!("l{i}"), 1);
            divisor = s.bvand(divisor, leaf);
        }
        let zero1 = s.bv_u64(0, 1);
        for i in 0..quotients {
            let a = s.declare_bv(&format!("a{i}"), 1);
            let q = s.bvudiv(a, divisor);
            let goal = s.eq(q, zero1);
            s.assert(goal);
        }
        let started = std::time::Instant::now();
        // The divisor is 0, and x / 0 is all ones.
        assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
        started.elapsed()
    };
    let (one, many) = (run(1), run(5_000));
    assert!(many < one * 50, "{many:?} with 5,000 quotients vs {one:?} with one");
}
