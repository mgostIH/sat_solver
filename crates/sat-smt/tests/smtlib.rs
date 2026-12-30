//! SMT-LIB2 front end: commands, term syntax, models and scopes.

use sat_smt::smtlib::{Driver, run_script};
use sat_smt::{Config, SolveResult, UnsatCert};

fn run(script: &str) -> String {
    run_script(script, Config::default()).expect("script runs").0
}

#[test]
fn supported_options_change_only_the_requested_behavior() {
    let output = run("(set-option :print-success true)
         (set-option :global-declarations false)
         (set-option :produce-models true)
         (set-option :print-success false)
         (declare-const |a b| Bool) (assert |a b|) (check-sat) (get-value (|a b|))");
    assert_eq!(output, "success\nsuccess\nsuccess\nsat\n((|a b| true))\n");
    let mut driver = Driver::default();
    let mut out = Vec::new();
    driver.run("(set-option :produce-models false) (check-sat)", &mut out).unwrap();
    assert_eq!(out, b"sat\n");
    for bad in ["(get-model)", "(get-value (true))", "(set-option :produce-models true extra)", "(get-model)"] {
        out.clear();
        assert!(driver.run(bad, &mut out).is_err(), "{bad}");
        assert!(out.starts_with(b"(error "));
    }
    out.clear();
    driver.run("(set-option :produce-models true) (get-value (true))", &mut out).unwrap();
    assert_eq!(out, b"((true true))\n");
}

#[test]
fn options_check_the_key_first_and_commit_only_after_acknowledgement() {
    let mut driver = Driver::default();
    let mut out = Vec::new();
    let err = driver.run("(set-option :random-seed 42)", &mut out).unwrap_err();
    assert_eq!(err, "unsupported option :random-seed");
    assert_eq!(out, b"(error \"unsupported option :random-seed\")\n");

    // A zero-capacity writer rejects the success response.
    assert!(driver.run("(set-option :print-success true)", &mut &mut [][..]).is_err());
    out.clear();
    driver.run("(assert true) (check-sat)", &mut out).unwrap();
    assert_eq!(out, b"sat\n");
    driver.run("(set-option :print-success true)", &mut out).unwrap();
    assert!(driver.run("(set-option :produce-models false)", &mut &mut [][..]).is_err());
    out.clear();
    driver.run("(get-value (true))", &mut out).unwrap();
    assert_eq!(out, b"((true true))\n");
}

#[test]
fn invalid_options_report_errors_without_changing_print_success() {
    for bad in [
        "(set-option)",
        "(set-option :print-success)",
        "(set-option print-success false)",
        "(set-option |:print-success| false)",
        "(set-option :print-success false extra)",
        "(set-option :print-success 0)",
        "(set-option :print-success #b0)",
        "(set-option :print-success \"false\")",
        "(set-option :print-success |false|)",
        "(set-option :print-success :false)",
        "(set-option :print-success (not true))",
        "(set-option :print-success FALSE)",
        "(set-option :produce-models nope)",
        "(set-option :global-declarations 0)",
        "(set-option :global-declarations true)",
        "(set-option :produce-proofs true)",
        "(set-option :produce-unsat-cores true)",
        "(set-option :produce-proofs false)",
        "(set-option :unknown false)",
    ] {
        let mut driver = Driver::default();
        let mut out = Vec::new();
        driver.run("(set-option :print-success true)", &mut out).unwrap();
        out.clear();
        assert!(driver.run(bad, &mut out).is_err(), "{bad}");
        assert!(out.starts_with(b"(error "), "{bad}: {out:?}");
        out.clear();
        driver.run("(push 1)", &mut out).unwrap();
        assert_eq!(out, b"success\n", "{bad}");
    }
}

#[test]
fn checks_models_and_values() {
    let out = run(r"
        (set-logic QF_BV)
        (declare-const x (_ BitVec 8))
        (declare-fun y () (_ BitVec 8))
        (define-fun s () (_ BitVec 8) (bvadd x y))
        (assert (= s #x10))
        (assert (bvult x #x05))
        (assert (= ((_ extract 7 4) y) #b0000))
        (check-sat)
        (get-value (s (bvmul x #x02) (= x y)))
        (assert (= x y))
        (check-sat)
    ");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "sat");
    assert!(lines[1].starts_with("((s #x10)"), "{out}");
    assert_eq!(*lines.last().unwrap_or(&""), "unsat", "{out}");
}

#[test]
fn indexed_operators_and_literals() {
    let out = run(r"
        (set-logic QF_BV)
        (declare-const a (_ BitVec 4))
        (assert (= ((_ zero_extend 4) a) #x0a))
        (assert (= ((_ sign_extend 4) a) #xfa))
        (assert (= ((_ rotate_left 1) a) #b0101))
        (assert (= ((_ rotate_right 1) a) #x5))
        (assert (= ((_ repeat 2) a) #xaa))
        (assert (= (concat a #b01) #b101001))
        (assert (= (_ bv10 4) a))
        (assert (= (bvcomp a #xa) #b1))
        (assert (let ((b (bvnot a)) (c a)) (and (= b #x5) (= c #xa))))
        (assert (distinct a #x0 #x1))
        (assert (=> (= a #xa) (bvsgt a #x8) (bvslt a #x0)))
        (assert (xor (= a #xa) false))
        (assert (ite (bvuge a #x9) (bvule a #xa) false))
        (assert (= (bvnand a a) (bvnot a)))
        (assert (= (bvxnor a #x0) (bvnot a)))
        (check-sat)
    ");
    assert_eq!(out.trim(), "sat");
}

#[test]
fn arrays_functions_and_macros() {
    let out = run(r"
        (set-logic QF_AUFBV)
        (declare-fun m () (Array (_ BitVec 32) (_ BitVec 8)))
        (declare-fun f ((_ BitVec 8) (_ BitVec 8)) (_ BitVec 8))
        (define-fun rd ((a (Array (_ BitVec 32) (_ BitVec 8))) (i (_ BitVec 32))) (_ BitVec 8) (select a i))
        (declare-const i (_ BitVec 32))
        (declare-const j (_ BitVec 32))
        (assert (= (rd (store m i #x2a) j) #x2a))
        (assert (not (= (select m j) #x2a)))
        (check-sat)
        (get-value ((= i j)))
        (push 1)
        (assert (not (= i j)))
        (check-sat)
        (pop 1)
        (assert (= (f #x01 (select m i)) (f (select m j) #x01)))
        (assert (= ((as const (Array (_ BitVec 32) (_ BitVec 8))) #x07) (store ((as const (Array (_ BitVec 32) (_ BitVec 8))) #x07) i #x07)))
        (check-sat)
    ");
    assert_eq!(out.lines().collect::<Vec<_>>(), ["sat", "(((= i j) true))", "unsat", "sat"], "{out}");
}

#[test]
fn scopes_undo_declarations_and_reset_starts_over() {
    let out = run(r#"
        (declare-const x (_ BitVec 8))
        (push 2)
        (declare-const y (_ BitVec 8))
        (assert (= x y))
        (check-sat)
        (pop 2)
        (check-sat-assuming ((= x #x01) (not (= x #x01))))
        (reset)
        (declare-const x Bool)
        (assert x)
        (check-sat)
        (echo "hi")
    "#);
    assert!(out.starts_with("sat\nunsat\nsat\n"), "{out}");
    // A popped symbol is gone.
    let err = run_script("(push 1)(declare-const y Bool)(pop 1)(assert y)", Config::default());
    assert!(err.is_err());
}

#[test]
fn errors_are_reported_not_answered() {
    for bad in [
        "(assert (bvadd #x01 #b1))",
        "(declare-const x (_ BitVec 0))",
        "(assert (= #x01))",
        "(assert x)",
        "(check-sat",
        "(get-model)",
        "(assert ((_ extract 8 0) #x01))",
        "(declare-fun f ((Array (_ BitVec 8) (_ BitVec 8))) Bool)",
        // Definitions are elaborated and sort-checked where they are defined.
        "(define-fun f ((p Bool)) Bool (f p)) (assert (f true))",
        "(define-fun f ((p Bool)) Bool (not #b0))",
        // A symbol in scope is never redeclared or shadowed.
        "(declare-const x Bool) (push 1) (declare-const x Bool)",
        "(declare-const x Bool) (define-fun x () Bool true)",
        "(declare-const |true| Bool)",
        "(declare-fun f (Bool) Bool) (assert (let ((f false)) (f false)))",
        "(set-option :global-declarations true)",
    ] {
        let mut d = Driver::new(Config::default());
        let mut out = Vec::new();
        assert!(d.run(bad, &mut out).is_err(), "{bad} must fail");
        assert!(String::from_utf8_lossy(&out).starts_with("(error"), "{bad}");
    }
}

#[test]
fn get_model_prints_declared_constants() {
    let out = run(r"
        (declare-const x (_ BitVec 6))
        (declare-const p Bool)
        (assert (= x #b000101))
        (assert p)
        (check-sat)
        (get-model)
    ");
    assert!(out.contains("(define-fun x () (_ BitVec 6) #b000101)"), "{out}");
    assert!(out.contains("(define-fun p () Bool true)"), "{out}");
    // Unconstrained constants still get a value.
    let out = run("(declare-const p Bool) (declare-const q (_ BitVec 4)) (check-sat) (get-model)");
    assert!(out.contains("(define-fun p () Bool ") && out.contains("(define-fun q () (_ BitVec 4) "), "{out}");
}

#[test]
fn definitions_bind_their_symbols_where_they_are_defined() {
    let out = run(r"
        (declare-const x Bool)
        (define-fun f ((u Bool)) Bool (and u x))
        (declare-const y Bool)
        (define-fun g ((y Bool)) Bool (not y))
        (push 1)
        (assert (f true))
        (assert (not x))
        (check-sat)
        (pop 1)
        (assert y)
        (assert (g false))
        (check-sat)
    ");
    assert_eq!(out.lines().collect::<Vec<_>>(), ["unsat", "sat"], "{out}");
}

#[test]
fn domain_only_constants_take_a_member_of_their_domain() {
    // Odd and at least 2: the interval's low end (2) is not a member.
    let out = run(r"
        (declare-const x (_ BitVec 3))
        (assert (= (bvand x #b001) #b001))
        (assert (bvuge x #b010))
        (check-sat)
        (get-value (x))
    ");
    assert_eq!(out.lines().collect::<Vec<_>>(), ["sat", "((x #b011))"], "{out}");
}

#[test]
fn contradictory_constant_domains_answer_unsat() {
    // The asserted bits and interval of x leave no value; terms over x must not be
    // evaluated on that empty domain (both scripts used to abort in a division).
    for script in [
        "(declare-const x (_ BitVec 4))
         (assert (= ((_ extract 1 0) x) #b00)) (assert (bvuge x #b1001)) (assert (bvule x #b1011))
         (assert (= (bvudiv #b1111 (bvudiv #b0110 (bvnot x))) #b0010)) (check-sat)",
        "(declare-const x (_ BitVec 8)) (declare-const y (_ BitVec 8))
         (assert (= (bvand x #x03) #x03)) (assert (bvuge x #xfc)) (assert (bvule x #xfe))
         (assert (bvult (bvudiv y (bvnot x)) #x01)) (check-sat)",
    ] {
        assert_eq!(run(script).trim(), "unsat", "{script}");
    }
}

#[test]
fn lemmas_found_at_the_refinement_limit_serve_later_checks() {
    let config = Config { max_refinements: 0, exhaustive_limit: 0, ..Config::default() };
    // x = y as two inequalities: an equality would be a definition substituted into f(x).
    let script = "(declare-fun f ((_ BitVec 2)) Bool) (declare-const x (_ BitVec 2)) (declare-const y (_ BitVec 2))
        (assert (f x)) (assert (not (f y))) (assert (bvule x y)) (assert (bvule y x)) (check-sat) (check-sat)";
    let (_, results) = run_script(script, config).expect("runs");
    assert!(
        matches!(results[..], [SolveResult::Unknown(sat_smt::Reason::RefinementLimit), SolveResult::Unsat(_)]),
        "{results:?}"
    );
}

#[test]
fn unsat_certificates_are_visible_to_callers() {
    let (_, results) =
        run_script("(declare-const x (_ BitVec 8)) (assert (= (bvmul x x) #x02)) (check-sat)", Config::default())
            .expect("runs");
    assert!(matches!(results[..], [SolveResult::Unsat(UnsatCert::Exhaustive { domain_size: 256 })]));
    let (_, results) = run_script(
        "(declare-const x (_ BitVec 64)) (assert (= (bvmul x #x0000000000000004) #x0000000000000007)) (check-sat)",
        Config::default(),
    )
    .expect("runs");
    assert!(matches!(results[..], [SolveResult::Unsat(UnsatCert::SmtUnsat)]));
}

#[test]
fn uninterpreted_functions_over_bv_ordinals_like_the_ir_exporter() {
    // The shape `ir-core::smt` emits for host reads indexed by an event ordinal.
    let out = run(r"
        (set-logic QF_UFBV)
        (declare-fun host_read_8 ((_ BitVec 2)) (_ BitVec 8))
        (declare-fun input_0 () (_ BitVec 8))
        (define-fun l_v0 () (_ BitVec 8) (host_read_8 (_ bv0 2)))
        (define-fun r_v0 () (_ BitVec 8) (host_read_8 (bvadd (_ bv1 2) (_ bv3 2))))
        (define-fun rot () (_ BitVec 8) (let ((rot (bvurem input_0 (_ bv8 8)))) (bvor (bvshl l_v0 rot) (bvlshr l_v0 (bvsub (_ bv8 8) rot)))))
        (assert (distinct l_v0 r_v0))
        (check-sat)
        (reset)
        (declare-fun g ((_ BitVec 4)) (_ BitVec 4))
        (declare-const a (_ BitVec 4))
        (assert (not (= (g a) (g (bvadd a #x0)))))
        (check-sat)
    ");
    assert_eq!(out.lines().collect::<Vec<_>>(), ["unsat", "unsat"], "{out}");
}
