//! Resource limits and the algebraic division/product rewrites: the term-store limit
//! stops rewrite cascades and turns checks into `Unknown`, carry-free offsets
//! distribute over products, and Euclidean uniqueness lemmas connect
//! quotient/remainder identities to division terms.

use sat_smt::{BvVal, Config, Kind, Reason, SolveResult, Solver, Term};

/// A chain `t[i+1] = t[i] * y + (2i + 1)` of 64-bit terms over `x` and `y`.
fn chain(s: &mut Solver, levels: u64) -> Vec<Term> {
    let x = s.declare_bv("x", 64);
    let y = s.declare_bv("y", 64);
    let mut out = vec![x];
    for i in 0..levels {
        let product = s.bvmul(out[out.len() - 1], y);
        let k = s.bv_u64(2 * i + 1, 64);
        out.push(s.bvadd(product, k));
    }
    out
}

/// Terms added by each slice of the chain's terms at decreasing widths: a slice of a
/// sum or product rebuilds its operands' slices, down to the rewrite depth bound.
fn slice_growth(s: &mut Solver, chain: &[Term], slices: usize) -> Vec<usize> {
    let mut growth = Vec::new();
    for hi in (0..63).rev() {
        for &t in chain.iter().rev() {
            if growth.len() == slices {
                return growth;
            }
            let before = s.terms().len();
            s.extract(t, hi, 0);
            growth.push(s.terms().len() - before);
        }
    }
    growth
}

#[test]
fn rewrite_cascades_stop_at_the_term_limit_and_checks_return_unknown() {
    const LIMIT: usize = 3_000;
    const SLICES: usize = 2_000;
    let mut unlimited = Solver::with_config(Config { term_limit: u64::MAX, ..Config::default() });
    let mut limited = Solver::with_config(Config { term_limit: LIMIT as u64, ..Config::default() });
    let chains = [chain(&mut unlimited, 200), chain(&mut limited, 200)];
    let start = limited.terms().len();
    let free = slice_growth(&mut unlimited, &chains[0], SLICES);
    let bounded = slice_growth(&mut limited, &chains[1], SLICES);
    // Unbounded, slices keep rebuilding long operand chains.
    assert!(free.iter().sum::<usize>() > 20 * SLICES, "{}", free.iter().sum::<usize>());
    // Past the limit each construction adds at most its own node.
    let mut size = start;
    let crossed = bounded.iter().position(|&n| {
        size += n;
        size > LIMIT
    });
    let crossed = crossed.expect("the limit is reached");
    assert!(bounded[crossed + 1..].iter().all(|&n| n <= 1));
    assert!(limited.terms().len() <= LIMIT + SLICES);
    let slice = limited.extract(chains[1][200], 31, 0);
    let target = limited.bv_u64(7, 32);
    let goal = limited.eq(slice, target);
    limited.assert(goal);
    assert!(matches!(limited.check_sat(), SolveResult::Unknown(Reason::TermLimit)));
    // A store under its limit answers; a raised limit applies to the next check.
    limited.set_term_limit(None);
    assert!(!matches!(limited.check_sat(), SolveResult::Unknown(Reason::TermLimit)));
}

#[test]
fn runtime_limits_change_rewrites_and_proof_capture_before_the_next_check() {
    use sat_smt::proof::{OriginOp, ProofProfile};

    let mut s = Solver::new();
    let hi = s.declare_bv("hi", 8);
    let lo = s.declare_bv("lo", 8);
    let word = s.concat(hi, lo);
    s.set_term_limit(Some(0));
    assert!(s.over_limit());
    let raw = s.extract(word, 7, 0);
    let query = s.proof_query(&[], &[raw], ProofProfile::default()).unwrap();
    let output = &query.expressions()[query.requested_outputs()[0].index()];
    assert!(matches!(output.op, OriginOp::Builtin(Kind::Extract { .. })));

    let old = s.update_config(|config| std::mem::replace(&mut config.term_limit, 100));
    assert_eq!(old, 0);
    assert!(!s.over_limit());
    assert_eq!(s.extract(word, 7, 0), lo);
    s.update_config(|config| config.term_limit = 0);
    let raw = s.extract(word, 15, 8);
    assert!(matches!(s.kind(raw), Kind::Extract { .. }));
    s.set_term_limit(None);
    assert_eq!(s.config().term_limit, u64::MAX);
    assert_eq!(s.extract(word, 15, 8), hi);
    assert_eq!(s.stats().checks, 0);
}

