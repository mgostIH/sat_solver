//! Lazy products and dividers, division facts and canonical products.
//!
//! Lazy terms start as fresh bits; refinement adds congruence lemmas, valid division
//! facts and finally circuits. Pinned inputs check that no fact excludes a real value
//! (a satisfiable query would turn unsatisfiable) and that refinement still finds the
//! exact value; canonical products are compared with their original shape on every
//! input; wide division and product identities must be decided within small budgets;
//! the certified CNF stays eager whatever the lazy widths.

use sat_cdcl::ProofFormat;
use sat_smt::{BvVal, Config, SolveResult, Solver, Term};
use sat_testkit::rup::check_drat;
use std::io::Write;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug)]
enum Op {
    Mul,
    Udiv,
    Urem,
    Sdiv,
    Srem,
    Smod,
}

const OPS: [Op; 6] = [Op::Mul, Op::Udiv, Op::Urem, Op::Sdiv, Op::Srem, Op::Smod];

impl Op {
    fn term(self, s: &mut Solver, a: Term, b: Term) -> Term {
        match self {
            Op::Mul => s.bvmul(a, b),
            Op::Udiv => s.bvudiv(a, b),
            Op::Urem => s.bvurem(a, b),
            Op::Sdiv => s.bvsdiv(a, b),
            Op::Srem => s.bvsrem(a, b),
            Op::Smod => s.bvsmod(a, b),
        }
    }

    fn eval(self, a: &BvVal, b: &BvVal) -> BvVal {
        match self {
            Op::Mul => a.mul(b),
            Op::Udiv => a.udiv(b),
            Op::Urem => a.urem(b),
            Op::Sdiv => a.sdiv(b),
            Op::Srem => a.srem(b),
            Op::Smod => a.smod(b),
        }
    }
}

/// The engine alone (no exhaustive search or elimination), with products and
/// dividers lazy from `lazy` bits on.
fn engine(lazy: u32) -> Config {
    Config {
        exhaustive_limit: 0,
        prop_steps: 0,
        eliminate_unconstrained: false,
        lazy_division_width: lazy,
        lazy_mul_width: lazy,
        ..Config::default()
    }
}

/// `x` constrained to `value` through `x ^ z = value ^ k` and `z = k`: the
/// preprocessor substitutes `z` but leaves `x` a blasted input, so terms over `x`
/// stay symbolic (and lazy) instead of folding.
fn pin(s: &mut Solver, x: Term, value: u64, k: u64) {
    let w = s.width(x);
    let z = s.declare_bv("pin", w);
    let mixed = s.bvxor(x, z);
    let target = s.bv(BvVal::from_u64(value, w).xor(&BvVal::from_u64(k, w)));
    let e = s.eq(mixed, target);
    s.assert(e);
    let kz = s.bv_u64(k, w);
    let ez = s.eq(z, kz);
    s.assert(ez);
}

