//! QF_FP end to end: SMT-LIB2 semantics of NaN, signed zero and unspecified results,
//! rounding-mode terms, and solver answers checked against brute force over Float16.

use sat_smt::fp::soft;
use sat_smt::smtlib::run_script;
use sat_smt::{BvVal, Config, Format, RoundingMode, SolveResult, Solver, Sort};

fn answer(script: &str) -> String {
    let (out, _) = run_script(script, Config::default()).unwrap_or_else(|e| panic!("{e}\n{script}"));
    out.lines().next().unwrap_or("").to_owned()
}

fn check(decls: &str, body: &str) -> String {
    answer(&format!("(set-logic QF_BVFP)\n{decls}\n{body}\n(check-sat)\n"))
}

const XY: &str = "(declare-const x Float32)\n(declare-const y Float32)";

#[test]
fn structural_equality_has_one_nan_and_two_zeros() {
    assert_eq!(check(XY, "(assert (fp.isNaN x)) (assert (fp.isNaN y)) (assert (not (= x y)))"), "unsat");
    assert_eq!(check(XY, "(assert (fp.isNaN x)) (assert (fp.eq x x))"), "unsat");
    assert_eq!(check(XY, "(assert (= x (_ +zero 8 24))) (assert (= y (_ -zero 8 24))) (assert (= x y))"), "unsat");
    assert_eq!(check(XY, "(assert (= x (_ +zero 8 24))) (assert (= y (_ -zero 8 24))) (assert (fp.eq x y))"), "sat");
    // Distinct NaN encodings are one value.
    let nans =
        "(assert (= x ((_ to_fp 8 24) #x7fc00001))) (assert (= y ((_ to_fp 8 24) #xffffffff))) (assert (not (= x y)))";
    assert_eq!(check(XY, nans), "unsat");
    // A function of a NaN argument cannot tell NaN encodings apart.
    let f = "(declare-fun f (Float32) (_ BitVec 8))\n(declare-const a (_ BitVec 32))\n(declare-const b (_ BitVec 32))";
    let body = "(assert (fp.isNaN ((_ to_fp 8 24) a))) (assert (fp.isNaN ((_ to_fp 8 24) b))) \
                (assert (not (= (f ((_ to_fp 8 24) a)) (f ((_ to_fp 8 24) b)))))";
    assert_eq!(check(f, body), "unsat");
}

#[test]
fn unspecified_results_are_functions_of_their_arguments() {
    // fp.to_ieee_bv of NaN: any NaN encoding, one per format.
    assert_eq!(check(XY, "(assert (fp.isNaN x)) (assert (= (fp.to_ieee_bv x) #x7fc00001))"), "sat");
    assert_eq!(check(XY, "(assert (fp.isNaN x)) (assert (= (fp.to_ieee_bv x) #x00000000))"), "unsat");
    assert_eq!(
        check(XY, "(assert (fp.isNaN x)) (assert (fp.isNaN y)) (assert (not (= (fp.to_ieee_bv x) (fp.to_ieee_bv y))))"),
        "unsat"
    );
    // Out-of-range integer conversions depend on the rounding mode and the value only.
    let big = "(assert (= x ((_ to_fp 8 24) RNE #x00000200)))";
    assert_eq!(check(XY, &format!("{big} (assert (not (= ((_ fp.to_ubv 8) RNE x) ((_ fp.to_ubv 8) RTZ x))))")), "sat");
    assert_eq!(
        check(
            XY,
            &format!("{big} (assert (= y x)) (assert (not (= ((_ fp.to_ubv 8) RNE x) ((_ fp.to_ubv 8) RNE y))))")
        ),
        "unsat"
    );
    assert_eq!(check(XY, "(assert (fp.isNaN x)) (assert (not (= ((_ fp.to_sbv 8) RNE x) #x00)))"), "sat");
    // In range, the result is determined.
    let small = "(assert (= x ((_ to_fp 8 24) RNE #x000000ff)))";
    assert_eq!(check(XY, &format!("{small} (assert (not (= ((_ fp.to_ubv 8) RNE x) #xff)))")), "unsat");
    // fp.min of zeros of opposite signs: either zero, a function of the argument order.
    let zeros = "(assert (= x (_ +zero 8 24))) (assert (= y (_ -zero 8 24)))";
    assert_eq!(check(XY, &format!("{zeros} (assert (= (fp.min x y) (_ -zero 8 24)))")), "sat");
    assert_eq!(check(XY, &format!("{zeros} (assert (= (fp.min x y) (_ +zero 8 24)))")), "sat");
    assert_eq!(check(XY, &format!("{zeros} (assert (not (fp.isZero (fp.min x y))))")), "unsat");
    assert_eq!(check(XY, &format!("{zeros} (assert (not (= (fp.max x y) (fp.max x y))))")), "unsat");
    assert_eq!(check(XY, &format!("{zeros} (assert (not (= (fp.min x y) (fp.min y x))))")), "sat");
}

