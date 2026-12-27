//! QF_FP end to end: SMT-LIB2 semantics of NaN, signed zero and unspecified results,
//! rounding-mode terms, and solver answers checked against brute force over Float16.

use sat_smt::fp::soft;
use sat_smt::smtlib::run_script;
use sat_smt::{BvVal, Config, Format, Reason, RoundingMode, SolveResult, Solver, Sort};

fn answer(script: &str) -> String {
    let (out, _) = run_script(script, Config::default()).unwrap_or_else(|e| panic!("{e}\n{script}"));
    out.lines().next().unwrap_or("").to_owned()
}

fn check(decls: &str, body: &str) -> String {
    answer(&format!("(set-logic QF_BVFP)\n{decls}\n{body}\n(check-sat)\n"))
}

const XY: &str = "(declare-const x Float32)\n(declare-const y Float32)";

#[test]
fn word_evaluator_searches_nan_slots_without_solver_handles() {
    use sat_smt::{CpuWordEvaluator, Program, WordEvaluator, WordSearch};
    let mut s = Solver::new();
    let nan = s.fp_nan(Format::new(8, 24).expect("binary32"));
    let bits = s.fp_to_ieee(nan);
    let payload = s.bv_u64(0x7fc0_1234, 32);
    let equal = s.eq(bits, payload);
    let program = Program::compile(&s, &[equal]).expect("word fragment");
    assert_eq!(program.num_inputs(), 1);
    assert_eq!(
        CpuWordEvaluator.search(&program, &[vec![0x7fc0_0000, 0x7fc0_1234]], &|| false),
        WordSearch::Found(vec![0x7fc0_1234])
    );
}

#[test]
fn nan_encoding_is_private_but_replays_in_the_model() {
    let mut s = Solver::new();
    let public = s.declare_bv("fp.to_ieee_bv!nan!8!24", 32);
    let f = Format::new(8, 24).expect("binary32");
    let nan = s.fp_nan(f);
    let bits = s.fp_to_ieee(nan);
    let x = s.declare("x", Sort::Fp(f));
    let symbolic = s.fp_to_ieee(x);
    for (input, output) in [(x, symbolic), (nan, bits)] {
        assert_eq!(s.arg(output, 0), input);
        assert_eq!(s.args(output), [input]);
        assert_eq!(s.topological(&[output]), [input, output]);
    }
    assert_eq!(s.substitute_pairs(&[symbolic], &[(x, nan)]), [bits]);
    let is_nan = s.fp_is_nan(x);
    s.assert(is_nan);
    let payload = s.bv_u64(0x7fc0_1234, 32);
    for t in [bits, public] {
        let pinned = s.eq(t, payload);
        s.assert(pinned);
    }
    let SolveResult::Sat(model) = s.check_sat() else { panic!("satisfiable") };
    assert_eq!(model.assigned(), [public, x]);
    assert_eq!(model.eval_bv(&s, symbolic), Some(BvVal::from_u64(0x7fc0_1234, 32)));
    assert_eq!(model.eval_bv(&s, bits), Some(BvVal::from_u64(0x7fc0_1234, 32)));
}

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

/// Rounding to an integral value overflows in a format whose largest finite value is
/// not an integer: in (2, 3), 3.5 rounds to +oo.
#[test]
fn round_to_integral_overflows_in_tiny_formats() {
    let x = "(ite c (fp #b0 #b10 #b11) (_ +zero 2 3))";
    let body = format!("(assert c) (assert (fp.isInfinite (fp.roundToIntegral RNE {x})))");
    assert_eq!(check("(declare-const c Bool)", &body), "sat");
    let finite = "(assert (not (fp.isNaN y))) (assert (not (fp.isInfinite y))) \
                  (assert (fp.isInfinite (fp.roundToIntegral RNA y)))";
    assert_eq!(check("(declare-const y (_ FloatingPoint 2 3))", finite), "sat");
}