#[test]
fn pinned_inputs_agree_in_every_engine() {
    for w in 1..=4u32 {
        for op in OPS {
            for i in 0..1u64 << w {
                for j in 0..1u64 << w {
                    let want = op.eval(&BvVal::from_u64(i, w), &BvVal::from_u64(j, w));
                    for lazy in [1, u32::MAX] {
                        for equal in [true, false] {
                            let mut s = Solver::with_config(engine(lazy));
                            let (x, y) = (s.declare_bv("x", w), s.declare_bv("y", w));
                            pin(&mut s, x, i, 0b1010 & ((1 << w) - 1));
                            pin(&mut s, y, j, 0b0110 & ((1 << w) - 1));
                            let t = op.term(&mut s, x, y);
                            let c = s.bv(want.clone());
                            let e = s.eq(t, c);
                            let goal = if equal { e } else { s.not(e) };
                            s.assert(goal);
                            let r = s.check_sat();
                            let what = format!("{op:?}({i}, {j}) at {w} bits, lazy {lazy}, equal {equal}: {r:?}");
                            match r {
                                SolveResult::Sat(_) => assert!(equal, "{what}"),
                                SolveResult::Unsat(_) => assert!(!equal, "{what}"),
                                SolveResult::Unknown(_) => panic!("{what}"),
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The reference value of a product shape on `(a, b, c)` (reduced by the caller).
type Reference = fn(u64, u64, u64) -> u64;

/// The value of `t` with every declared input replaced by its constant.
fn folded(s: &mut Solver, t: Term, inputs: &[(Term, u64)]) -> BvVal {
    let pairs: Vec<(Term, Term)> = inputs
        .iter()
        .map(|&(x, v)| {
            let w = s.width(x);
            (x, s.bv_u64(v, w))
        })
        .collect();
    let r = s.substitute_pairs(&[t], &pairs)[0];
    s.bv_value(r).cloned().expect("substituted term folds to a constant")
}

#[test]
fn canonical_products_keep_their_value() {
    let w = 4u32;
    let m = (1u64 << w) - 1;
    let mut s = Solver::new();
    let (a, b, c) = (s.declare_bv("a", w), s.declare_bv("b", w), s.declare_bv("c", w));
    let (k3, k5, k1, sh) = (s.bv_u64(3, w), s.bv_u64(5, w), s.bv_u64(1, w), s.bv_u64(2, w));
    let mut shapes: Vec<(&str, Term, Reference)> = Vec::new();
    let ab = s.bvmul(a, b);
    let abc = s.bvmul(ab, c);
    shapes.push(("(a*b)*c", abc, |a, b, c| a * b * c));
    let cb = s.bvmul(c, b);
    let a_cb = s.bvmul(a, cb);
    shapes.push(("a*(c*b)", a_cb, |a, b, c| a * c * b));
    let a3 = s.bvmul(a, k3);
    let b5 = s.bvmul(b, k5);
    let p = s.bvmul(a3, b5);
    let p = s.bvmul(p, c);
    shapes.push(("((a*3)*(b*5))*c", p, |a, b, c| a * 3 * b * 5 * c));
    let na = s.bvneg(a);
    let nab = s.bvmul(na, b);
    shapes.push(("(-a)*b", nab, |a, b, _| (16 - a) * b));
    let nb = s.bvneg(b);
    let nanb = s.bvmul(na, nb);
    shapes.push(("(-a)*(-b)", nanb, |a, b, _| (16 - a) * (16 - b)));
    let a_sh = s.bvshl(a, k1);
    let p = s.bvmul(a_sh, b);
    shapes.push(("(a<<1)*b", p, |a, b, _| (a << 1) * b));
    let b_sh = s.bvshl(b, sh);
    let p = s.bvmul(a, b_sh);
    let p = s.bvmul(p, c);
    shapes.push(("(a*(b<<2))*c", p, |a, b, c| a * (b << 2) * c));
    let p = s.bvshl(abc, k1);
    shapes.push(("((a*b)*c)<<1", p, |a, b, c| (a * b * c) << 1));
    let na3 = s.bvmul(na, k3);
    let p = s.bvmul(na3, k5);
    shapes.push(("((-a)*3)*5", p, |a, _, _| (16 - a) * 15));
    let concat = s.concat(a, b);
    let wide_c = s.zext(c, w);
    let p = s.bvmul(concat, wide_c);
    let p = s.extract(p, w - 1, 0);
    shapes.push(("((a++b)*zext(c))[3:0]", p, |_, b, c| b * c));
    for (name, t, f) in shapes {
        for x in 0..=m {
            for y in 0..=m {
                for z in 0..=m {
                    let got = folded(&mut s, t, &[(a, x), (b, y), (c, z)]);
                    assert_eq!(got.to_u64(), Some(f(x, y, z) & m), "{name} at a={x} b={y} c={z}");
                }
            }
        }
    }
    // Association, order, constant factors and shifts meet in one term.
    assert_eq!(abc, a_cb);
    let ba = s.bvmul(b, a);
    assert_eq!(ab, ba);
    let lhs = s.bvmul(a_sh, b);
    let rhs = s.bvshl(ab, k1);
    assert_eq!(lhs, rhs);
}

fn script(w: u32, body: &str) -> String {
    format!(
        "(set-logic QF_BV)\n(declare-fun a () (_ BitVec {w}))\n(declare-fun b () (_ BitVec {w}))\n\
         (declare-fun c () (_ BitVec {w}))\n{body}(check-sat)\n"
    )
}

fn abs(x: &str, w: u32) -> String {
    format!("(ite (bvslt {x} (_ bv0 {w})) (bvneg {x}) {x})")
}

/// One step of a shift-and-subtract division of `n` by `d` (both terms of width `w`):
/// from the quotient and remainder of `n >> 1`, the quotient and remainder of `n`.
fn division_step(n: &str, d: &str, w: u32) -> (String, String) {
    let one = format!("(_ bv1 {w})");
    let t = format!("(bvlshr {n} {one})");
    let (q, r) = (format!("(bvudiv {t} {d})"), format!("(bvurem {t} {d})"));
    let r2 = format!("(bvor (bvshl {r} {one}) (bvand {n} {one}))");
    let fits = format!("(bvuge {r2} {d})");
    let quotient = format!("(bvadd (bvshl {q} {one}) (ite {fits} {one} (_ bv0 {w})))");
    (quotient, format!("(ite {fits} (bvsub {r2} {d}) {r2})"))
}

/// Division facts, the Euclidean identities, canonical products and dividers sharing
/// their rows decide these at 32 and 64 bits within a small budget (an eager divider or
/// multiplier needs an exponential search on most of them).
#[test]
fn wide_division_and_product_identities_are_decided() {
    for w in [8u32, 16, 32, 64] {
        let z = format!("(_ bv0 {w})");
        let nz = format!("(assert (not (= b {z})))\n");
        let cases: Vec<(&str, String, &str)> = vec![
            ("urem below divisor", format!("{nz}(assert (not (bvult (bvurem a b) b)))\n"), "unsat"),
            ("urem at most dividend", "(assert (bvugt (bvurem a b) a))\n".into(), "unsat"),
            ("udiv at most dividend", format!("{nz}(assert (bvugt (bvudiv a b) a))\n"), "unsat"),
            ("unsigned euclid", "(assert (not (= (bvadd (bvmul (bvudiv a b) b) (bvurem a b)) a)))\n".into(), "unsat"),
            ("signed euclid", "(assert (not (= (bvadd (bvmul (bvsdiv a b) b) (bvsrem a b)) a)))\n".into(), "unsat"),
            (
                "srem magnitude",
                format!("{nz}(assert (not (bvult {} {})))\n", abs("(bvsrem a b)", w), abs("b", w)),
                "unsat",
            ),
            (
                "smod range and sign",
                format!(
                    "{nz}(assert (not (and (bvult {} {}) (or (= (bvsmod a b) {z}) \
                     (= (bvslt (bvsmod a b) {z}) (bvslt b {z}))))))\n",
                    abs("(bvsmod a b)", w),
                    abs("b", w)
                ),
                "unsat",
            ),
            (
                "srem sign",
                format!("{nz}(assert (not (or (= (bvsrem a b) {z}) (= (bvslt (bvsrem a b) {z}) (bvslt a {z})))))\n"),
                "unsat",
            ),
            (
                "zero divisor",
                format!("(assert (= b {z}))\n(assert (not (and (= (bvudiv a b) (bvnot {z})) (= (bvurem a b) a))))\n"),
                "unsat",
            ),
            (
                "sdiv by minus one",
                format!("(assert (= b (bvnot {z})))\n(assert (not (= (bvsdiv a b) (bvneg a))))\n"),
                "unsat",
            ),
            ("product association", "(assert (not (= (bvmul (bvmul a b) c) (bvmul a (bvmul c b)))))\n".into(), "unsat"),
            (
                "product shift",
                format!("(assert (not (= (bvmul (bvshl a (_ bv3 {w})) b) (bvshl (bvmul a b) (_ bv3 {w})))))\n"),
                "unsat",
            ),
            (
                "unsigned division step",
                {
                    let (q, r) = division_step("a", "b", w);
                    format!("{nz}(assert (not (and (= (bvudiv a b) {q}) (= (bvurem a b) {r}))))\n")
                },
                "unsat",
            ),
            (
                "signed division step",
                {
                    let (q, r) = division_step(&abs("a", w), &abs("b", w), w);
                    format!(
                        "{nz}(assert (not (and (= (bvsdiv a b) (ite (xor (bvslt a {z}) (bvslt b {z})) (bvneg {q}) {q})) \
                     (= (bvsrem a b) (ite (bvslt a {z}) (bvneg {r}) {r})))))\n"
                    )
                },
                "unsat",
            ),
            ("urem without guard", "(assert (not (bvult (bvurem a b) b)))\n".into(), "sat"),
            ("quotient times divisor", "(assert (not (= (bvmul (bvudiv a b) b) a)))\n".into(), "sat"),
            (
                "srem against dividend",
                format!("{nz}(assert (not (bvult {} {})))\n", abs("(bvsrem a b)", w), abs("a", w)),
                "sat",
            ),
            ("odd product", format!("(assert (= (bvmul a b) (_ bv1 {w})))\n(assert (not (= a (_ bv1 {w}))))\n"), "sat"),
        ];
        for (name, body, want) in cases {
            let config = Config { tick_limit: Some(200_000_000), ..Config::default() };
            let (_, results) = sat_smt::smtlib::run_script(&script(w, &body), config).expect("script runs");
            let got = match results.first() {
                Some(SolveResult::Sat(_)) => "sat",
                Some(SolveResult::Unsat(_)) => "unsat",
                other => panic!("{name} at {w} bits: {other:?}"),
            };
            assert_eq!(got, want, "{name} at {w} bits");
        }
    }
}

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

/// With every product and divider lazy in the incremental engine, the certified CNF
/// still encodes them eagerly: its DRAT proof checks, and its models validate.
#[test]
fn certified_cnf_stays_eager_under_lazy_widths() {
    let w = 5u32;
    for (expected_sat, build) in [
        (
            false,
            (|s: &mut Solver, a: Term, b: Term| {
                let zero = s.bv_zero(5);
                let e = s.eq(b, zero);
                let nz = s.not(e);
                let r = s.bvurem(a, b);
                let below = s.bvult(r, b);
                let bad = s.not(below);
                s.and2(nz, bad)
            }) as fn(&mut Solver, Term, Term) -> Term,
        ),
        (false, |s: &mut Solver, a: Term, b: Term| {
            let q = s.bvsdiv(a, b);
            let r = s.bvsrem(a, b);
            let p = s.bvmul(q, b);
            let sum = s.bvadd(p, r);
            let e = s.eq(sum, a);
            s.not(e)
        }),
        (true, |s: &mut Solver, a: Term, b: Term| {
            let p = s.bvmul(a, b);
            let k = s.bv_u64(21, 5);
            let e = s.eq(p, k);
            let three = s.bv_u64(3, 5);
            let gt = s.bvugt(a, three);
            s.and2(e, gt)
        }),
    ] {
        let mut s = Solver::with_config(engine(1));
        let (a, b) = (s.declare_bv("a", w), s.declare_bv("b", w));
        let goal = build(&mut s, a, b);
        s.assert(goal);
        let incremental = s.check_sat();
        assert_eq!(matches!(incremental, SolveResult::Sat(_)), expected_sat, "{incremental:?}");
        let cert = s.certified_cnf(0).expect("eager encoding");
        let proof = Proof::default();
        let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::default());
        cdcl.set_proof(Box::new(proof.clone()), ProofFormat::Text);
        cdcl.add_cnf(cert.cnf());
        let status = cdcl.solve();
        cdcl.finish_proof().unwrap();
        if expected_sat {
            assert_eq!(status, sat_types::Status::Sat);
            let bits: Vec<bool> = (0..cert.cnf().num_vars())
                .map(|k| cdcl.model_value(sat_types::Var::from_index(k).positive()) == Some(true))
                .collect();
            s.certified_model(&cert, &bits).expect("validated model");
        } else {
            assert_eq!(status, sat_types::Status::Unsat);
            let text = String::from_utf8(proof.0.lock().unwrap().clone()).unwrap();
            check_drat(cert.cnf(), &text).unwrap_or_else(|e| panic!("bad proof: {e}"));
        }
    }
}

/// Review regression: narrowing a product by its operand's low zero bits sliced the
/// other operand once per path through a shared DAG (here 2^37 visits).
#[test]
fn narrowing_products_of_shared_dags_stays_linear() {
    let mut s = Solver::new();
    let mut t = s.declare_bv("x", 32);
    for _ in 0..40 {
        t = s.bvmul(t, t);
    }
    let y = s.declare_bv("y", 31);
    let zero = s.bv_zero(1);
    let shifted = s.concat(y, zero);
    let p = s.bvmul(t, shifted);
    assert_eq!(s.width(p), 32);
    let slice = s.extract(t, 30, 0);
    assert_eq!(s.width(slice), 31);
}

/// Review regression: a Euclidean fact the candidate's own (lazy) product value
/// already satisfied cost a counted refinement round, so a one-round budget ran out
/// before the divider was encoded.
#[test]
fn euclidean_facts_use_the_products_current_value() {
    let mut s = Solver::with_config(Config { max_refinements: 1, ..engine(8) });
    let (a, d) = (s.declare_bv("a", 32), s.declare_bv("d", 32));
    pin(&mut s, a, 7, 5);
    pin(&mut s, d, 3, 9);
    let q = s.bvudiv(a, d);
    let r = s.bvurem(a, d);
    let p = s.bvmul(q, d);
    for (t, v) in [(q, 2), (r, 0), (p, 7)] {
        let c = s.bv_u64(v, 32);
        let e = s.eq(t, c);
        s.assert(e);
    }
    let result = s.check_sat();
    assert!(matches!(result, SolveResult::Unsat(_)), "{result:?}");
}

/// Review regression: congruence lemmas between two products were deduplicated by the
/// pair alone, so after a check needing the crossed pairing, a later check needing the
/// direct one found no lemma and had to encode multipliers (here beyond the gate budget).
#[test]
fn product_congruence_covers_both_pairings_across_checks() {
    let mut s = Solver::with_config(Config { gate_limit: 4_000, ..engine(8) });
    let vars: Vec<Term> = ["a", "b", "c", "d"].iter().map(|n| s.declare_bv(n, 64)).collect();
    let p = s.bvmul(vars[0], vars[1]);
    let q = s.bvmul(vars[2], vars[3]);
    let same = s.eq(p, q);
    let differ = s.not(same);
    for values in [[2, 3, 3, 2], [2, 3, 2, 3]] {
        s.push();
        for (&x, v) in vars.iter().zip(values) {
            pin(&mut s, x, v, 0x55);
        }
        s.assert(differ);
        let result = s.check_sat();
        assert!(matches!(result, SolveResult::Unsat(_)), "{values:?}: {result:?}");
        s.pop(1);
    }
}

/// Review regression (reproduction by the reviewer): a Euclidean fact first queued by a
/// retired remainder was not charged when the current quotient produced it too.
#[test]
fn facts_constraining_current_terms_are_charged() {
    let pin_eq = |solver: &mut Solver, term: Term, value: u64| {
        let width = solver.width(term);
        let value = solver.bv_u64(value, width);
        let eq = solver.eq(term, value);
        solver.assert(eq);
    };
    let mut solver = Solver::with_config(Config {
        exhaustive_limit: 0,
        eliminate_unconstrained: false,
        lazy_division_width: 1,
        lazy_mul_width: u32::MAX,
        max_refinements: 0,
        cdcl: sat_cdcl::Config {
            initial_phase: false,
            target_phases: sat_cdcl::TargetPhases::Off,
            restart: sat_cdcl::RestartPolicy::Never,
            ..sat_cdcl::Config::baseline()
        },
        ..Config::default()
    });
    // 65 bits keep the operand pins from being substituted during preparation.
    let a = solver.declare_bv("a", 65);
    let d = solver.declare_bv("d", 65);
    let r = solver.bvurem(a, d);
    let q = solver.bvudiv(a, d);
    let p = solver.bvmul(q, d);
    solver.push();
    // Blast r before q, pinned bit by bit so nothing steers r after the pop.
    for i in 0..65 {
        let bit = solver.extract(r, i, i);
        pin_eq(&mut solver, bit, 0);
    }
    pin_eq(&mut solver, a, 0);
    pin_eq(&mut solver, d, 3);
    pin_eq(&mut solver, q, 0);
    pin_eq(&mut solver, p, 0);
    assert!(matches!(solver.check_sat(), SolveResult::Sat(_)));
    solver.pop(1);
    // The first candidate has a = 7, d = 3, q = 1, r = 0, p = 3: both results are wrong
    // and their only violated fact is the same Euclidean identity, queued by r first.
    pin_eq(&mut solver, a, 7);
    pin_eq(&mut solver, d, 3);
    pin_eq(&mut solver, q, 1);
    let calls = solver.stats().sat_calls;
    let facts = solver.stats().div_axiom_lemmas;
    let result = solver.check_sat();
    assert_eq!(solver.stats().sat_calls - calls, 1, "{result:?}");
    assert_eq!(solver.stats().div_axiom_lemmas - facts, 1);
    assert!(matches!(result, SolveResult::Unknown(sat_smt::Reason::RefinementLimit)), "{result:?}");
}

/// Review regression: a Euclidean fact a retired remainder queued against a current,
/// exact quotient was not charged (only wrong terms charged their facts).
#[test]
fn euclidean_facts_charge_their_current_partner() {
    let pin_eq = |solver: &mut Solver, term: Term, value: u64| {
        let width = solver.width(term);
        let value = solver.bv_u64(value, width);
        let eq = solver.eq(term, value);
        solver.assert(eq);
    };
    let mut solver = Solver::with_config(Config {
        exhaustive_limit: 0,
        eliminate_unconstrained: false,
        lazy_division_width: 1,
        lazy_mul_width: u32::MAX,
        max_refinements: 0,
        cdcl: sat_cdcl::Config {
            initial_phase: false,
            target_phases: sat_cdcl::TargetPhases::Off,
            restart: sat_cdcl::RestartPolicy::Never,
            ..sat_cdcl::Config::baseline()
        },
        ..Config::default()
    });
    let a = solver.declare_bv("a", 65);
    let d = solver.declare_bv("d", 65);
    let r = solver.bvurem(a, d);
    let q = solver.bvudiv(a, d);
    let p = solver.bvmul(q, d);
    solver.push();
    for i in 0..65 {
        let bit = solver.extract(r, i, i);
        pin_eq(&mut solver, bit, 0);
    }
    pin_eq(&mut solver, a, 0);
    pin_eq(&mut solver, d, 3);
    pin_eq(&mut solver, q, 0);
    pin_eq(&mut solver, p, 0);
    assert!(matches!(solver.check_sat(), SolveResult::Sat(_)));
    solver.pop(1);
    // q = 2 is exact for 7 / 3; the retired r (raw 0) is wrong, and its Euclidean fact
    // 2 * 3 + 0 != 7 constrains the current q.
    pin_eq(&mut solver, a, 7);
    pin_eq(&mut solver, d, 3);
    pin_eq(&mut solver, q, 2);
    let calls = solver.stats().sat_calls;
    let result = solver.check_sat();
    assert_eq!(solver.stats().sat_calls - calls, 1, "{result:?}");
    assert!(matches!(result, SolveResult::Unknown(sat_smt::Reason::RefinementLimit)), "{result:?}");
}

/// Review regression (reproduction by the reviewer): a division fact asserted in an
/// earlier check and regenerated from raw values charged a round for a retired term.
#[test]
fn old_division_fact_does_not_charge_a_round_for_a_retired_term() {
    let pin_eq = |s: &mut Solver, term: Term, value: u64| {
        let width = s.width(term);
        let constant = s.bv_u64(value, width);
        let eq = s.eq(term, constant);
        s.assert(eq);
    };
    let mut s = Solver::with_config(Config {
        exhaustive_limit: 0,
        eliminate_unconstrained: false,
        lazy_division_width: 8,
        lazy_mul_width: 8,
        max_refinements: 1,
        cdcl: sat_cdcl::Config {
            initial_phase: false,
            target_phases: sat_cdcl::TargetPhases::Off,
            restart: sat_cdcl::RestartPolicy::Never,
            ..sat_cdcl::Config::baseline()
        },
        ..Config::default()
    });
    // x = 1, y = 1, d = 3, pinned without substituting any of them before blasting. The
    // operands' significant widths (1 and 7) add up to the lazy width.
    let inputs = s.declare_bv("inputs", 65);
    pin_eq(&mut s, inputs, 0x303);
    let x = s.extract(inputs, 0, 0);
    let y = s.extract(inputs, 7, 1);
    let d = s.extract(inputs, 15, 8);
    let x = s.zext(x, 7);
    let y = s.zext(y, 1);
    let a = s.bvmul(x, y);
    let r = s.bvsrem(a, d);
    let old_a = s.declare_bv("old_a", 65);
    let old_d = s.declare_bv("old_d", 65);
    let old_r = s.bvurem(old_a, old_d);
    pin_eq(&mut s, old_d, 0);
    s.push();
    pin_eq(&mut s, old_a, 0);
    for i in 0..65 {
        let bit = s.extract(old_r, i, i);
        pin_eq(&mut s, bit, 0);
    }
    pin_eq(&mut s, a, 1);
    pin_eq(&mut s, r, 255);
    let first = s.check_sat();
    assert!(matches!(first, SolveResult::Unsat(_)), "{first:?}");
    assert_eq!(s.stats().div_axiom_lemmas, 1);
    s.pop(1);
    // Raw a = 255 without letting the word-level domain fold the equality (two
    // inequalities, so `carrier` is not a definition substituted into the other roots).
    let carrier = s.declare_bv("carrier", 65);
    pin_eq(&mut s, carrier, 255);
    let wide_a = s.zext(a, 57);
    let below = s.bvule(wide_a, carrier);
    let above = s.bvule(carrier, wide_a);
    s.assert(below);
    s.assert(above);
    pin_eq(&mut s, r, 1);
    pin_eq(&mut s, old_a, 1);
    let calls = s.stats().sat_calls;
    let facts = s.stats().div_axiom_lemmas;
    let result = s.check_sat();
    assert!(matches!(result, SolveResult::Unsat(_)), "{result:?}");
    assert_eq!(s.stats().div_axiom_lemmas - facts, 1);
    assert_eq!(s.stats().sat_calls - calls, 3);
}

/// Review regression: a fresh division fact whose folded form the candidate already
/// satisfied (a lazy product's raw value contradicting its static domain) still charged
/// a round, so a one-round budget ran out before the circuits were encoded.
#[test]
fn facts_the_candidate_satisfies_are_not_queued() {
    let pin_eq = |s: &mut Solver, term: Term, value: u64| {
        let width = s.width(term);
        let constant = s.bv_u64(value, width);
        let eq = s.eq(term, constant);
        s.assert(eq);
    };
    let mut s = Solver::with_config(Config {
        exhaustive_limit: 0,
        eliminate_unconstrained: false,
        lazy_division_width: 8,
        lazy_mul_width: 8,
        max_refinements: 1,
        ..Config::default()
    });
    let inputs = s.declare_bv("inputs", 65);
    pin_eq(&mut s, inputs, 0x303);
    let x = s.extract(inputs, 0, 0);
    let y = s.extract(inputs, 7, 1);
    let d = s.extract(inputs, 15, 8);
    let x = s.zext(x, 7);
    let y = s.zext(y, 1);
    // a's static domain is [0, 127], so `a <s 0` folds to false in every fact; the
    // operands' significant widths (1 and 7) keep the product lazy.
    let a = s.bvmul(x, y);
    let r = s.bvsrem(a, d);
    // Two inequalities, so `carrier` is not a definition substituted into the other roots
    // (that would fold `zext(a) = 255` against a's static domain before any search).
    let carrier = s.declare_bv("carrier", 65);
    pin_eq(&mut s, carrier, 255);
    let wide_a = s.zext(a, 57);
    let below = s.bvule(wide_a, carrier);
    let above = s.bvule(carrier, wide_a);
    s.assert(below);
    s.assert(above);
    pin_eq(&mut s, r, 1);
    let result = s.check_sat();
    assert!(matches!(result, SolveResult::Unsat(_)), "{result:?}");
    assert!(s.stats().sat_calls > 0, "decided before the engine ran");
}

/// Product rewrites that rebuild operand products (negation hoisting, offset
/// distribution) descend a bounded depth: a long `-(p + 1)` chain multiplied by a
/// variable is built in a small stack, and keeps its value.
#[test]
fn deep_offset_chains_multiply_in_bounded_stack() {
    let run = std::thread::Builder::new().stack_size(256 << 10).spawn(|| {
        let mut s = Solver::new();
        let (x, y) = (s.declare_bv("x", 8), s.declare_bv("y", 8));
        let one = s.bv_u64(1, 8);
        let mut p = x;
        for _ in 0..65_536 {
            let sum = s.bvadd(p, one);
            p = s.bvneg(sum);
        }
        let product = s.bvmul(p, y);
        // -(p + 1) = !p, so an even number of steps gives back x.
        let expected = s.bvmul(x, y);
        let differ = s.eq(product, expected);
        let differ = s.not(differ);
        s.assert(differ);
        matches!(s.check_sat(), SolveResult::Unsat(_))
    });
    assert!(run.expect("spawn").join().expect("joins"));
}

/// Narrowing a long product chain (multiplying it by `h ++ 0` slices its low bits)
/// descends a bounded depth too, and the narrowed product keeps its value.
#[test]
fn narrowing_long_product_chains_uses_bounded_stack() {
    const STEPS: u32 = 4096;
    let run = std::thread::Builder::new().stack_size(256 << 10).spawn(|| {
        let mut s = Solver::new();
        let (x, y, h) = (s.declare_bv("x", 8), s.declare_bv("y", 8), s.declare_bv("h", 7));
        let mut p = x;
        for _ in 0..STEPS {
            p = s.bvmul(p, y);
        }
        let zero = s.bv_u64(0, 1);
        let even = s.concat(h, zero);
        let product = s.bvmul(p, even);
        let (vx, vy, vh) = (3u8, 5u8, 7u8);
        let chain = (0..STEPS).fold(vx, |acc, _| acc.wrapping_mul(vy));
        let want = chain.wrapping_mul(vh << 1);
        for (t, v) in [(x, u64::from(vx)), (y, u64::from(vy)), (h, u64::from(vh))] {
            let width = s.width(t);
            let k = s.bv_u64(v, width);
            let pinned = s.eq(t, k);
            s.assert(pinned);
        }
        let expected = s.bv_u64(u64::from(want), 8);
        let same = s.eq(product, expected);
        let differ = s.not(same);
        s.assert(differ);
        matches!(s.check_sat(), SolveResult::Unsat(_))
    });
    assert!(run.expect("spawn").join().expect("joins"));
}

/// A slice cut short by the descent bound below a cached one does not leave a
/// non-canonical slice in the cache: slicing `x + !z` again meets the canonical form.
#[test]
fn truncated_slices_do_not_poison_the_slice_cache() {
    let config = Config { exhaustive_limit: 0, tick_limit: Some(0), ..Config::default() };
    let mut s = Solver::with_config(config);
    let (x, z) = (s.declare_bv("x", 8), s.declare_bv("z", 8));
    let not_z = s.bvnot(z);
    let sum = s.bvadd(x, not_z);
    let mut t = sum;
    for _ in 0..31 {
        t = s.bvadd(x, t);
    }
    let _deep = s.extract(t, 6, 0);
    let sliced = s.extract(sum, 6, 0);
    let (lx, lz) = (s.extract(x, 6, 0), s.extract(z, 6, 0));
    let not_lz = s.bvnot(lz);
    let expected = s.bvadd(lx, not_lz);
    let same = s.eq(sliced, expected);
    let differ = s.not(same);
    s.assert(differ);
    let result = s.check_sat();
    assert!(matches!(result, SolveResult::Unsat(_)), "{result:?}");
}

/// Equalities with constants peel negations and complements without recursion: a
/// divisor guard over a long `!(-d)` chain is built in a small stack.
#[test]
fn equality_rewrites_peel_long_unary_chains_in_bounded_stack() {
    let run = std::thread::Builder::new().stack_size(256 << 10).spawn(|| {
        let mut s = Solver::new();
        let wide = s.declare_bv("wide", 65);
        let zero = s.bv_u64(0, 65);
        let pinned = s.eq(wide, zero);
        s.assert(pinned);
        let mut d = s.extract(wide, 7, 0);
        for _ in 0..65_536 {
            let neg = s.bvneg(d);
            d = s.bvnot(neg);
        }
        let one = s.bv_u64(1, 8);
        let quotient = s.bvudiv(one, d);
        let zero8 = s.bv_u64(0, 8);
        let goal = s.eq(quotient, zero8);
        s.assert(goal);
        matches!(s.check_sat(), SolveResult::Unsat(_))
    });
    assert!(run.expect("spawn").join().expect("joins"));
}

/// Review regression: candidate values of refinement guards were computed recursively,
/// and a divisor guard over a long one-bit `bvand` chain is a deeply nested disjunction.
#[test]
fn deep_refinement_guards_evaluate_in_bounded_stack() {
    let run = std::thread::Builder::new().stack_size(256 << 10).spawn(|| {
        let mut s = Solver::with_config(engine(1));
        let wide = s.declare_bv("wide", 65);
        let zero = s.bv_u64(0, 65);
        let pinned = s.eq(wide, zero);
        s.assert(pinned);
        let mut d = s.extract(wide, 0, 0);
        for i in 0..131_072 {
            let bit = s.declare_bv(&format!("b{i}"), 1);
            d = s.bvand(d, bit);
        }
        let a = s.declare_bv("a", 1);
        let quotient = s.bvudiv(a, d);
        let zero1 = s.bv_u64(0, 1);
        let goal = s.eq(quotient, zero1);
        s.assert(goal);
        // The divisor is 0, and x / 0 is all ones.
        matches!(s.check_sat(), SolveResult::Unsat(_))
    });
    assert!(run.expect("spawn").join().expect("joins"));
}

/// One candidate contradicts every product, but their equal results need no congruence
/// lemmas. Each multiplier has just two nonconstant partial rows.
#[test]
fn wrong_products_leave_the_lazy_registry_in_one_pass() {
    let run = |count: u64| {
        let mut s = Solver::with_config(Config { cdcl: sat_cdcl::Config::baseline(), ..engine(8) });
        let wide = s.declare_bv("wide", 65);
        let x = s.extract(wide, 8, 0);
        let zero = s.bv_u64(0, 65);
        let pinned = s.eq(wide, zero);
        s.assert(pinned);
        let one = s.bv_u64(1, 9);
        let middle = s.bv_u64(0, 7);
        for i in 0..count {
            let high = s.declare_bv(&format!("high{i}"), 1);
            let low = s.declare_bv(&format!("low{i}"), 1);
            let prefix = s.concat(high, middle);
            let y = s.concat(prefix, low);
            let product = s.bvmul(x, y);
            let wrong = s.eq(product, one);
            s.assert(wrong);
        }

        let started = std::time::Instant::now();
        assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
        let elapsed = started.elapsed();
        assert_eq!(s.stats().mul_refinements, count);
        assert_eq!(s.stats().mul_congruence_lemmas, 0);
        elapsed
    };
    let (small, large) = (run(2_048), run(32_768));
    assert!(large < small * 32, "32,768 products took {large:?}; 2,048 took {small:?}");
}

/// Review regression: a wide product of zero-extended one-bit operands was made lazy
/// (fresh result bits, a full-width candidate product, a refinement round) although its
/// eager circuit is a single gate.
#[test]
fn sparse_wide_products_stay_eager() {
    let run = |lazy: u32| {
        let mut s = Solver::with_config(engine(lazy));
        for i in 0..128 {
            let (a, b) = (s.declare_bv(&format!("a{i}"), 1), s.declare_bv(&format!("b{i}"), 1));
            let (wa, wb) = (s.zext(a, 16_383), s.zext(b, 16_383));
            let product = s.bvmul(wa, wb);
            let bit = s.extract(product, 1, 1);
            let one = s.bv_u64(1, 1);
            let set = s.eq(bit, one);
            s.assert(set);
        }
        let started = std::time::Instant::now();
        // A product of one-bit values is 0 or 1: bit 1 is clear.
        assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
        started.elapsed()
    };
    let (eager, lazy) = (run(u32::MAX), run(8));
    assert!(lazy < eager * 10 + std::time::Duration::from_millis(50), "lazy {lazy:?} vs eager {eager:?}");
}

/// Review regression: a lazy product allocated fresh bits above its significant width
/// (the operands' together), so bits that are structurally zero needed a refinement.
#[test]
fn lazy_products_are_zero_above_their_significant_width() {
    let mut s = Solver::with_config(Config { max_refinements: 0, ..engine(8) });
    let (a, b) = (s.declare_bv("a", 4), s.declare_bv("b", 4));
    let (wa, wb) = (s.zext(a, 1_020), s.zext(b, 1_020));
    let product = s.bvmul(wa, wb);
    let bit = s.extract(product, 8, 8);
    let one = s.bv_u64(1, 1);
    let set = s.eq(bit, one);
    s.assert(set);
    let result = s.check_sat();
    assert!(matches!(result, SolveResult::Unsat(_)), "{result:?}");
}

fn prove_offset_identity(declarations: &str, assertions: &str) {
    let text = format!("(set-logic QF_BV)\n{declarations}\n{assertions}\n(check-sat)\n");
    let config = Config { gate_limit: 64, tick_limit: Some(20_000), ..engine(1) };
    let (_, results) = sat_smt::smtlib::run_script(&text, config).unwrap();
    assert!(matches!(results.as_slice(), [SolveResult::Unsat(_)]), "{results:?}\n{text}");
}

#[test]
fn nested_ites_factor_one_base_from_all_branches() {
    for op in ["bvadd", "bvor"] {
        let decls = "(declare-const x (_ BitVec 64)) (declare-const c Bool) (declare-const d Bool)";
        let subtree = format!("(ite c ({op} x (_ bv8 64)) (ite d ({op} x (_ bv16 64)) x))");
        let delta = "(ite c (_ bv8 64) (ite d (_ bv16 64) (_ bv0 64)))";
        prove_offset_identity(decls, &format!("(assert (distinct {subtree} ({op} x {delta})))"));
    }
}

#[test]
fn constant_leaf_ite_products_split_into_shifts() {
    let decls = "(declare-const x (_ BitVec 64)) (declare-const c Bool) (declare-const d Bool)";
    prove_offset_identity(
        decls,
        "(assert (distinct
            (bvmul (ite c (_ bv1 64) (ite d (_ bv8 64) (_ bv0 64))) x)
            (ite c x (ite d (bvshl x (_ bv3 64)) (_ bv0 64)))))",
    );
}

#[test]
fn ite_offset_products_distribute_through_zero_extension() {
    let decls = "(declare-const x (_ BitVec 24)) (declare-const y (_ BitVec 64)) (declare-const c Bool)";
    for op in ["bvadd", "bvor"] {
        let text = format!(
            "(assert (distinct
                (bvmul ((_ zero_extend 32) ({op} (concat (concat (_ bv0 4) x) (_ bv0 4))
                                                 (ite c (_ bv8 32) (_ bv1 32)))) y)
                (bvadd (bvmul ((_ zero_extend 32) (concat (concat (_ bv0 4) x) (_ bv0 4))) y)
                       (ite c (bvshl y (_ bv3 64)) y))))"
        );
        prove_offset_identity(decls, &text);
    }
    // Not disjoint: this addition is carry-free because of its leading zeros.
    prove_offset_identity(
        decls,
        "(assert (distinct
            (bvmul ((_ zero_extend 32) (bvadd ((_ zero_extend 8) x) (ite c (_ bv8 32) (_ bv1 32)))) y)
            (bvadd (bvmul ((_ zero_extend 40) x) y) (ite c (bvshl y (_ bv3 64)) y))))",
    );
}

#[test]
fn fixed_low_bits_from_assertions_expose_disjoint_offset_products() {
    let decls = "(declare-const x (_ BitVec 32)) (declare-const y (_ BitVec 64)) (declare-const c Bool)";
    prove_offset_identity(
        decls,
        "(assert (= (bvand x (_ bv15 32)) (_ bv1 32)))
         (assert (bvult x (_ bv2147483648 32)))
         (assert (distinct
            (bvmul ((_ zero_extend 32) (bvor x (ite c (_ bv8 32) (_ bv2 32)))) y)
            (bvadd (bvmul ((_ zero_extend 32) x) y)
                   (ite c (bvshl y (_ bv3 64)) (bvshl y (_ bv1 64))))))",
    );
}

#[test]
fn fixed_low_bits_from_a_constant_split_mask_rewrite_products() {
    let decls = "(declare-const x (_ BitVec 32)) (declare-const y (_ BitVec 64))
                 (declare-const k (_ BitVec 32)) (declare-const c Bool)";
    prove_offset_identity(
        decls,
        "(assert (= k (_ bv4 32)))
         (assert (= (bvand x (bvsub (bvshl (_ bv1 32) k) (_ bv1 32))) (_ bv0 32)))
         (assert (distinct
            (bvmul ((_ zero_extend 32) (bvor x (ite c (_ bv8 32) (_ bv2 32)))) y)
            (bvadd (bvmul ((_ zero_extend 32) x) y)
                   (ite c (bvshl y (_ bv3 64)) (bvshl y (_ bv1 64))))))",
    );
}

#[test]
fn conditional_bit_updates_of_a_cleared_suffix_share_the_base_product() {
    let decls = "(declare-const x (_ BitVec 29)) (declare-const y (_ BitVec 64))
                 (declare-const c Bool) (declare-const d Bool)";
    prove_offset_identity(
        decls,
        "(define-fun base () (_ BitVec 32) (concat x (_ bv0 3)))
         (define-fun first () (_ BitVec 32) (ite c (bvor base (_ bv4 32)) base))
         (define-fun second () (_ BitVec 32) (ite d (bvor first (_ bv2 32)) first))
         (assert (distinct
            (bvmul ((_ zero_extend 32) second) y)
            (bvadd (bvmul ((_ zero_extend 32) base) y)
                   (bvadd (ite d (bvshl y (_ bv1 64)) (_ bv0 64))
                          (ite c (bvshl y (_ bv2 64)) (_ bv0 64))))))",
    );
}

#[test]
fn sparse_delta_product_shares_shifted_partial_rows() {
    let decls = "(declare-const y (_ BitVec 64)) (declare-const c Bool) (declare-const d Bool)";
    prove_offset_identity(
        decls,
        "(assert (distinct
            (bvmul (ite c (ite d (_ bv6 64) (_ bv4 64)) (ite d (_ bv2 64) (_ bv0 64))) y)
            (bvadd (ite d (bvshl y (_ bv1 64)) (_ bv0 64))
                   (ite c (bvshl y (_ bv2 64)) (_ bv0 64)))))",
    );
}