#[test]
fn rounding_mode_terms_take_five_values() {
    let decls = "(declare-const r RoundingMode)";
    let body = "(assert (distinct r RNE RNA RTP RTN))";
    // Both the exhaustive search and the bit-blaster see five modes.
    let config = Config { exhaustive_limit: 0, ..Config::default() };
    let blasted = format!("(set-logic QF_FP)\n{decls}\n{body}\n(assert (not (= r RTZ)))\n(check-sat)\n");
    assert_eq!(run_script(&blasted, config).expect("script").0, "unsat\n");
    assert_eq!(check(decls, &format!("{body} (assert (not (= r RTZ)))")), "unsat");
    let script = format!("(set-logic QF_FP)\n{decls}\n{body}\n(check-sat)\n(get-value (r))\n");
    let (out, _) = run_script(&script, Config::default()).expect("script");
    assert_eq!(out, "sat\n((r RTZ))\n");
    assert_eq!(check(decls, "(assert (= r roundTowardZero)) (assert (not (= r RTZ)))"), "unsat");
}

#[test]
fn models_print_like_z3() {
    let script = "(set-logic QF_FP)\n(declare-const x Float32)\n\
                  (assert (fp.eq (fp.add RNE x (fp #b0 #x7f #b00000000000000000000000)) (_ +zero 8 24)))\n\
                  (check-sat)\n(get-value (x (fp.neg x) (fp.sqrt RNE x) (fp.abs (fp.div RNE x (_ +zero 8 24)))))\n";
    let (out, _) = run_script(script, Config::default()).expect("script");
    assert_eq!(
        out,
        "sat\n((x (fp #b1 #b01111111 #b00000000000000000000000))\n \
         ((fp.neg x) (fp #b0 #b01111111 #b00000000000000000000000))\n \
         ((fp.sqrt RNE x) (_ NaN 8 24))\n \
         ((fp.abs (fp.div RNE x (_ +zero 8 24))) (_ +oo 8 24)))\n"
    );
}

#[test]
fn sort_errors_are_reported() {
    for (decls, body, error) in [
        (XY, "(assert (fp.add x x x))", "rounding mode"),
        ("(declare-const x Float32)\n(declare-const h Float16)", "(assert (fp.lt x h))", "one format"),
        (XY, "(assert (= (fp.rem x y) x))", "fp.rem"),
        ("(declare-const x (_ FloatingPoint 1 24))", "", "not a supported format"),
    ] {
        let script = format!("{decls}\n{body}\n(check-sat)\n");
        let got = run_script(&script, Config::default());
        assert!(got.as_ref().is_err_and(|e| e.contains(error)), "{body}: {got:?}");
    }
}