#[test]
fn runtime_limits_apply_when_config_update_unwinds() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let mut s = Solver::new();
    s.declare_bool("x");
    let result = catch_unwind(AssertUnwindSafe(|| {
        s.update_config(|config| {
            config.term_limit = 0;
            panic!("interrupted update");
        });
    }));
    assert!(result.is_err());
    assert_eq!(s.config().term_limit, 0);
    assert!(s.over_limit());
}

#[test]
fn no_answer_stands_past_the_term_limit() {
    // Over the limit before the check: even a rewriter contradiction is no answer,
    // in the incremental engine or as a certified CNF.
    let mut s = Solver::with_config(Config { term_limit: 1, ..Config::default() });
    s.declare_bool("unused");
    let f = s.bool_val(false);
    s.assert(f);
    assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::TermLimit)));
    assert!(matches!(s.certified_cnf(1 << 16), Err(Reason::TermLimit)));
    // Past the limit, reads of an ite array chain, one-bit equalities over and trees
    // and equalities over chains of constant offsets and complements keep their plain
    // form.
    let mut s = Solver::with_config(Config { term_limit: 400, ..Config::default() });
    let mut array = s.declare_array("base", 8, 8);
    let mut bits = s.declare_bv("b0", 1);
    let mut peel = s.declare_bv("p", 32);
    for i in 0..100 {
        let guard = s.declare_bool(&format!("g{i}"));
        let other = s.declare_array(&format!("a{i}"), 8, 8);
        array = s.ite(guard, other, array);
        let bit = s.declare_bv(&format!("b{}", i + 1), 1);
        bits = s.bvand(bits, bit);
        let step = s.bv_u64(1 + i % 2, 32);
        let sum = s.bvadd(peel, step);
        peel = s.bvnot(sum);
    }
    assert!(s.terms().over_limit());
    let before = s.terms().len();
    let index = s.declare_bv("i", 8);
    s.select(array, index);
    let one = s.bv_u64(1, 1);
    s.eq(bits, one);
    let zero = s.bv_u64(0, 32);
    s.eq(peel, zero);
    assert!(s.terms().len() - before <= 6, "{} terms", s.terms().len() - before);
}

/// Eager saturation for a certified CNF stops at the term limit: pairwise read
/// congruence over many symbolic indices would otherwise build lemmas far past it.
#[test]
fn certified_saturation_stops_at_the_term_limit() {
    const LIMIT: usize = 5_000;
    let mut s = Solver::with_config(Config { term_limit: LIMIT as u64, ..Config::default() });
    let array = s.declare_array("a", 16, 8);
    let zero = s.bv_u64(0, 8);
    for i in 0..300 {
        let index = s.declare_bv(&format!("i{i}"), 16);
        let read = s.select(array, index);
        let is_zero = s.eq(read, zero);
        s.assert(is_zero);
    }
    assert!(s.terms().len() < LIMIT, "the setup stays under the limit");
    assert!(matches!(s.certified_cnf(1 << 16), Err(Reason::TermLimit)));
    assert!(s.terms().len() <= LIMIT + 16, "{} terms", s.terms().len());
}

