//! Word-level preparation before blasting: definitions `x = t` substituted into the
//! other assertions (chains resolved, cycles kept as constraints) and bounded constants
//! narrowed to their significant bits. Answers must not change, and every model must
//! still satisfy the original assertions with the defined and bounded constants' values.

use sat_smt::{Config, SolveResult, Solver, Term};

/// The engine alone, so preparation decides what it sees.
fn solver() -> Solver {
    Solver::with_config(Config { exhaustive_limit: 0, eliminate_unconstrained: false, ..Config::default() })
}

fn value(s: &Solver, result: &SolveResult, t: Term) -> u64 {
    let SolveResult::Sat(model) = result else { panic!("expected sat, got {result:?}") };
    model.eval_bv(s, t).expect("model value").low_u64()
}

#[test]
fn chained_definitions_keep_every_constant_s_value() {
    let mut s = solver();
    let [x, y, z] = ["x", "y", "z"].map(|n| s.declare_bv(n, 8));
    let one = s.bv_u64(1, 8);
    let three = s.bv_u64(3, 8);
    // x = y + 1 is stated before y = z * 3: resolving x needs y's later definition.
    let y1 = s.bvadd(y, one);
    let x_def = s.eq(x, y1);
    let z3 = s.bvmul(z, three);
    let y_def = s.eq(y, z3);
    let ten = s.bv_u64(10, 8);
    let x_ten = s.eq(x, ten);
    for t in [x_def, y_def, x_ten] {
        s.assert(t);
    }
    let result = s.check_sat();
    let (xv, yv, zv) = (value(&s, &result, x), value(&s, &result, y), value(&s, &result, z));
    assert_eq!((xv, yv), (10, 9));
    assert_eq!(zv * 3 % 256, 9);
}

#[test]
fn cyclic_definitions_stay_constraints() {
    let mut s = solver();
    let [x, y] = ["x", "y"].map(|n| s.declare_bv(n, 8));
    let one = s.bv_u64(1, 8);
    // x = y + 1 and y = x + 1 force x = x + 2: one of them cannot be substituted.
    let y1 = s.bvadd(y, one);
    let x1 = s.bvadd(x, one);
    let a = s.eq(x, y1);
    let b = s.eq(y, x1);
    s.assert(a);
    s.assert(b);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
    // x = ~x mentions x itself.
    let mut s = solver();
    let x = s.declare_bv("x", 8);
    let nx = s.bvnot(x);
    let own = s.eq(x, nx);
    s.assert(own);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
}

#[test]
fn bounded_constants_keep_their_bound_and_values() {
    let mut s = solver();
    let a = s.declare_bv("a", 8);
    let bound = s.bv_u64(15, 8);
    let small = s.bvule(a, bound);
    s.assert(small);
    // 255 + 1 = 0 is excluded by the bound.
    s.push();
    let one = s.bv_u64(1, 8);
    let next = s.bvadd(a, one);
    let zero = s.bv_u64(0, 8);
    let wraps = s.eq(next, zero);
    s.assert(wraps);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
    s.pop(1);
    // a * a = 9 has 3, 253, 125 and 131 at 8 bits; only 3 is in the bound. The signed
    // quotient of a bounded dividend by -1 is its negation.
    let square = s.bvmul(a, a);
    let nine = s.bv_u64(9, 8);
    let is_nine = s.eq(square, nine);
    s.assert(is_nine);
    let minus_one = s.bv_u64(255, 8);
    let quotient = s.bvsdiv(a, minus_one);
    let result = s.check_sat();
    assert_eq!(value(&s, &result, a), 3);
    assert_eq!(value(&s, &result, quotient), 253);
}
