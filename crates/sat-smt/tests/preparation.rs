//! Word-level preparation before blasting: definitions `x = t` substituted into the
//! other assertions (chains resolved, cycles kept as constraints) and bounded constants
//! narrowed to their significant bits. Answers must not change, and every model must
//! still satisfy the original assertions with the defined and bounded constants' values.

use sat_smt::{BvVal, Config, SolveResult, Solver, Term};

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

/// Review regression: a definition's value was resolved against definitions whose own
/// values were not, so `u = f(x)` kept `f(y)` after `x = y, y = z`, and `u != f(z)` was
/// left to the search instead of folding.
#[test]
fn definitions_resolve_through_later_definitions() {
    let mut s = Solver::with_config(Config {
        exhaustive_limit: 0,
        eliminate_unconstrained: false,
        tick_limit: Some(0),
        ..Config::default()
    });
    let [x, y, z, u] = ["x", "y", "z", "u"].map(|n| s.declare_bv(n, 8));
    let f = s.declare_fun("f", &[sat_smt::Sort::BitVec(8)], sat_smt::Sort::BitVec(8));
    let (fx, fz) = (s.apply(f, &[x]), s.apply(f, &[z]));
    let xy = s.eq(x, y);
    let yz = s.eq(y, z);
    let ufx = s.eq(u, fx);
    let ufz = s.eq(u, fz);
    let differ = s.not(ufz);
    for t in [xy, yz, ufx, differ] {
        s.assert(t);
    }
    let result = s.check_sat();
    assert!(matches!(result, SolveResult::Unsat(_)), "{result:?}");
    // A three-definition cycle x = y + 1, y = z + 1, z = x + 1 forces x = x + 3.
    let mut s = solver();
    let [x, y, z] = ["x", "y", "z"].map(|n| s.declare_bv(n, 8));
    let one = s.bv_u64(1, 8);
    for (a, b) in [(x, y), (y, z), (z, x)] {
        let next = s.bvadd(b, one);
        let def = s.eq(a, next);
        s.assert(def);
    }
    assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
}

/// Review regression: comparing a one-bit `bvand`/`bvor` tree with a constant rewrote
/// shared operands once per path (exponential in the depth of this 90-node DAG).
#[test]
fn one_bit_trees_compare_in_linear_time() {
    let mut s = solver();
    let mut t = s.declare_bv("t0", 1);
    for i in 0..64 {
        let a = s.declare_bv(&format!("a{i}"), 1);
        let b = s.declare_bv(&format!("b{i}"), 1);
        let left = s.bvand(t, a);
        let right = s.bvand(t, b);
        t = s.bvor(left, right);
    }
    let one = s.bv_u64(1, 1);
    let set = s.eq(t, one);
    s.assert(set);
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));
}

/// Review regression: each definition rewrote every earlier definition's value, so 255
/// aliases after one long definition walked its body 255 times before any search.
/// Preparation (which decides this: the last alias differs from the first) must cost
/// about one walk of the body, measured against the time building it took.
#[test]
fn aliases_do_not_rewrite_unrelated_definitions() {
    let mut s = solver();
    let built = std::time::Instant::now();
    let x = s.declare_bv("x", 32);
    let mut body = s.declare_bv("c0", 32);
    for i in 1..200_000 {
        let p = s.declare_bool(&format!("p{i}"));
        let c = s.declare_bv(&format!("c{i}"), 32);
        body = s.ite(p, body, c);
    }
    let long = s.eq(x, body);
    s.assert(long);
    let first = s.declare_bv("alias0", 32);
    let mut previous = first;
    for i in 1..256 {
        let alias = s.declare_bv(&format!("alias{i}"), 32);
        let same = s.eq(alias, previous);
        s.assert(same);
        previous = alias;
    }
    let differ = s.eq(previous, first);
    let differ = s.not(differ);
    s.assert(differ);
    let built = built.elapsed();
    let started = std::time::Instant::now();
    assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
    let prepared = started.elapsed();
    assert!(prepared < built * 10, "preparation {prepared:?} vs building {built:?}");
}

/// Review regression: dependents were recorded once per dependency path, which grows
/// like the Fibonacci numbers along `x_i = f(x_{i+1}, x_{i+2})`.
#[test]
fn shared_dependencies_are_recorded_once() {
    let mut s = solver();
    let out = s.declare_bv("out", 8);
    let xs: Vec<Term> = (0..38).map(|i| s.declare_bv(&format!("x{i}"), 8)).collect();
    let f = s.declare_fun("f", &[sat_smt::Sort::BitVec(8), sat_smt::Sort::BitVec(8)], sat_smt::Sort::BitVec(8));
    let first = s.eq(out, xs[0]);
    s.assert(first);
    for i in 0..36 {
        let value = s.apply(f, &[xs[i + 1], xs[i + 2]]);
        let def = s.eq(xs[i], value);
        s.assert(def);
    }
    let started = std::time::Instant::now();
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));
    assert!(started.elapsed() < std::time::Duration::from_secs(1), "{:?}", started.elapsed());
}