#[test]
fn carry_free_offsets_distribute_over_products() {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 32);
    let y = s.declare_bv("y", 32);
    let distributed = |s: &mut Solver, base: Term, c: Term| {
        let product = s.bvmul(base, y);
        let scaled = s.bvmul(y, c);
        s.bvadd(product, scaled)
    };
    // `(x & ~15) | 5`: the constant's bits are known zero in the masked value.
    let (mask, sixteen, five) = (s.bv_u64(0xffff_fff0, 32), s.bv_u64(16, 32), s.bv_u64(5, 32));
    let masked = s.bvand(x, mask);
    let disjoint = s.bvor(masked, five);
    assert_eq!(s.kind(disjoint), Kind::BvOr);
    let product = s.bvmul(disjoint, y);
    assert_eq!(product, distributed(&mut s, masked, five));
    // `(x << 4) | 5` is `x[27:0] ++ 5`: the shifted product keeps its own low zeros.
    let four = s.bv_u64(4, 32);
    let shifted = s.bvshl(x, four);
    let low = s.bvor(shifted, five);
    let product = s.bvmul(low, y);
    assert_eq!(product, distributed(&mut s, shifted, five));
    // A zero-extended sum distributes only when it cannot carry out.
    let byte = s.extract(x, 7, 0);
    let short = s.zext(byte, 8);
    let seven = s.bv_u64(7, 16);
    let sum = s.bvadd(short, seven);
    let wide = s.zext(sum, 16);
    let product = s.bvmul(wide, y);
    let (base, c) = (s.zext(short, 16), s.zext(seven, 16));
    assert_eq!(product, distributed(&mut s, base, c));
    let half = s.extract(x, 15, 0);
    let carry = s.bvadd(half, seven);
    let wide = s.zext(carry, 16);
    let product = s.bvmul(wide, y);
    assert_eq!(s.kind(product), Kind::BvMul);
    // A bit `x << 4` may set is not an offset.
    let overlap = s.bvor(shifted, sixteen);
    let product = s.bvmul(overlap, y);
    assert_ne!(product, distributed(&mut s, shifted, sixteen));
}

/// `ext(q) * ext(d) + ext(r) = ext(n)` over 4-bit operands widened to 8 bits.
fn identity(s: &mut Solver, [n, d, q, r]: [Term; 4], signed: bool) -> Term {
    let ext = |s: &mut Solver, t: Term| if signed { s.sext(t, 4) } else { s.zext(t, 4) };
    let (wq, wd, wr, wn) = (ext(s, q), ext(s, d), ext(s, r), ext(s, n));
    let product = s.bvmul(wq, wd);
    let sum = s.bvadd(product, wr);
    s.eq(sum, wn)
}

/// The same over values, in 8-bit arithmetic.
fn holds(n: &BvVal, d: &BvVal, q: &BvVal, r: &BvVal, signed: bool) -> bool {
    let ext = |v: &BvVal| if signed { v.sign_extend(4) } else { v.zero_extend(4) };
    ext(q).mul(&ext(d)).add(&ext(r)) == ext(n)
}

fn magnitude(v: &BvVal) -> BvVal {
    if v.msb() { v.neg() } else { v.clone() }
}