/// Exact evaluation needs about four significands of intermediate width: wider
/// formats are rejected, and the widest accepted one evaluates the widest
/// intermediate (a fused multiply-add whose addend is far below the product).
#[test]
fn significand_widths_stay_within_exact_intermediates() {
    let one = "((_ to_fp 2 32768) (concat #b001 (_ bv0 32767)))";
    let script = format!("(set-logic QF_BVFP)\n(assert (fp.eq (fp.mul RNE {one} {one}) {one}))\n(check-sat)\n");
    let rejected = run_script(&script, Config::default());
    assert!(rejected.as_ref().is_err_and(|e| e.contains("2 32768) is not a supported")), "{rejected:?}");
    let f = Format::new(17, Format::MAX_SB).expect("the widest significand");
    let p = f.sb();
    let one_field = f.bias() as u64;
    // x = 1 + 2^-(p-1), so x * x = 1 + 2^-(p-2) + 2^-(2p-2); z is just inside sb + 3
    // extra bits below the product, with a full significand.
    let x = positive(f, one_field, &BvVal::from_u64(1, p - 1));
    let z_field = -3 * i64::from(p) - 2 + f.bias();
    let z = positive(f, z_field as u64, &BvVal::ones(p - 1));
    let fma = |rm| soft::rounded(sat_smt::Rounded::Fma, f, rm, &[&x, &x, &z]).0;
    assert_eq!(fma(RoundingMode::Rtz), positive(f, one_field, &BvVal::from_u64(2, p - 1)));
    assert_eq!(fma(RoundingMode::Rtp), positive(f, one_field, &BvVal::from_u64(3, p - 1)));
}

/// The encoding of a positive value with biased exponent `field` and fraction `frac`.
fn positive(f: Format, field: u64, frac: &BvVal) -> BvVal {
    BvVal::zero(1).concat(&BvVal::from_u64(field, f.eb())).concat(frac)
}

/// Integer conversions at the widest bit-vector: a signed all-ones input is -1, and a
/// value needing one bit more than the target is out of range (unspecified).
#[test]
fn widest_integer_conversions_are_exact() {
    let minus_one = "(fp #b1 #x7f #b00000000000000000000000)";
    let body = format!("(assert (not (= ((_ to_fp 8 24) RNE (bvnot (_ bv0 65535))) {minus_one})))");
    assert_eq!(check("", &body), "unsat");
    // 2^65535 in (18, 2).
    let field = 65_535 + (1 << 17) - 1;
    let big = format!("(fp #b0 #b{field:018b} #b0)");
    let decls = "(declare-const r (_ BitVec 65535))";
    assert_eq!(check(decls, &format!("(assert (= r ((_ fp.to_ubv 65535) RNE {big})))")), "sat");
    let f = Format::new(18, 2).expect("format");
    let bits = positive(f, field, &BvVal::zero(1));
    assert_eq!(soft::to_int(f, RoundingMode::Rne, &bits, 65_535, false), None);
}

/// Theory names do not shadow user symbols that merely start with `fp`, and indexed
/// floating-point sorts and constants take exactly two indices.
#[test]
fn floating_point_names_and_indices_are_exact() {
    let decls = "(declare-fun fproxy (Float16) Bool)\n(declare-const x Float16)";
    assert_eq!(check(decls, "(assert (fproxy x)) (assert (not (fproxy (fp.neg x))))"), "sat");
    for bad in ["(declare-const y (_ FloatingPoint 5 11 3))\n", "(assert (fp.isNaN (_ NaN 5 11 7)))\n"] {
        let script = format!("(set-logic QF_FP)\n{bad}(check-sat)\n");
        assert!(run_script(&script, Config::default()).is_err(), "{bad}");
    }
}

/// Outside a floating-point logic, `fp.`-names are ordinary user symbols.
#[test]
fn user_definitions_of_floating_point_names_are_honored() {
    let script = "(set-logic QF_BV)\n(define-fun fp.abs ((x Bool)) Bool x)\n(assert (fp.abs true))\n(check-sat)\n";
    assert_eq!(answer(script), "sat");
}

/// Negating twice is the value with a NaN made canonical, as each negation does.
#[test]
fn double_negation_keeps_canonical_nan() {
    let f = Format::new(2, 2).expect("format");
    let mut s = Solver::new();
    let b = s.declare("b", Sort::BitVec(4));
    let all_ones = s.bv_u64(0b1111, 4);
    let pinned = s.eq(b, all_ones);
    s.assert(pinned);
    let x = s.fp_from_ieee(f, b);
    let once = s.fp_neg(x);
    let twice = s.fp_neg(once);
    let SolveResult::Sat(model) = s.check_sat() else { panic!("satisfiable") };
    assert_eq!(model.eval_bv(&s, twice), Some(f.nan()));
}