/// Review regression: a value that lost a branch when an earlier definition folded it
/// stayed listed under the branch's constants, so their aliases rewrote it again.
#[test]
fn folded_branches_do_not_attract_rewrites() {
    let mut s = solver();
    let built = std::time::Instant::now();
    let [out, x, y] = ["out", "x", "y"].map(|n| s.declare_bv(n, 32));
    let mut long = s.declare_bv("l0", 32);
    for i in 1..200_000 {
        let p = s.declare_bool(&format!("p{i}"));
        let c = s.declare_bv(&format!("l{i}"), 32);
        long = s.ite(p, long, c);
    }
    let branch: Vec<Term> = (0..254).map(|i| s.declare_bv(&format!("a{i}"), 32)).collect();
    let mut other = branch[0];
    for &a in &branch[1..] {
        other = s.bvadd(other, a);
    }
    let (nx, ny) = (s.bvnot(x), s.bvnot(y));
    let same = s.eq(nx, ny);
    let value = s.ite(same, long, other);
    let def = s.eq(out, value);
    s.assert(def);
    let alias = s.eq(x, y);
    s.assert(alias);
    for (i, &a) in branch.iter().enumerate() {
        let fresh = s.declare_bv(&format!("b{i}"), 32);
        let same = s.eq(a, fresh);
        s.assert(same);
    }
    // Decided in preparation: out = long, then out differs from long.
    let differ = s.eq(out, long);
    let differ = s.not(differ);
    s.assert(differ);
    let built = built.elapsed();
    let started = std::time::Instant::now();
    assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
    let prepared = started.elapsed();
    assert!(prepared < built * 10, "preparation {prepared:?} vs building {built:?}");
}

/// Review regression: comparing a deep one-bit and/or tree with a constant (here after
/// a definition resolved to one) rewrote the tree recursively, one stack frame per level.
#[test]
fn deep_bit_trees_compare_with_constants_in_bounded_stack() {
    let run = std::thread::Builder::new().stack_size(256 << 10).spawn(|| {
        let mut s = solver();
        let [a, b, d] = ["a", "b", "d"].map(|n| s.declare_bv(n, 1));
        let mut tree = s.declare_bv("t0", 1);
        for i in 1..65_536 {
            let leaf = s.declare_bv(&format!("t{i}"), 1);
            tree = if i % 2 == 0 { s.bvand(tree, leaf) } else { s.bvor(tree, leaf) };
        }
        let same = s.eq(a, b);
        s.assert(same);
        let xor = s.bvxor(a, b);
        let def = s.eq(d, xor);
        s.assert(def);
        let differ = s.not(same);
        s.assert(differ);
        let other = s.eq(tree, d);
        let other = s.not(other);
        s.assert(other);
        matches!(s.check_sat(), SolveResult::Unsat(_))
    });
    assert!(run.expect("spawn").join().expect("joins"));
}

/// Review regression: comparing a long left-deep one-bit `bvand` chain with 1 built one
/// flattened conjunction per prefix, quadratic in the chain's length.
#[test]
fn long_one_bit_conjunctions_compare_with_constants_in_linear_space() {
    let mut s = solver();
    let first = s.declare_bv("t0", 1);
    let mut tree = first;
    for i in 1..100_000 {
        let leaf = s.declare_bv(&format!("t{i}"), 1);
        tree = s.bvand(tree, leaf);
    }
    let one = s.bv_u64(1, 1);
    let all = s.eq(tree, one);
    s.assert(all);
    let zero = s.bv_u64(0, 1);
    let first_clear = s.eq(first, zero);
    s.assert(first_clear);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
}

/// Review regression: masking a deep concatenation with a constant split the mask down
/// the whole concatenation, one stack frame per level.
#[test]
fn masks_split_deep_concatenations_in_bounded_stack() {
    let run = std::thread::Builder::new().stack_size(256 << 10).spawn(|| {
        let mut s = solver();
        let mut bits = s.declare_bv("c0", 1);
        for i in 1..16_384 {
            let bit = s.declare_bv(&format!("c{i}"), 1);
            bits = s.concat(bits, bit);
        }
        let pattern: String = "10".repeat(8_192);
        let mask = s.bv(BvVal::from_binary(&pattern).expect("binary digits"));
        let masked = s.bvand(bits, mask);
        let low = s.extract(masked, 0, 0);
        let one = s.bv_u64(1, 1);
        let set = s.eq(low, one);
        s.assert(set);
        matches!(s.check_sat(), SolveResult::Unsat(_))
    });
    assert!(run.expect("spawn").join().expect("joins"));
}