#[test]
fn euclidean_uniqueness_matches_exhaustive_truth_at_four_bits() {
    for signed in [false, true] {
        // Premises: 0 = none, 1 = nonzero divisor, 2 = and a bounded remainder,
        // 3 = and (signed) a remainder with the dividend's sign. Only the complete
        // premise makes the pair unique.
        for premise in 0..4 {
            if !signed && premise == 3 {
                continue;
            }
            let mut expected = false;
            for v in 0..1u64 << 16 {
                let [n, d, q, r] = [0, 4, 8, 12].map(|shift| BvVal::from_u64((v >> shift) & 15, 4));
                let nonzero = !d.is_zero();
                let bounded = if signed { magnitude(&r).ult(&magnitude(&d)) } else { r.ult(&d) };
                let sign = r.is_zero() || r.msb() == n.msb();
                let premised = [true, nonzero, nonzero && bounded, nonzero && bounded && sign][premise];
                let (quotient, remainder) = if signed { (n.sdiv(&d), n.srem(&d)) } else { (n.udiv(&d), n.urem(&d)) };
                if holds(&n, &d, &q, &r, signed) && premised && (q != quotient || r != remainder) {
                    expected = true;
                    break;
                }
            }
            let mut s = Solver::with_config(Config { exhaustive_limit: 0, ..Config::default() });
            let vars = ["n", "d", "q", "r"].map(|name| s.declare_bv(name, 4));
            let [n, d, q, r] = vars;
            let id = identity(&mut s, vars, signed);
            s.assert(id);
            let zero = s.bv_zero(4);
            let is_zero = s.eq(d, zero);
            let nonzero = s.not(is_zero);
            let negative = |s: &mut Solver, t: Term| {
                let zero = s.bv_zero(4);
                s.bvslt(t, zero)
            };
            let magnitude_of = |s: &mut Solver, t: Term| {
                let neg = negative(s, t);
                let negated = s.bvneg(t);
                s.ite(neg, negated, t)
            };
            let bounded = if signed {
                let (mr, md) = (magnitude_of(&mut s, r), magnitude_of(&mut s, d));
                s.bvult(mr, md)
            } else {
                s.bvult(r, d)
            };
            let r_zero = s.eq(r, zero);
            let (rn, nn) = (negative(&mut s, r), negative(&mut s, n));
            let same = s.eq(rn, nn);
            let sign = s.or2(r_zero, same);
            for (i, condition) in [nonzero, bounded, sign].into_iter().enumerate() {
                if i < premise {
                    s.assert(condition);
                }
            }
            let (quotient, remainder) =
                if signed { (s.bvsdiv(n, d), s.bvsrem(n, d)) } else { (s.bvudiv(n, d), s.bvurem(n, d)) };
            let (eq_q, eq_r) = (s.eq(quotient, q), s.eq(remainder, r));
            let both = s.and2(eq_q, eq_r);
            let differs = s.not(both);
            s.assert(differs);
            let result = s.check_sat();
            let case = format!("signed {signed}, premise {premise}");
            match (expected, &result) {
                (true, SolveResult::Sat(_)) | (false, SolveResult::Unsat(_)) => {}
                _ => panic!("{case}: expected sat = {expected}, got {result:?}"),
            }
            assert!(s.stats().euclid_lemmas >= 1, "{case}: no lemma");
        }
    }
}

#[test]
fn a_wide_identity_decides_its_division_terms_without_a_divider() {
    for signed in [false, true] {
        let mut s = Solver::with_config(Config { tick_limit: Some(2_000_000), ..Config::default() });
        let vars = ["n", "d", "q", "r"].map(|name| s.declare_bv(name, 32));
        let [n, d, q, r] = vars;
        let ext = |s: &mut Solver, t: Term| if signed { s.sext(t, 32) } else { s.zext(t, 32) };
        let (wq, wd, wr, wn) = (ext(&mut s, q), ext(&mut s, d), ext(&mut s, r), ext(&mut s, n));
        let product = s.bvmul(wq, wd);
        let sum = s.bvadd(product, wr);
        let id = s.eq(sum, wn);
        s.assert(id);
        let zero = s.bv_zero(32);
        let is_zero = s.eq(d, zero);
        let nonzero = s.not(is_zero);
        s.assert(nonzero);
        if signed {
            // 0 <= r < d keeps the remainder's sign with a non-negative dividend.
            let (r_neg, n_neg, d_neg) = (s.bvslt(r, zero), s.bvslt(n, zero), s.bvslt(d, zero));
            for negative in [r_neg, n_neg, d_neg] {
                let positive = s.not(negative);
                s.assert(positive);
            }
        }
        let below = s.bvult(r, d);
        s.assert(below);
        let quotient = if signed { s.bvsdiv(n, d) } else { s.bvudiv(n, d) };
        let same = s.eq(quotient, q);
        let differs = s.not(same);
        s.assert(differs);
        let result = s.check_sat();
        assert!(matches!(result, SolveResult::Unsat(_)), "signed {signed}: {result:?}");
        assert!(s.stats().euclid_lemmas >= 1);
        assert_eq!(s.stats().div_refinements, 0, "signed {signed}: no divider is encoded");
    }
}