/// In floating-point logics (and without `set-logic`) the theory's names are reserved:
/// declaring or defining one is an error.
#[test]
fn floating_point_builtins_are_reserved_in_floating_point_logics() {
    for logic in ["(set-logic QF_FP)\n", "(set-logic QF_AUFBVFP)\n", "(set-logic ALL)\n", ""] {
        for decl in [
            "(define-fun fp.isNaN ((x Float16)) Bool true)",
            "(declare-const RNE Bool)",
            "(declare-fun fp (Bool) Bool)",
            // Reserved although the real-valued conversion is not supported.
            "(define-fun fp.to_real ((x Float16)) Bool true)",
        ] {
            let script = format!("{logic}{decl}\n(check-sat)\n");
            assert!(run_script(&script, Config::default()).is_err(), "{script}");
        }
    }
    assert_eq!(answer("(set-logic QF_BV)\n(declare-const RNE Bool)\n(assert RNE)\n(check-sat)\n"), "sat");
}

/// Consistency lemmas between hidden-function applications of a popped scope are kept
/// but do not count against a later check's refinement budget. (Without variable
/// elimination, the popped results keep their saved phases and collide.)
#[test]
fn popped_conversions_do_not_charge_later_checks() {
    let mut cdcl = sat_cdcl::Config::baseline();
    cdcl.eliminate = false;
    let config = Config { exhaustive_limit: 0, max_refinements: 0, cdcl, ..Config::default() };
    let mut s = Solver::with_config(config);
    let (r, t) = (s.declare("r", Sort::RoundingMode), s.declare("t", Sort::RoundingMode));
    s.push();
    let inf = s.fp_inf(Format::F16, false);
    let (cr, ct) = (s.fp_to_int(r, inf, 1, false), s.fp_to_int(t, inf, 1, false));
    let (zero, one) = (s.bv_u64(0, 1), s.bv_u64(1, 1));
    let same = s.eq(r, t);
    for goal in [s.not(same), s.eq(cr, zero), s.eq(ct, one)] {
        s.assert(goal);
    }
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)), "different modes, different unspecified results");
    s.pop(1);
    let rne = s.rm(RoundingMode::Rne);
    let (r_rne, t_rne) = (s.eq(r, rne), s.eq(t, rne));
    let result = s.check_sat_assuming(&[r_rne, t_rne]);
    assert!(matches!(result, SolveResult::Sat(_)), "{result:?}");
}

#[test]
fn certified_conversions_skip_distinct_constant_keys() {
    const COUNT: usize = 512;
    let mut s = Solver::new();
    let rne = s.rm(RoundingMode::Rne);
    let zero = s.bv_u64(0, 1);
    let one = s.bv_u64(1, 1);
    for i in 0..COUNT {
        let negative = BvVal::from_u64(0xbf80_0000 + i as u64, 32);
        let x = s.fp_const(Format::F32, &negative);
        let result = s.fp_to_int(rne, x, 1, false);
        let expected = if i % 2 == 0 { zero } else { one };
        let eq = s.eq(result, expected);
        s.assert(eq);
    }

    let before = s.len();
    let cert = s.certified_cnf(1 << 16).expect("eager encoding");
    let added = s.len() - before;
    assert!(added <= COUNT, "{added} terms interned for {COUNT} distinct constant keys");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::baseline());
    cdcl.add_cnf(cert.cnf());
    assert_eq!(cdcl.solve(), sat_types::Status::Sat);

    // A symbolic key can still equal a fixed one and must agree on its result.
    let mode = s.declare("mode", Sort::RoundingMode);
    let same_mode = s.eq(mode, rne);
    s.assert(same_mode);
    let x = s.fp_const(Format::F32, &BvVal::from_u64(0xbf80_0000, 32));
    let result = s.fp_to_int(mode, x, 1, false);
    let different_result = s.eq(result, one);
    s.assert(different_result);
    let cert = s.certified_cnf(1 << 16).expect("eager encoding");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::baseline());
    cdcl.add_cnf(cert.cnf());
    assert_eq!(cdcl.solve(), sat_types::Status::Unsat);
}