#[test]
fn asserted_sum_cancels_the_shared_product_in_a_compared_sum() {
    let decls = "(declare-const n (_ BitVec 32)) (declare-const x (_ BitVec 64)) (declare-const y (_ BitVec 64))
                 (declare-const a (_ BitVec 64)) (declare-const b (_ BitVec 64))";
    prove_offset_identity(
        decls,
        "(define-fun product () (_ BitVec 64) (bvmul x y))
         (assert (= ((_ zero_extend 32) n) (bvadd product (bvadd a b))))
         (assert (distinct ((_ zero_extend 32) n) (bvadd (bvadd product a) b)))",
    );
}

#[test]
fn sum_cancellation_keeps_the_assumed_anchor_opaque() {
    let decls = "(declare-const n (_ BitVec 2)) (declare-const x (_ BitVec 2))";
    prove_offset_identity(
        decls,
        "(define-fun t () Bool (= n (bvadd x #b01)))
         (assert (= n (bvadd x (ite t #b10 #b01))))",
    );
}

#[test]
fn sum_cancellation_does_not_visit_anchor_only_comparisons() {
    let mut s = Solver::with_config(engine(1));
    let (n, x) = (s.declare_bv("n", 2), s.declare_bv("x", 2));
    let (one, two) = (s.bv_u64(1, 2), s.bv_u64(2, 2));
    let sum = s.bvadd(x, one);
    let t = s.eq(n, sum);
    let delta = s.ite(t, two, one);
    let other_sum = s.bvadd(x, delta);
    let anchor = s.eq(n, other_sum);
    s.assert(anchor);
    s.config_mut().term_limit = s.terms().len() as u64;
    let result = s.check_sat();
    assert!(matches!(result, SolveResult::Unsat(_)), "{result:?}");
}

#[test]
fn guarded_subtractions_cancel_the_widened_conditional_decrements() {
    let decls = "(declare-const r (_ BitVec 32)) (declare-const a (_ BitVec 32)) (declare-const b (_ BitVec 32))";
    prove_offset_identity(
        decls,
        "(define-fun underflow () Bool
            (= ((_ extract 32 32) (bvsub ((_ zero_extend 1) r) ((_ zero_extend 1) a))) #b1))
         (define-fun first () (_ BitVec 32) (ite underflow r (bvsub r a)))
         (define-fun second () (_ BitVec 32) (ite (bvult first b) first (bvsub first b)))
         (assert (distinct ((_ zero_extend 32) r)
            (bvadd ((_ zero_extend 32) second)
                   (bvadd (ite (bvult first b) (_ bv0 64) ((_ zero_extend 32) b))
                          (ite underflow (_ bv0 64) ((_ zero_extend 32) a))))))",
    );
}

#[test]
fn wide_subtraction_top_bit_is_the_unsigned_borrow() {
    let decls = "(declare-const a (_ BitVec 32)) (declare-const b (_ BitVec 32))";
    prove_offset_identity(
        decls,
        "(assert (distinct
            (= ((_ extract 32 32) (bvsub ((_ zero_extend 1) a) ((_ zero_extend 1) b))) #b1)
            (bvult a b)))",
    );
}

#[test]
fn division_continues_from_a_bounded_residual_without_a_full_product() {
    let text = |signed: bool, k: u32, range: bool| {
        let signs = |x: &str| format!("(bvslt {x} (_ bv0 32))");
        let mag = |x: &str| format!("(ite {} (bvneg {x}) {x})", signs(x));
        let (n, d) = if signed { (mag("n"), mag("d")) } else { ("n".into(), "d".into()) };
        let output =
            if signed { format!("(ite (xor {} {}) (bvneg out) out)", signs("n"), signs("d")) } else { "out".into() };
        let division = if signed { "bvsdiv" } else { "bvudiv" };
        let mut steps = String::new();
        let mut q = "q".to_string();
        let mut r = "r".to_string();
        for j in (k.saturating_sub(4)..k).rev() {
            steps.push_str(&format!(
                "(define-fun fit{j} () Bool (bvuge (bvlshr {r} (_ bv{j} 32)) denom))
                 (define-fun q{j} () (_ BitVec 32) (ite fit{j} (bvadd {q} (_ bv{} 32)) {q}))
                 (define-fun r{j} () (_ BitVec 32) (ite fit{j} (bvsub {r} (bvshl denom (_ bv{j} 32))) {r}))\n",
                1 << j
            ));
            (q, r) = (format!("q{j}"), format!("r{j}"));
        }
        let residual =
            if range { format!("(bvuge (bvlshr {r} (_ bv{} 32)) denom)", k - 4) } else { format!("(bvult {r} denom)") };
        format!(
            "(set-logic QF_BV)
            (declare-const n (_ BitVec 32)) (declare-const d (_ BitVec 32))
            (declare-const q (_ BitVec 32)) (declare-const r (_ BitVec 32))
            (define-fun denom () (_ BitVec 32) {d})
            {steps}
            (define-fun out () (_ BitVec 32) {q})
            (assert {residual})
            (assert (bvult (bvlshr r (_ bv{k} 32)) denom))
            (assert (= ((_ zero_extend 32) {n})
                       (bvadd (bvmul ((_ zero_extend 32) q) ((_ zero_extend 32) denom)) ((_ zero_extend 32) r))))
            (assert (distinct ({division} n d) {output}))
            (check-sat)"
        )
    };
    for (signed, k, range) in
        [(false, 2, false), (true, 2, false), (false, 5, false), (true, 5, false), (false, 5, true)]
    {
        let config = Config { max_refinements: 0, tick_limit: Some(1_000_000), ..engine(16) };
        let (_, results) = sat_smt::smtlib::run_script(&text(signed, k, range), config).unwrap();
        assert!(
            matches!(results.as_slice(), [SolveResult::Unsat(_)]),
            "signed={signed}, k={k}, range={range}: {results:?}"
        );
    }
}

#[test]
fn absent_residual_bounds_do_not_consume_the_term_budget() {
    let mut s = Solver::new();
    let (n, q, d, r) = (s.declare_bv("n", 64), s.declare_bv("q", 64), s.declare_bv("d", 64), s.declare_bv("r", 64));
    let quotient = s.bvudiv(n, d);
    let bound = s.bvule(r, quotient);
    let (nn, qq, dd, rr) = (s.zext(n, 64), s.zext(q, 64), s.zext(d, 64), s.zext(r, 64));
    let product = s.bvmul(qq, dd);
    let sum = s.bvadd(product, rr);
    let identity = s.eq(nn, sum);
    s.assert(identity);
    s.assert(bound);
    // Keep both models explicit as alternatives, so the search is cheap without
    // letting preprocessing substitute any variables into the identity.
    let zero = s.bv_zero(64);
    let one = s.bv_u64(1, 64);
    let d0 = s.eq(d, zero);
    let mut model = |value| {
        let (nn, qq, rr) = (s.eq(n, value), s.eq(q, value), s.eq(r, value));
        s.and(&[d0, nn, qq, rr])
    };
    let (a, b) = (model(zero), model(one));
    let alternatives = s.or2(a, b);
    s.assert(alternatives);
    s.config_mut().term_limit = s.terms().len() as u64 + 32;
    s.set_tick_limit(Some(20_000_000));
    let result = s.check_sat();
    assert!(matches!(result, SolveResult::Sat(_)), "{result:?}");
}

#[test]
fn contradictory_domains_answer_unsat_without_interning_singletons() {
    let mut s = Solver::new();
    let (b, x) = (s.declare_bool("b"), s.declare_bv("x", 8));
    let not_b = s.not(b);
    s.assert(b);
    s.assert(not_b);
    // Each nibble alone fixes a singleton that the propagation pass would intern.
    let (hi, lo) = (s.extract(x, 7, 4), s.extract(x, 3, 0));
    let (a, five) = (s.bv_u64(0xa, 4), s.bv_u64(0x5, 4));
    let (fix_hi, fix_lo) = (s.eq(hi, a), s.eq(lo, five));
    s.assert(fix_hi);
    s.assert(fix_lo);
    s.config_mut().term_limit = s.terms().len() as u64;
    let result = s.check_sat();
    assert!(matches!(result, SolveResult::Unsat(_)), "{result:?}");
}