/// Every Float16 `x`, evaluated with the reference evaluator, decides predicates over one
/// variable; the solver must agree (and its models are validated against the same
/// evaluator).
#[test]
fn float16_answers_agree_with_brute_force() {
    let f = Format::F16;
    let all: Vec<BvVal> = (0..1u64 << 16).map(|v| BvVal::from_u64(v, 16)).collect();
    let c = |v: f32| -> BvVal {
        // Float16 constants built from their f32 encodings: exact for these values.
        soft::rounded(
            sat_smt::Rounded::ToFp(f),
            Format::F32,
            RoundingMode::Rne,
            &[&BvVal::from_u64(u64::from(v.to_bits()), 32)],
        )
        .0
    };
    let two = c(2.0);
    let third = soft::rounded(sat_smt::Rounded::Div, f, RoundingMode::Rne, &[&c(1.0), &c(3.0)]).0;
    for rm in RoundingMode::ALL {
        type Pred = Box<dyn Fn(&BvVal) -> bool>;
        let square_is_two: Pred = {
            let two = two.clone();
            Box::new(move |x| soft::eq(f, &soft::rounded(sat_smt::Rounded::Mul, f, rm, &[x, x]).0, &two))
        };
        let thirds: Pred = {
            let third = third.clone();
            Box::new(move |x| {
                let sum = soft::rounded(sat_smt::Rounded::Add, f, rm, &[x, x]).0;
                let sum = soft::rounded(sat_smt::Rounded::Add, f, rm, &[&sum, x]).0;
                soft::lt(f, x, &third) && soft::is_normal(f, &sum) && soft::eq(f, &sum, &BvVal::from_u64(0x3c00, 16))
            })
        };
        let root: Pred = Box::new(move |x| {
            let r = soft::rounded(sat_smt::Rounded::Sqrt, f, rm, &[x]).0;
            soft::is_subnormal(f, x) && soft::eq(f, &soft::rounded(sat_smt::Rounded::Mul, f, rm, &[&r, &r]).0, x)
        });
        for (name, pred) in [("x*x = 2", square_is_two), ("3x = 1, x < 1/3", thirds), ("sqrt(x)^2 = x subnormal", root)]
        {
            let expected = all.iter().any(&pred);
            let mut s = Solver::new();
            let x = s.declare("x", Sort::Fp(f));
            let r = s.rm(rm);
            let goal = match name {
                "x*x = 2" => {
                    let sq = s.fp_mul(r, x, x);
                    let two = s.fp_const(f, &two);
                    s.fp_eq(sq, two)
                }
                "3x = 1, x < 1/3" => {
                    let sum = s.fp_add(r, x, x);
                    let sum = s.fp_add(r, sum, x);
                    let one = s.fp_const(f, &BvVal::from_u64(0x3c00, 16));
                    let third = s.fp_const(f, &third);
                    let below = s.fp_lt(x, third);
                    let normal = s.fp_is_normal(sum);
                    let is_one = s.fp_eq(sum, one);
                    s.and(&[below, normal, is_one])
                }
                _ => {
                    let root = s.fp_sqrt(r, x);
                    let sq = s.fp_mul(r, root, root);
                    let sub = s.fp_is_subnormal(x);
                    let back = s.fp_eq(sq, x);
                    s.and2(sub, back)
                }
            };
            s.assert(goal);
            let got = s.check_sat();
            assert_eq!(s.stats().exhaustive_checks, 1, "{name} {rm:?}: one Float16 variable is searched exhaustively");
            match (&got, expected) {
                (SolveResult::Sat(model), true) => {
                    let v = model.eval_bv(s.terms(), x).expect("a value");
                    assert!(pred(&v), "{name} {rm:?}: model {v:?} fails the predicate");
                }
                (SolveResult::Unsat(_), false) => {}
                _ => panic!("{name} {rm:?}: expected sat={expected}, got {got:?}"),
            }
        }
    }
}

/// The eager CNF encodes the circuits and the hidden functions of unspecified results;
/// its UNSAT answers and validated models match the incremental solver's.
#[test]
fn certified_cnf_encodes_floating_point_eagerly() {
    let f = Format::F16;
    let build = |strict: bool| {
        let mut s = Solver::new();
        let (x, y) = (s.declare("x", Sort::Fp(f)), s.declare("y", Sort::Fp(f)));
        let r = s.declare("r", Sort::RoundingMode);
        // x + y = y + x in every mode (NaN included: = treats NaN as one value).
        let (xy, yx) = (s.fp_add(r, x, y), s.fp_add(r, y, x));
        let commute = s.eq(xy, yx);
        // min(x, y) is one of them, and congruent in its arguments.
        let (m1, m2) = (s.fp_min(x, y), s.fp_min(x, y));
        let same = s.eq(m1, m2);
        let goal = if strict {
            let both = s.and2(commute, same);
            s.not(both)
        } else {
            let nan = s.fp_is_nan(xy);
            let not_nan = s.not(nan);
            let zero = s.fp_zero(f, true);
            let neg_zero = s.eq(xy, zero);
            s.and2(not_nan, neg_zero)
        };
        s.assert(goal);
        (s, x, y, r)
    };
    let (mut s, ..) = build(true);
    let cert = s.certified_cnf(1 << 16).expect("eager encoding");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::baseline());
    cdcl.add_cnf(cert.cnf());
    assert_eq!(cdcl.solve(), sat_types::Status::Unsat);
    let (mut s, x, y, r) = build(false);
    let cert = s.certified_cnf(1 << 16).expect("eager encoding");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::baseline());
    cdcl.add_cnf(cert.cnf());
    assert_eq!(cdcl.solve(), sat_types::Status::Sat);
    let bits: Vec<bool> = (0..cert.cnf().num_vars())
        .map(|k| cdcl.model_value(sat_types::Var::from_index(k).positive()) == Some(true))
        .collect();
    let model = s.certified_model(&cert, &bits).expect("validated model");
    // -0 sums: both operands -0, or opposite values toward negative.
    let (vx, vy) = (model.eval_bv(&s, x).expect("x"), model.eval_bv(&s, y).expect("y"));
    let mode = RoundingMode::from_code(model.eval_bv(&s, r).expect("r").low_u64()).expect("a mode");
    let sum = soft::rounded(sat_smt::Rounded::Add, f, mode, &[&vx, &vy]).0;
    assert_eq!(sum, f.zero(true));
}