/// Review regression: certified saturation paired conversions sharing a symbolic
/// rounding mode but distinct constant operands, building a conclusion for each of the
/// quadratically many pairs whose premise is already false.
#[test]
fn certified_conversions_skip_keys_with_distinct_constant_operands() {
    const COUNT: usize = 512;
    let mut s = Solver::new();
    let mode = s.declare("mode", Sort::RoundingMode);
    let zero = s.bv_u64(0, 1);
    for i in 0..COUNT {
        let negative = BvVal::from_u64(0xbf80_0000 + i as u64, 32);
        let x = s.fp_const(Format::F32, &negative);
        let result = s.fp_to_int(mode, x, 1, false);
        let eq = s.eq(result, zero);
        s.assert(eq);
    }
    let before = s.len();
    let cert = s.certified_cnf(1 << 16).expect("eager encoding");
    let added = s.len() - before;
    assert!(added <= 4 * COUNT, "{added} terms interned for {COUNT} keys with distinct constant operands");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::baseline());
    cdcl.add_cnf(cert.cnf());
    assert_eq!(cdcl.solve(), sat_types::Status::Sat);
}

/// Review regression: one conversion with a symbolic operand put every conversion in one
/// bucket, so certification inspected the quadratically many pairs of distinct constant
/// operands although only the pairs with the symbolic one can be congruent.
#[test]
fn certified_conversions_pair_only_compatible_keys() {
    let run = |count: u64| {
        let mut s = Solver::new();
        let mode = s.declare("mode", Sort::RoundingMode);
        let zero = s.bv_u64(0, 1);
        for i in 0..count {
            let negative = BvVal::from_u64(0xbf80_0000 + i, 32);
            let x = s.fp_const(Format::F32, &negative);
            let result = s.fp_to_int(mode, x, 1, false);
            let eq = s.eq(result, zero);
            s.assert(eq);
        }
        let free = s.declare("free", Sort::Fp(Format::F32));
        let result = s.fp_to_int(mode, free, 1, false);
        let eq = s.eq(result, zero);
        s.assert(eq);
        let started = std::time::Instant::now();
        s.certified_cnf(1 << 20).expect("eager encoding");
        started.elapsed()
    };
    let (small, large) = (run(512), run(4_096));
    assert!(large < small * 24, "{large:?} for 4,096 conversions vs {small:?} for 512");
}

/// Review regression: applications differing only in a constant beyond the first 64
/// arguments were all paired (and rejected one pair at a time) in certification.
#[test]
fn certified_applications_split_on_any_constant_position() {
    let run = |count: u64| {
        let mut s = Solver::new();
        let mut domain = vec![Sort::BitVec(8); 64];
        domain.push(Sort::BitVec(16));
        let f = s.declare_fun("f", &domain, Sort::BitVec(8));
        let shared: Vec<_> = (0..64).map(|i| s.declare_bv(&format!("s{i}"), 8)).collect();
        let zero = s.bv_u64(0, 8);
        for i in 0..count {
            let mut args = shared.clone();
            args.push(s.bv_u64(i, 16));
            let app = s.apply(f, &args);
            let eq = s.eq(app, zero);
            s.assert(eq);
        }
        let started = std::time::Instant::now();
        s.certified_cnf(1 << 20).expect("eager encoding");
        started.elapsed()
    };
    let (small, large) = (run(256), run(2_048));
    assert!(large < small * 24, "{large:?} for 2,048 applications vs {small:?} for 256");
}