/// Review regression: assertion splitting expanded a shared nested conjunction once per
/// path to it, so a DAG of retained conjunctions took exponentially many visits.
#[test]
fn shared_nested_conjunctions_split_once() {
    let mut s = solver();
    let common: Vec<Term> = (0..65).map(|i| s.declare_bool(&format!("f{i}"))).collect();
    let level = |s: &mut Solver, extra: &[Term]| {
        let mut items = common.clone();
        items.extend_from_slice(extra);
        s.and(&items)
    };
    let (g0, g1) = (s.declare_bool("g0"), s.declare_bool("g1"));
    let mut previous = level(&mut s, &[g0]);
    let mut current = level(&mut s, &[g1]);
    for _ in 2..=50 {
        let next = level(&mut s, &[current, previous]);
        (previous, current) = (current, next);
    }
    s.assert(current);
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));
}

/// Repeating operands of a retained (long) conjunction builds that conjunction again, as
/// full flattening did.
#[test]
fn operands_of_a_retained_conjunction_are_absorbed() {
    let mut s = solver();
    let atoms: Vec<Term> = (0..65).map(|i| s.declare_bool(&format!("f{i}"))).collect();
    let all = s.and(&atoms);
    let mut again = atoms.clone();
    again.push(all);
    assert_eq!(s.and(&again), all);
    let extra = s.declare_bool("g");
    again.push(extra);
    let more = s.and(&again);
    assert_eq!(s.args(more).len(), 2, "the retained run and the new operand");
}

/// Review regression: roots rewritten by definitions were split one at a time, so
/// rewritten roots sharing a long conjunction each copied all of its operands.
#[test]
fn rewritten_roots_sharing_a_conjunction_split_once() {
    let mut s = solver();
    let (x, y) = (s.declare_bv("x", 8), s.declare_bv("y", 8));
    let one = s.bv_u64(1, 8);
    let next = s.bvadd(y, one);
    let defined = s.eq(x, next);
    s.assert(defined);
    let atoms: Vec<Term> = (0..40_000).map(|i| s.declare_bool(&format!("a{i}"))).collect();
    let shared = s.and(&atoms);
    let other = s.declare_bool("r");
    for i in 0..40_000 {
        let q = s.declare_bool(&format!("q{i}"));
        let branch = s.and2(shared, q);
        let root = s.ite(defined, branch, other);
        s.assert(root);
    }
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));
}

/// Review regression: compiling roots for word-level evaluation walked each root's
/// whole graph, so roots sharing a long chain cost quadratic time.
#[test]
fn word_programs_compile_shared_graphs_once() {
    let mut s = solver();
    let started = std::time::Instant::now();
    let common: Vec<Term> = (0..65).map(|i| s.declare_bool(&format!("f{i}"))).collect();
    let mut chain = s.and(&common);
    let mut roots = Vec::new();
    for i in 0..30_000 {
        let fresh = s.declare_bool(&format!("a{i}"));
        let mut items = common.clone();
        items.extend([chain, fresh]);
        chain = s.and(&items);
    }
    for i in 0..30_000 {
        let q = s.declare_bool(&format!("q{i}"));
        roots.push(s.or2(chain, q));
    }
    let built = started.elapsed();
    let started = std::time::Instant::now();
    assert!(sat_smt::Program::compile(&s, &roots).is_some());
    let compiled = started.elapsed();
    assert!(compiled < built * 20, "compiling {compiled:?} vs building {built:?}");
}

/// Review regression: each eliminated constant's recovery evaluated its operand afresh,
/// so constants compared with one shared (substituted) definition cost quadratic time.
#[test]
fn recoveries_share_operand_evaluation() {
    let run = |others: usize| {
        let mut s = Solver::with_config(Config { exhaustive_limit: 0, ..Config::default() });
        let mut chain = s.declare_bv("d0", 8);
        for i in 1..20_000 {
            let c = s.declare_bool(&format!("c{i}"));
            let d = s.declare_bv(&format!("d{i}"), 8);
            chain = s.ite(c, chain, d);
        }
        let x = s.declare_bv("x", 8);
        let defined = s.eq(x, chain);
        s.assert(defined);
        for i in 0..others {
            let a = s.declare_bv(&format!("a{i}"), 8);
            let same = s.eq(a, x);
            let differ = s.not(same);
            s.assert(differ);
        }
        let started = std::time::Instant::now();
        assert!(matches!(s.check_sat(), SolveResult::Sat(_)));
        started.elapsed()
    };
    let (one, many) = (run(1), run(20_000));
    assert!(many < one * 10, "{many:?} with 20,000 recovered constants vs {one:?} with one");
}