/// Review regression: with one symbolic argument at position 65 the constants there no
/// longer partitioned the applications, and the constant patterns covered only the
/// first 64 positions, so every pair of distinct constant keys was formed.
#[test]
fn certified_applications_join_on_every_constant_position() {
    let run = |count: u64| {
        let mut s = Solver::new();
        let mut domain = vec![Sort::BitVec(8); 64];
        domain.push(Sort::BitVec(16));
        let f = s.declare_fun("f", &domain, Sort::BitVec(8));
        let shared: Vec<_> = (0..64).map(|i| s.declare_bv(&format!("s{i}"), 8)).collect();
        let zero = s.bv_u64(0, 8);
        let mut last: Vec<_> = (0..count).map(|i| s.bv_u64(i, 16)).collect();
        last.push(s.declare_bv("free", 16));
        for key in last {
            let mut args = shared.clone();
            args.push(key);
            let app = s.apply(f, &args);
            let eq = s.eq(app, zero);
            s.assert(eq);
        }
        let started = std::time::Instant::now();
        s.certified_cnf(1 << 20).expect("eager encoding");
        started.elapsed()
    };
    let (small, large) = (run(256), run(2_048));
    assert!(large < small * 24, "{large:?} for 2,048 applications vs {small:?} for 256");
}

/// Review regression: applications with distinct constant patterns (and one fully
/// symbolic application keeping any position from partitioning them) joined every pair
/// of patterns, although only the pairs with the symbolic one can be congruent.
#[test]
fn certified_applications_join_patterns_without_pairing_them() {
    let run = |flags: u32| {
        let mut s = Solver::new();
        let mut domain = vec![Sort::Fp(Format::F32)];
        domain.extend((0..flags).map(|_| Sort::Bool));
        let f = s.declare_fun("f", &domain, Sort::BitVec(8));
        let symbolic: Vec<_> = (0..flags).map(|j| s.declare_bool(&format!("b{j}"))).collect();
        let (yes, zero) = (s.tt(), s.bv_u64(0, 8));
        let mut keys = Vec::new();
        for i in 0..1u64 << flags {
            let mut args = vec![s.fp_const(Format::F32, &BvVal::from_u64(0x3f80_0000 + i, 32))];
            args.extend((0..flags).map(|j| if i >> j & 1 == 1 { yes } else { symbolic[j as usize] }));
            keys.push(args);
        }
        let mut wild = vec![s.declare("x", Sort::Fp(Format::F32))];
        wild.extend_from_slice(&symbolic);
        keys.push(wild);
        for args in keys {
            let app = s.apply(f, &args);
            let eq = s.eq(app, zero);
            s.assert(eq);
        }
        let started = std::time::Instant::now();
        s.certified_cnf(1 << 20).expect("eager encoding");
        started.elapsed()
    };
    let (small, large) = (run(9), run(12));
    assert!(large < small * 24, "{large:?} for 4,096 keys vs {small:?} for 512");
}

/// Review regression: the compatible-pair join copied a large symbolic part into every
/// constant group and rescanned it there before later arguments rejected the pairs, so a
/// linear input forming no pair took quadratic time and memory.
#[test]
fn certified_joins_look_up_symbolic_parts() {
    let run = |n: u64| {
        let mut s = Solver::new();
        let f = s.declare_fun("f", &[Sort::Fp(Format::F32), Sort::BitVec(16), Sort::Bool], Sort::BitVec(8));
        let (yes, no, zero16, zero) = (s.tt(), s.ff(), s.bv_u64(0, 16), s.bv_u64(0, 8));
        let float = |s: &mut Solver, i: u64| s.fp_const(Format::F32, &BvVal::from_u64(0x3f80_0000 + i, 32));
        let mut keys = Vec::new();
        for i in 0..n + 2 {
            let (x, b) = (float(&mut s, i), s.declare_bool(&format!("b{i}")));
            keys.push([x, zero16, b]);
        }
        for i in 0..n {
            let x = s.declare(&format!("x{i}"), Sort::Fp(Format::F32));
            keys.push([x, s.bv_u64(i + 1, 16), no]);
        }
        for i in 0..n + 1 {
            let (x, v) = (float(&mut s, 0x10_0000 + i), s.declare_bv(&format!("v{i}"), 16));
            keys.push([x, v, yes]);
        }
        for args in keys {
            let app = s.apply(f, &args);
            let eq = s.eq(app, zero);
            s.assert(eq);
        }
        let started = std::time::Instant::now();
        s.certified_cnf(1 << 22).expect("eager encoding");
        started.elapsed()
    };
    let (small, large) = (run(512), run(4_096));
    assert!(large < small * 24, "{large:?} for 4,096 per family vs {small:?} for 512");
}

/// Review regression: the certified join emitted every compatible pair, and a lemma term
/// for each, before any was blasted, so a compact input whose pairs exceed any work
/// allowance still took quadratic time and memory to report it.
#[test]
fn certified_joins_stop_at_their_work_allowance() {
    let mut s = Solver::with_config(Config { gate_limit: 100_000, ..Config::default() });
    let f = s.declare_fun("f", &[Sort::BitVec(8)], Sort::BitVec(8));
    let zero = s.bv_u64(0, 8);
    let n = 8_192;
    for i in 0..n {
        let x = s.declare_bv(&format!("x{i}"), 8);
        let app = s.apply(f, &[x]);
        let eq = s.eq(app, zero);
        s.assert(eq);
    }
    let before = s.len();
    assert_eq!(s.certified_cnf(1 << 22).err(), Some(Reason::GateLimit));
    assert!(s.len() - before < 64 * n, "no lemma terms for 33,550,336 pairs");
}

/// Review regression: the join's work came out of the gates left after blasting and
/// ran again on every saturation pass, so a later pass rediscovering an encoded pair
/// reported a gate limit the encoding never reached.
#[test]
fn certified_joins_meter_apart_from_gates() {
    let mut s = Solver::with_config(Config { gate_limit: 7, ..Config::default() });
    let f = s.declare_fun("f", &[Sort::Bool], Sort::Bool);
    for name in ["x", "y"] {
        let x = s.declare_bool(name);
        let app = s.apply(f, &[x]);
        s.assert(app);
    }
    s.certified_cnf(1 << 22).expect("the only lemma takes three gates");
}

/// Review regression: each emitted pair's lemma compares every argument position, and
/// that work went unmetered, so applications sharing most of their arguments cost
/// pairs × arity work inside the budget.
#[test]
fn certified_joins_meter_lemma_construction() {
    let (n, arity) = (4_096u64, 64);
    let mut s = Solver::with_config(Config { gate_limit: 2 * n * n, ..Config::default() });
    let f = s.declare_fun("f", &vec![Sort::Bool; arity], Sort::Bool);
    let shared: Vec<_> = (1..arity).map(|k| s.declare_bool(&format!("s{k}"))).collect();
    for i in 0..n {
        let mut args = shared.clone();
        args.push(s.declare_bool(&format!("x{i}")));
        let app = s.apply(f, &args);
        s.assert(app);
    }
    assert_eq!(s.certified_cnf(1 << 22).err(), Some(Reason::GateLimit));
}

/// Review regression: each certified congruence premise was built by the rewriting
/// equality, which peels a chain of complements and negations again for every constant
/// it is compared with: applications at one deep argument and many constants took
/// quadratic time and memory outside the join's meter.
#[test]
fn certified_lemmas_compare_arguments_without_rewriting() {
    let mut s = Solver::new();
    let f = s.declare_fun("f", &[Sort::BitVec(32)], Sort::Bool);
    let n = 2_048;
    let mut d = s.declare_bv("x", 32);
    for _ in 0..n {
        let negated = s.bvneg(d);
        d = s.bvnot(negated);
    }
    let app = s.apply(f, &[d]);
    s.assert(app);
    // Constants 2^16 apart: no two peel the chain through a shared intermediate value.
    for i in 0..n {
        let c = s.bv_u64(i << 16, 32);
        let app = s.apply(f, &[c]);
        s.assert(app);
    }
    let before = s.len();
    s.certified_cnf(1 << 22).expect("eager encoding");
    assert!(s.len() - before < 64 * n as usize, "linear lemma terms");
}

/// Review regression: each emitted pair was charged per argument, but encoding its
/// lemma walks every bit of the compared words, so wide arguments that differ in one
/// bit cost pairs × width work inside the budget.
#[test]
fn certified_joins_meter_compared_bits() {
    let (n, width) = (2_048, 1_024);
    let mut s = Solver::new();
    let f = s.declare_fun("f", &[Sort::BitVec(width)], Sort::Bool);
    for i in 0..n {
        let b = s.declare_bv(&format!("b{i}"), 1);
        let x = s.zext(b, width - 1);
        let app = s.apply(f, &[x]);
        s.assert(app);
    }
    assert_eq!(s.certified_cnf(1 << 22).err(), Some(Reason::GateLimit));
}
