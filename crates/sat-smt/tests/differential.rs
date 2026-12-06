//! Differential and soundness tests of the word-level solver.
//!
//! Expressions are generated together with an independent evaluator written here over
//! `u128` with the SMT-LIB2 rules spelled out (division by zero, `INT_MIN / -1`,
//! shifts at or above the width). Each check compares that evaluator with constant
//! folding, with the bit-blaster (exhaustive evaluation off) and with the exhaustive
//! word evaluator; search problems over tiny widths are compared with brute force,
//! including arrays, extensionality, uninterpreted functions and ROM tables.

use sat_smt::{BvVal, Config, Endian, RomTable, SolveResult, Solver, Term, UnsatCert};
use sat_testkit::Rng;

// ---------------------------------------------------------------------------
// Independent reference semantics

fn mask(w: u32) -> u128 {
    if w >= 128 { u128::MAX } else { (1u128 << w) - 1 }
}

fn sext(x: u128, w: u32) -> i128 {
    let s = 128 - w;
    ((x << s) as i128) >> s
}

fn neg(x: u128, w: u32) -> u128 {
    x.wrapping_neg() & mask(w)
}

fn abs(x: u128, w: u32) -> u128 {
    if sext(x, w) < 0 { neg(x, w) } else { x }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bin {
    And,
    Or,
    Xor,
    Add,
    Sub,
    Mul,
    Udiv,
    Urem,
    Sdiv,
    Srem,
    Smod,
    Shl,
    Lshr,
    Ashr,
    Rol,
    Ror,
}

const BINS: [Bin; 16] = [
    Bin::And,
    Bin::Or,
    Bin::Xor,
    Bin::Add,
    Bin::Sub,
    Bin::Mul,
    Bin::Udiv,
    Bin::Urem,
    Bin::Sdiv,
    Bin::Srem,
    Bin::Smod,
    Bin::Shl,
    Bin::Lshr,
    Bin::Ashr,
    Bin::Rol,
    Bin::Ror,
];

fn bin(op: Bin, a: u128, b: u128, w: u32) -> u128 {
    let m = mask(w);
    let r = match op {
        Bin::And => a & b,
        Bin::Or => a | b,
        Bin::Xor => a ^ b,
        Bin::Add => a.wrapping_add(b),
        Bin::Sub => a.wrapping_sub(b),
        Bin::Mul => a.wrapping_mul(b),
        // SMT-LIB2: x / 0 = ~0 and x % 0 = x.
        Bin::Udiv => a.checked_div(b).unwrap_or(m),
        Bin::Urem => a.checked_rem(b).unwrap_or(a),
        Bin::Sdiv => {
            let q = bin(Bin::Udiv, abs(a, w), abs(b, w), w);
            if (sext(a, w) < 0) != (sext(b, w) < 0) { neg(q, w) } else { q }
        }
        Bin::Srem => {
            let r = bin(Bin::Urem, abs(a, w), abs(b, w), w);
            if sext(a, w) < 0 { neg(r, w) } else { r }
        }
        Bin::Smod => {
            let u = bin(Bin::Urem, abs(a, w), abs(b, w), w);
            if u == 0 {
                0
            } else {
                match (sext(a, w) < 0, sext(b, w) < 0) {
                    (false, false) => u,
                    (true, false) => neg(u, w).wrapping_add(b),
                    (false, true) => u.wrapping_add(b),
                    (true, true) => neg(u, w),
                }
            }
        }
        Bin::Shl => {
            if b >= u128::from(w) {
                0
            } else {
                a << b
            }
        }
        Bin::Lshr => {
            if b >= u128::from(w) {
                0
            } else {
                a >> b
            }
        }
        Bin::Ashr => {
            let k = b.min(u128::from(w) - 1) as u32;
            (sext(a, w) >> k) as u128
        }
        Bin::Rol | Bin::Ror => {
            let k = (b % u128::from(w)) as u32;
            let k = if op == Bin::Ror { (w - k) % w } else { k };
            if k == 0 { a } else { (a << k) | (a >> (w - k)) }
        }
    };
    r & m
}

#[derive(Clone, Debug)]
enum E {
    Var(usize),
    Const(u128, u32),
    Not(Box<E>),
    Neg(Box<E>),
    Bin(Bin, Box<E>, Box<E>),
    Ite(Box<B>, Box<E>, Box<E>),
    Extract(u32, u32, Box<E>),
    Concat(Box<E>, Box<E>),
    Zext(u32, Box<E>),
    Sext(u32, Box<E>),
    RotC(bool, u32, Box<E>),
}

#[derive(Clone, Debug)]
enum B {
    Var(usize),
    Not(Box<B>),
    And(Box<B>, Box<B>),
    Or(Box<B>, Box<B>),
    Xor(Box<B>, Box<B>),
    Eq(E, E),
    Ult(E, E),
    Ule(E, E),
    Slt(E, E),
    Sle(E, E),
}

struct Env<'a> {
    bv: &'a [u128],
    widths: &'a [u32],
    bools: &'a [bool],
}

fn width(e: &E, widths: &[u32]) -> u32 {
    match e {
        E::Var(i) => widths[*i],
        E::Const(_, w) => *w,
        E::Not(x) | E::Neg(x) | E::RotC(_, _, x) => width(x, widths),
        E::Bin(_, x, _) | E::Ite(_, x, _) => width(x, widths),
        E::Extract(hi, lo, _) => hi - lo + 1,
        E::Concat(x, y) => width(x, widths) + width(y, widths),
        E::Zext(k, x) | E::Sext(k, x) => k + width(x, widths),
    }
}

fn eval(e: &E, env: &Env) -> u128 {
    let w = width(e, env.widths);
    match e {
        E::Var(i) => env.bv[*i],
        E::Const(v, _) => *v,
        E::Not(x) => !eval(x, env) & mask(w),
        E::Neg(x) => neg(eval(x, env), w),
        E::Bin(op, x, y) => bin(*op, eval(x, env), eval(y, env), w),
        E::Ite(c, x, y) => {
            if beval(c, env) {
                eval(x, env)
            } else {
                eval(y, env)
            }
        }
        E::Extract(hi, lo, x) => (eval(x, env) >> lo) & mask(hi - lo + 1),
        E::Concat(x, y) => (eval(x, env) << width(y, env.widths)) | eval(y, env),
        E::Zext(_, x) => eval(x, env),
        E::Sext(_, x) => (sext(eval(x, env), width(x, env.widths)) as u128) & mask(w),
        E::RotC(left, k, x) => bin(if *left { Bin::Rol } else { Bin::Ror }, eval(x, env), u128::from(*k), w),
    }
}

fn beval(b: &B, env: &Env) -> bool {
    match b {
        B::Var(i) => env.bools[*i],
        B::Not(x) => !beval(x, env),
        B::And(x, y) => beval(x, env) && beval(y, env),
        B::Or(x, y) => beval(x, env) || beval(y, env),
        B::Xor(x, y) => beval(x, env) != beval(y, env),
        B::Eq(x, y) => eval(x, env) == eval(y, env),
        B::Ult(x, y) => eval(x, env) < eval(y, env),
        B::Ule(x, y) => eval(x, env) <= eval(y, env),
        B::Slt(x, y) => {
            let w = width(x, env.widths);
            sext(eval(x, env), w) < sext(eval(y, env), w)
        }
        B::Sle(x, y) => {
            let w = width(x, env.widths);
            sext(eval(x, env), w) <= sext(eval(y, env), w)
        }
    }
}

// ---------------------------------------------------------------------------
// Generation

struct Gen<'a> {
    rng: &'a mut Rng,
    widths: Vec<u32>,
    bools: usize,
}

impl Gen<'_> {
    fn corner(&mut self, w: u32) -> u128 {
        let m = mask(w);
        match self.rng.below(8) {
            0 => 0,
            1 => 1,
            2 => m,
            3 => 1u128 << (w - 1),
            4 => m >> 1,
            5 => u128::from(w),
            _ => (u128::from(self.rng.next_u64()) | (u128::from(self.rng.next_u64()) << 64)) & m,
        }
    }

    fn leaf(&mut self, w: u32) -> E {
        let candidates: Vec<usize> = (0..self.widths.len()).filter(|&i| self.widths[i] == w).collect();
        if !candidates.is_empty() && self.rng.below(3) != 0 {
            return E::Var(candidates[self.rng.below(candidates.len() as u64) as usize]);
        }
        if self.rng.below(2) == 0 {
            // A slice or extension of some variable.
            let i = self.rng.below(self.widths.len() as u64) as usize;
            let vw = self.widths[i];
            if vw >= w {
                let lo = self.rng.below(u64::from(vw - w + 1)) as u32;
                return E::Extract(lo + w - 1, lo, Box::new(E::Var(i)));
            }
            return if self.rng.bool() {
                E::Zext(w - vw, Box::new(E::Var(i)))
            } else {
                E::Sext(w - vw, Box::new(E::Var(i)))
            };
        }
        E::Const(self.corner(w), w)
    }

    fn expr(&mut self, w: u32, depth: u32) -> E {
        if depth == 0 || self.rng.below(5) == 0 {
            return self.leaf(w);
        }
        match self.rng.below(12) {
            0 => E::Not(Box::new(self.expr(w, depth - 1))),
            1 => E::Neg(Box::new(self.expr(w, depth - 1))),
            2..=6 => {
                let op = BINS[self.rng.below(BINS.len() as u64) as usize];
                E::Bin(op, Box::new(self.expr(w, depth - 1)), Box::new(self.expr(w, depth - 1)))
            }
            7 => E::Ite(
                Box::new(self.bool(depth - 1)),
                Box::new(self.expr(w, depth - 1)),
                Box::new(self.expr(w, depth - 1)),
            ),
            8 if w > 1 => {
                let lw = 1 + self.rng.below(u64::from(w - 1)) as u32;
                E::Concat(Box::new(self.expr(w - lw, depth - 1)), Box::new(self.expr(lw, depth - 1)))
            }
            9 if w < 120 => {
                let extra = 1 + self.rng.below(8) as u32;
                let lo = self.rng.below(u64::from(extra) + 1) as u32;
                E::Extract(lo + w - 1, lo, Box::new(self.expr(w + extra, depth - 1)))
            }
            10 if w > 1 => {
                let k = 1 + self.rng.below(u64::from(w - 1)) as u32;
                let inner = Box::new(self.expr(w - k, depth - 1));
                if self.rng.bool() { E::Zext(k, inner) } else { E::Sext(k, inner) }
            }
            11 => E::RotC(self.rng.bool(), self.rng.below(u64::from(2 * w)) as u32, Box::new(self.expr(w, depth - 1))),
            _ => self.leaf(w),
        }
    }

    fn bool(&mut self, depth: u32) -> B {
        if depth == 0 || self.rng.below(4) == 0 {
            if self.bools > 0 && self.rng.below(3) == 0 {
                return B::Var(self.rng.below(self.bools as u64) as usize);
            }
            let w = self.widths[self.rng.below(self.widths.len() as u64) as usize];
            let (x, y) = (self.expr(w, depth.min(2)), self.expr(w, depth.min(2)));
            return match self.rng.below(5) {
                0 => B::Eq(x, y),
                1 => B::Ult(x, y),
                2 => B::Ule(x, y),
                3 => B::Slt(x, y),
                _ => B::Sle(x, y),
            };
        }
        match self.rng.below(4) {
            0 => B::Not(Box::new(self.bool(depth - 1))),
            1 => B::And(Box::new(self.bool(depth - 1)), Box::new(self.bool(depth - 1))),
            2 => B::Or(Box::new(self.bool(depth - 1)), Box::new(self.bool(depth - 1))),
            _ => B::Xor(Box::new(self.bool(depth - 1)), Box::new(self.bool(depth - 1))),
        }
    }
}

// ---------------------------------------------------------------------------
// Translation into sat-smt terms

fn big(v: u128, w: u32) -> BvVal {
    BvVal::from_u128(v, w)
}

fn term(s: &mut Solver, e: &E, vars: &[Term], bools: &[Term]) -> Term {
    match e {
        E::Var(i) => vars[*i],
        E::Const(v, w) => s.bv(big(*v, *w)),
        E::Not(x) => {
            let x = term(s, x, vars, bools);
            s.bvnot(x)
        }
        E::Neg(x) => {
            let x = term(s, x, vars, bools);
            s.bvneg(x)
        }
        E::Bin(op, x, y) => {
            let (x, y) = (term(s, x, vars, bools), term(s, y, vars, bools));
            match op {
                Bin::And => s.bvand(x, y),
                Bin::Or => s.bvor(x, y),
                Bin::Xor => s.bvxor(x, y),
                Bin::Add => s.bvadd(x, y),
                Bin::Sub => s.bvsub(x, y),
                Bin::Mul => s.bvmul(x, y),
                Bin::Udiv => s.bvudiv(x, y),
                Bin::Urem => s.bvurem(x, y),
                Bin::Sdiv => s.bvsdiv(x, y),
                Bin::Srem => s.bvsrem(x, y),
                Bin::Smod => s.bvsmod(x, y),
                Bin::Shl => s.bvshl(x, y),
                Bin::Lshr => s.bvlshr(x, y),
                Bin::Ashr => s.bvashr(x, y),
                Bin::Rol => s.bvrol(x, y),
                Bin::Ror => s.bvror(x, y),
            }
        }
        E::Ite(c, x, y) => {
            let c = bterm(s, c, vars, bools);
            let (x, y) = (term(s, x, vars, bools), term(s, y, vars, bools));
            s.ite(c, x, y)
        }
        E::Extract(hi, lo, x) => {
            let x = term(s, x, vars, bools);
            s.extract(x, *hi, *lo)
        }
        E::Concat(x, y) => {
            let (x, y) = (term(s, x, vars, bools), term(s, y, vars, bools));
            s.concat(x, y)
        }
        E::Zext(k, x) => {
            let x = term(s, x, vars, bools);
            s.zext(x, *k)
        }
        E::Sext(k, x) => {
            let x = term(s, x, vars, bools);
            s.sext(x, *k)
        }
        E::RotC(left, k, x) => {
            let x = term(s, x, vars, bools);
            if *left { s.rotate_left(x, *k) } else { s.rotate_right(x, *k) }
        }
    }
}

fn bterm(s: &mut Solver, b: &B, vars: &[Term], bools: &[Term]) -> Term {
    match b {
        B::Var(i) => bools.get(*i).copied().unwrap_or_else(|| s.tt()),
        B::Not(x) => {
            let x = bterm(s, x, vars, bools);
            s.not(x)
        }
        B::And(x, y) | B::Or(x, y) | B::Xor(x, y) => {
            let (p, q) = (bterm(s, x, vars, bools), bterm(s, y, vars, bools));
            match b {
                B::And(..) => s.and2(p, q),
                B::Or(..) => s.or2(p, q),
                _ => s.xor(p, q),
            }
        }
        B::Eq(x, y) | B::Ult(x, y) | B::Ule(x, y) | B::Slt(x, y) | B::Sle(x, y) => {
            let (p, q) = (term(s, x, vars, bools), term(s, y, vars, bools));
            match b {
                B::Eq(..) => s.eq(p, q),
                B::Ult(..) => s.bvult(p, q),
                B::Ule(..) => s.bvule(p, q),
                B::Slt(..) => s.bvslt(p, q),
                _ => s.bvsle(p, q),
            }
        }
    }
}

fn blasting() -> Config {
    Config { exhaustive_limit: 0, prop_steps: 0, eliminate_unconstrained: false, ..Config::default() }
}

/// Blasting with every division and product lazy: refinement, division facts and
/// congruence lemmas at every width.
fn lazy_everything() -> Config {
    Config { lazy_division_width: 1, lazy_mul_width: 1, ..blasting() }
}

fn value_of(s: &Solver, r: &SolveResult, t: Term) -> u128 {
    let v = r.model().and_then(|m| m.eval_bv(s, t)).expect("model value");
    let limbs = v.limbs();
    u128::from(limbs[0]) | (u128::from(*limbs.get(1).unwrap_or(&0)) << 64)
}

// ---------------------------------------------------------------------------
// Fixed-input agreement: folding, blasting and evaluation

#[test]
fn every_operation_agrees_with_the_reference_on_fixed_inputs() {
    let mut rng = Rng::new(0x05a7_5317);
    for &w in &[1u32, 7, 8, 16, 32, 64, 128] {
        let widths = vec![w, w, 8];
        let mut s = Solver::with_config(blasting());
        let vars: Vec<Term> = widths.iter().enumerate().map(|(i, &vw)| s.declare_bv(&format!("v{i}"), vw)).collect();
        for _ in 0..40 {
            let e = {
                let mut g = Gen { rng: &mut rng, widths: widths.clone(), bools: 0 };
                g.expr(w, 3)
            };
            let values: Vec<u128> = widths
                .iter()
                .map(|&vw| {
                    let mut g = Gen { rng: &mut rng, widths: widths.clone(), bools: 0 };
                    g.corner(vw)
                })
                .collect();
            let env = Env { bv: &values, widths: &widths, bools: &[] };
            let expected = eval(&e, &env);
            // Constant folding.
            let consts: Vec<Term> = values.iter().zip(&widths).map(|(&v, &vw)| s.bv(big(v, vw))).collect();
            let folded = term(&mut s, &e, &consts, &[]);
            assert_eq!(s.bv_value(folded), Some(&big(expected, w)), "folding {e:?} at {values:?}");
            // Bit-blasting: pinned inputs, the value must be forced.
            let t = term(&mut s, &e, &vars, &[]);
            s.push();
            for ((&x, &c), _) in vars.iter().zip(&consts).zip(&widths) {
                let eq = s.eq(x, c);
                s.assert(eq);
            }
            let k = s.bv(big(expected, w));
            let differ = s.eq(t, k);
            let differ = s.not(differ);
            s.push();
            s.assert(differ);
            let r = s.check_sat();
            assert!(
                matches!(r, SolveResult::Unsat(_)),
                "blasted {e:?} at {values:?}: expected {expected:#x}, got {r:?}"
            );
            s.pop(1);
            let r = s.check_sat();
            assert_eq!(value_of(&s, &r, t), expected, "model of {e:?}");
            s.pop(1);
        }
    }
}

/// Operands that are ite trees of constants fold per branch: each branch of the result
/// is the reference value of the expression on that branch's constants.
#[test]
fn operations_over_ite_trees_of_constants_fold_per_branch() {
    let mut rng = Rng::new(0x17e_f01d);
    for &w in &[1u32, 8, 32, 128] {
        let widths = vec![w, w, 8];
        let mut s = Solver::with_config(blasting());
        let (c0, c1) = (s.declare_bool("c0"), s.declare_bool("c1"));
        for _ in 0..60 {
            let e = {
                let mut g = Gen { rng: &mut rng, widths: widths.clone(), bools: 0 };
                g.expr(w, 3)
            };
            // Leaves of `ite(c0, k0, ite(c1, k1, k2))` per variable.
            let leaves: Vec<[u128; 3]> = widths
                .iter()
                .map(|&vw| {
                    let mut g = Gen { rng: &mut rng, widths: widths.clone(), bools: 0 };
                    [g.corner(vw), g.corner(vw), g.corner(vw)]
                })
                .collect();
            let trees: Vec<Term> = leaves
                .iter()
                .zip(&widths)
                .map(|(k, &vw)| {
                    let [k0, k1, k2] = k.map(|v| s.bv(big(v, vw)));
                    let inner = s.ite(c1, k1, k2);
                    s.ite(c0, k0, inner)
                })
                .collect();
            let t = term(&mut s, &e, &trees, &[]);
            for (b0, b1, leaf) in [(true, true, 0), (true, false, 0), (false, true, 1), (false, false, 2)] {
                let values: Vec<u128> = leaves.iter().map(|k| k[leaf]).collect();
                let expected = eval(&e, &Env { bv: &values, widths: &widths, bools: &[] });
                let (v0, v1) = (s.bool_val(b0), s.bool_val(b1));
                let branch = s.substitute_pairs(&[t], &[(c0, v0), (c1, v1)])[0];
                assert_eq!(s.bv_value(branch), Some(&big(expected, w)), "{e:?} on {values:?}");
            }
        }
    }
    // A guard that holds on every branch is decided without search.
    let mut s = Solver::new();
    let c = s.declare_bool("c");
    let [five, seven, nine, eleven, target] = [5, 7, 9, 11, 55].map(|v| s.bv_u64(v, 8));
    let (a, b) = (s.ite(c, five, seven), s.ite(c, nine, eleven));
    let product = s.bvmul(a, b);
    let hit = s.eq(product, target);
    assert_eq!(s.bool_value(hit), Some(false));
    assert_eq!(s.bv_value(product), None);
}

/// Differences of offsets from one base fold to the difference of the offsets, modulo
/// the width.
#[test]
fn differences_of_offsets_from_one_base_are_constant() {
    let mut s = Solver::new();
    for w in [8u32, 32, 128] {
        let x = s.declare_bv(&format!("x{w}"), w);
        let k = |s: &mut Solver, v: u128| s.bv(big(v & mask(w), w));
        let (sixteen, twenty) = (k(&mut s, 16), k(&mut s, 20));
        let (a, b) = (s.bvadd(x, sixteen), s.bvsub(x, twenty));
        for (left, right, want) in [(a, x, 16u128), (x, a, neg(16, w)), (a, b, 36), (b, a, neg(36, w))] {
            let d = s.bvsub(left, right);
            assert_eq!(s.bv_value(d), Some(&big(want & mask(w), w)), "width {w}");
        }
    }
    // Branch by branch through ite operands.
    let (c, v, w) = (s.declare_bool("c"), s.declare_bv("v", 8), s.declare_bv("w", 8));
    let [one, two, three] = [1, 2, 3].map(|k| s.bv_u64(k, 8));
    let (v1, w1) = (s.bvadd(v, one), s.bvadd(w, one));
    let (high, low) = (s.ite(c, v1, w1), s.ite(c, v, w));
    let gap = s.bvsub(high, low);
    assert_eq!(s.bv_value(gap), Some(&big(1, 8)));
    let (v2, v3) = (s.bvsub(v, two), s.bvsub(v, three));
    let lowered = s.ite(c, v2, v3);
    let offset = s.bvsub(lowered, v);
    let expected = {
        let (m2, m3) = (s.bv(big(neg(2, 8), 8)), s.bv(big(neg(3, 8), 8)));
        s.ite(c, m2, m3)
    };
    assert_eq!(offset, expected);
    // Branches that do not cancel leave the difference alone.
    let (w2, other) = (s.bvsub(w, two), s.ite(c, v2, w));
    let mixed = s.bvsub(other, w2);
    assert_eq!(s.bv_value(mixed), None);
    assert_ne!(mixed, expected);
}

#[test]
fn corner_cases_at_every_width_including_129_bits() {
    for &w in &[1u32, 7, 8, 16, 32, 64, 128, 129] {
        let zero = BvVal::zero(w);
        let ones = BvVal::ones(w);
        let min = BvVal::zero(w).not().lshr_const(1).not(); // INT_MIN
        let cases = [
            (zero.clone(), zero.clone()),
            (ones.clone(), zero.clone()),
            (min.clone(), ones.clone()),
            (min.clone(), zero.clone()),
            (BvVal::from_u64(5, w), BvVal::from_u64(u64::from(w), w)),
            (ones.clone(), BvVal::from_u64(u64::from(w) + 3, w)),
        ];
        for (a, b) in cases {
            let mut s = Solver::with_config(blasting());
            let (x, y) = (s.declare_bv("x", w), s.declare_bv("y", w));
            let (ca, cb) = (s.bv(a.clone()), s.bv(b.clone()));
            let ex = s.eq(x, ca);
            let ey = s.eq(y, cb);
            s.assert(ex);
            s.assert(ey);
            let ops: Vec<(Term, BvVal)> = vec![
                (s.bvudiv(x, y), a.udiv(&b)),
                (s.bvurem(x, y), a.urem(&b)),
                (s.bvsdiv(x, y), a.sdiv(&b)),
                (s.bvsrem(x, y), a.srem(&b)),
                (s.bvsmod(x, y), a.smod(&b)),
                (s.bvshl(x, y), a.shl(&b)),
                (s.bvlshr(x, y), a.lshr(&b)),
                (s.bvashr(x, y), a.ashr(&b)),
                (s.bvrol(x, y), a.rotate_left(&b)),
                (s.bvror(x, y), a.rotate_right(&b)),
            ];
            let r = s.check_sat();
            let m = r.model().expect("pinned inputs are satisfiable");
            for (i, (t, want)) in ops.iter().enumerate() {
                assert_eq!(m.eval_bv(&s, *t).as_ref(), Some(want), "op {i} at width {w}");
                // The blasted circuit cannot take another value.
                let k = s.bv(want.clone());
                let e = s.eq(*t, k);
                let ne = s.not(e);
                assert!(matches!(s.check_sat_assuming(&[ne]), SolveResult::Unsat(_)), "op {i} at width {w}");
            }
        }
    }
    // The SMT-LIB2 definitions themselves, at 8 bits.
    let v = |x: u64| BvVal::from_u64(x, 8);
    assert_eq!(v(9).udiv(&v(0)), v(0xff));
    assert_eq!(v(9).urem(&v(0)), v(9));
    assert_eq!(v(0xf7).sdiv(&v(0)), v(1));
    assert_eq!(v(9).sdiv(&v(0)), v(0xff));
    assert_eq!(v(0xf7).srem(&v(0)), v(0xf7));
    assert_eq!(v(0x80).sdiv(&v(0xff)), v(0x80));
    assert_eq!(v(0x80).ashr(&v(200)), v(0xff));
    assert_eq!(v(0x7f).ashr(&v(8)), v(0));
    assert_eq!(v(0xff).shl(&v(8)), v(0));
}

// ---------------------------------------------------------------------------
// Search agreement with brute force

fn brute_force(widths: &[u32], bools: usize, f: &B) -> bool {
    let total: u32 = widths.iter().sum::<u32>() + bools as u32;
    (0..1u64 << total).any(|bits| {
        let mut rest = bits;
        let mut values = Vec::new();
        for &w in widths {
            values.push(u128::from(rest) & mask(w));
            rest >>= w;
        }
        let bvals: Vec<bool> = (0..bools).map(|i| rest >> i & 1 == 1).collect();
        beval(f, &Env { bv: &values, widths, bools: &bvals })
    })
}

#[test]
fn search_agrees_with_brute_force_and_both_engines_agree() {
    let mut rng = Rng::new(0x0b17_b1a5);
    let mut counts = [0usize; 2];
    for round in 0..400 {
        let widths = vec![1 + (round % 4) as u32, 3, 2];
        let f = {
            let mut g = Gen { rng: &mut rng, widths: widths.clone(), bools: 2 };
            g.bool(3)
        };
        let expected = brute_force(&widths, 2, &f);
        counts[usize::from(expected)] += 1;
        for config in [blasting(), Config::default(), lazy_everything()] {
            let mut s = Solver::with_config(config.clone());
            let vars: Vec<Term> = widths.iter().enumerate().map(|(i, &w)| s.declare_bv(&format!("x{i}"), w)).collect();
            let bools: Vec<Term> = (0..2).map(|i| s.declare_bool(&format!("b{i}"))).collect();
            let t = bterm(&mut s, &f, &vars, &bools);
            s.assert(t);
            let r = s.check_sat();
            match (&r, expected) {
                (SolveResult::Sat(m), true) => {
                    let values: Vec<u128> = vars.iter().map(|&v| value_of(&s, &r, v)).collect();
                    let bvals: Vec<bool> = bools.iter().map(|&b| m.eval_bool(&s, b).unwrap_or(false)).collect();
                    assert!(beval(&f, &Env { bv: &values, widths: &widths, bools: &bvals }), "bad model for {f:?}");
                }
                (SolveResult::Unsat(_), false) => {}
                _ => panic!(
                    "round {round}: expected sat={expected}, got {r:?} for {f:?} (exhaustive={})",
                    config.exhaustive_limit
                ),
            }
        }
    }
    assert!(counts[0] > 20 && counts[1] > 20, "both outcomes are exercised: {counts:?}");
}

#[test]
fn exhaustive_unsat_is_labelled_and_matches_blasting() {
    // x * 3 == 7 has a solution mod 2^8 (3 is odd); x * 4 == 7 does not.
    for (k, sat) in [(3u64, true), (4, false)] {
        let mut s = Solver::new();
        let x = s.declare_bv("x", 8);
        let c = s.bv_u64(k, 8);
        let seven = s.bv_u64(7, 8);
        let p = s.bvmul(x, c);
        let e = s.eq(p, seven);
        s.assert(e);
        let r = s.check_sat();
        if sat {
            assert_eq!(r.model().and_then(|m| m.eval_bv(&s, p)), Some(BvVal::from_u64(7, 8)));
        } else {
            assert!(matches!(r, SolveResult::Unsat(_)), "{r:?}");
        }
    }
    // A bounded division miter: the evaluator decides it without a single clause.
    let mut s = Solver::new();
    let x = s.declare_bv("x", 16);
    let ten = s.bv_u64(10, 16);
    let q = s.bvudiv(x, ten);
    let r = s.bvurem(x, ten);
    let back = s.bvmul(q, ten);
    let back = s.bvadd(back, r);
    let e = s.eq(back, x);
    let ne = s.not(e);
    s.assert(ne);
    let result = s.check_sat();
    assert_eq!(
        match result {
            SolveResult::Unsat(c) => c,
            other => panic!("{other:?}"),
        },
        UnsatCert::Exhaustive { domain_size: 65_536 }
    );
    assert_eq!(s.stats().gates, 0, "no clause was generated");
    // The same miter by bit-blasting.
    let mut b = Solver::with_config(blasting());
    let x = b.declare_bv("x", 16);
    let ten = b.bv_u64(10, 16);
    let q = b.bvudiv(x, ten);
    let r = b.bvurem(x, ten);
    let back = b.bvmul(q, ten);
    let back = b.bvadd(back, r);
    let e = b.eq(back, x);
    let ne = b.not(e);
    b.assert(ne);
    assert_eq!(b.check_sat_assuming(&[]).status(), sat_types::Status::Unsat);
}

// ---------------------------------------------------------------------------
// Arrays and extensionality against brute force over tiny sorts

#[derive(Clone, Debug)]
enum A {
    Base(usize),
    Const(u128),
    Store(Box<A>, E, E),
    Ite(Box<B>, Box<A>, Box<A>),
}

#[derive(Clone, Debug)]
enum F {
    B(B),
    Sel(A, E, E),
    ArrEq(A, A),
    Not(Box<F>),
    And(Box<F>, Box<F>),
    Or(Box<F>, Box<F>),
}

const IW: u32 = 1;
const VW: u32 = 2;

fn aeval(a: &A, arrays: &[Vec<u128>], env: &Env) -> Vec<u128> {
    match a {
        A::Base(i) => arrays[*i].clone(),
        A::Const(v) => vec![*v; 1 << IW],
        A::Store(inner, i, v) => {
            let mut m = aeval(inner, arrays, env);
            m[eval(i, env) as usize] = eval(v, env);
            m
        }
        A::Ite(c, x, y) => {
            if beval(c, env) {
                aeval(x, arrays, env)
            } else {
                aeval(y, arrays, env)
            }
        }
    }
}

fn feval(f: &F, arrays: &[Vec<u128>], env: &Env) -> bool {
    match f {
        F::B(b) => beval(b, env),
        F::Sel(a, i, v) => aeval(a, arrays, env)[eval(i, env) as usize] == eval(v, env),
        F::ArrEq(x, y) => aeval(x, arrays, env) == aeval(y, arrays, env),
        F::Not(x) => !feval(x, arrays, env),
        F::And(x, y) => feval(x, arrays, env) && feval(y, arrays, env),
        F::Or(x, y) => feval(x, arrays, env) || feval(y, arrays, env),
    }
}

fn aterm(s: &mut Solver, a: &A, bases: &[Term], vars: &[Term]) -> Term {
    match a {
        A::Base(i) => bases[*i],
        A::Const(v) => {
            let c = s.bv(big(*v, VW));
            s.const_array(IW, c)
        }
        A::Store(inner, i, v) => {
            let inner = aterm(s, inner, bases, vars);
            let (i, v) = (term(s, i, vars, &[]), term(s, v, vars, &[]));
            s.store(inner, i, v)
        }
        A::Ite(c, x, y) => {
            let c = bterm(s, c, vars, &[]);
            let (x, y) = (aterm(s, x, bases, vars), aterm(s, y, bases, vars));
            s.ite(c, x, y)
        }
    }
}

fn fterm(s: &mut Solver, f: &F, bases: &[Term], vars: &[Term]) -> Term {
    match f {
        F::B(b) => bterm(s, b, vars, &[]),
        F::Sel(a, i, v) => {
            let a = aterm(s, a, bases, vars);
            let (i, v) = (term(s, i, vars, &[]), term(s, v, vars, &[]));
            let r = s.select(a, i);
            s.eq(r, v)
        }
        F::ArrEq(x, y) => {
            let (x, y) = (aterm(s, x, bases, vars), aterm(s, y, bases, vars));
            s.eq(x, y)
        }
        F::Not(x) => {
            let x = fterm(s, x, bases, vars);
            s.not(x)
        }
        F::And(x, y) | F::Or(x, y) => {
            let (p, q) = (fterm(s, x, bases, vars), fterm(s, y, bases, vars));
            if matches!(f, F::And(..)) { s.and2(p, q) } else { s.or2(p, q) }
        }
    }
}

fn gen_array(rng: &mut Rng, widths: &[u32], depth: u32) -> A {
    if depth == 0 || rng.below(3) == 0 {
        return if rng.below(4) == 0 {
            A::Const(u128::from(rng.below(1 << VW)))
        } else {
            A::Base(rng.below(2) as usize)
        };
    }
    let mut g = Gen { rng, widths: widths.to_vec(), bools: 0 };
    match g.rng.below(4) {
        0 => {
            let c = g.bool(1);
            A::Ite(
                Box::new(c),
                Box::new(gen_array(rng, widths, depth - 1)),
                Box::new(gen_array(rng, widths, depth - 1)),
            )
        }
        _ => {
            let (i, v) = (g.expr(IW, 1), g.expr(VW, 1));
            A::Store(Box::new(gen_array(rng, widths, depth - 1)), i, v)
        }
    }
}

fn gen_formula(rng: &mut Rng, widths: &[u32], depth: u32) -> F {
    if depth == 0 || rng.below(3) == 0 {
        return match rng.below(3) {
            0 => {
                let a = gen_array(rng, widths, 2);
                let mut g = Gen { rng, widths: widths.to_vec(), bools: 0 };
                let (i, v) = (g.expr(IW, 1), g.expr(VW, 1));
                F::Sel(a, i, v)
            }
            1 => F::ArrEq(gen_array(rng, widths, 2), gen_array(rng, widths, 2)),
            _ => {
                let mut g = Gen { rng, widths: widths.to_vec(), bools: 0 };
                F::B(g.bool(1))
            }
        };
    }
    match rng.below(3) {
        0 => F::Not(Box::new(gen_formula(rng, widths, depth - 1))),
        1 => F::And(Box::new(gen_formula(rng, widths, depth - 1)), Box::new(gen_formula(rng, widths, depth - 1))),
        _ => F::Or(Box::new(gen_formula(rng, widths, depth - 1)), Box::new(gen_formula(rng, widths, depth - 1))),
    }
}

#[test]
fn arrays_and_extensionality_agree_with_brute_force() {
    let mut rng = Rng::new(0x00a7_7a75);
    let widths = vec![IW, IW, VW];
    let cells = 1usize << IW;
    let mut counts = [0usize; 2];
    for round in 0..300 {
        let f = gen_formula(&mut rng, &widths, 3);
        // Brute force over two base arrays and the variables.
        let arrays_bits = 2 * cells as u32 * VW;
        let var_bits: u32 = widths.iter().sum();
        let expected = (0..1u64 << (arrays_bits + var_bits)).any(|bits| {
            let mut rest = bits;
            let mut arrays = vec![vec![0u128; cells]; 2];
            for arr in &mut arrays {
                for cell in arr.iter_mut() {
                    *cell = u128::from(rest) & mask(VW);
                    rest >>= VW;
                }
            }
            let values: Vec<u128> = widths
                .iter()
                .map(|&w| {
                    let v = u128::from(rest) & mask(w);
                    rest >>= w;
                    v
                })
                .collect();
            feval(&f, &arrays, &Env { bv: &values, widths: &widths, bools: &[] })
        });
        counts[usize::from(expected)] += 1;
        let mut s = Solver::new();
        let bases = [s.declare_array("A", IW, VW), s.declare_array("B", IW, VW)];
        let vars: Vec<Term> = widths.iter().enumerate().map(|(i, &w)| s.declare_bv(&format!("x{i}"), w)).collect();
        let t = fterm(&mut s, &f, &bases, &vars);
        s.assert(t);
        let r = s.check_sat();
        match (&r, expected) {
            (SolveResult::Sat(_), true) | (SolveResult::Unsat(_), false) => {}
            _ => panic!("round {round}: expected sat={expected}, got {r:?} for {f:?}"),
        }
    }
    assert!(counts[0] > 10 && counts[1] > 10, "{counts:?}");
}

#[test]
fn ram_states_compare_extensionally() {
    // Two programs write the same bytes in a different order: final RAMs are equal.
    let mut s = Solver::new();
    let m0 = s.declare_array("M", 32, 8);
    let (p, q) = (s.declare_bv("p", 32), s.declare_bv("q", 32));
    let (a, b) = (s.declare_bv("a", 8), s.declare_bv("b", 8));
    let pq = s.eq(p, q);
    let distinct = s.not(pq);
    let l1 = s.store(m0, p, a);
    let left = s.store(l1, q, b);
    let r1 = s.store(m0, q, b);
    let right = s.store(r1, p, a);
    let same = s.eq(left, right);
    let differ = s.not(same);
    // With p != q the order does not matter.
    s.assert(distinct);
    s.assert(differ);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    // Without it, p == q and a != b distinguishes them: a counterexample exists.
    let mut s2 = Solver::new();
    let m0 = s2.declare_array("M", 32, 8);
    let (p, q) = (s2.declare_bv("p", 32), s2.declare_bv("q", 32));
    let (a, b) = (s2.declare_bv("a", 8), s2.declare_bv("b", 8));
    let l1 = s2.store(m0, p, a);
    let left = s2.store(l1, q, b);
    let r1 = s2.store(m0, q, b);
    let right = s2.store(r1, p, a);
    let same = s2.eq(left, right);
    let differ = s2.not(same);
    s2.assert(differ);
    let r = s2.check_sat();
    let m = r.model().expect("order matters when p == q");
    assert_eq!(m.eval_bv(&s2, p), m.eval_bv(&s2, q));
    assert_ne!(m.eval_bv(&s2, a), m.eval_bv(&s2, b));
}

// ---------------------------------------------------------------------------
// Uninterpreted functions

#[test]
fn functions_are_congruent_and_otherwise_free() {
    let mut s = Solver::new();
    let f = s.declare_fun("f", &[sat_smt::Sort::BitVec(8)], sat_smt::Sort::BitVec(8));
    let (x, y) = (s.declare_bv("x", 8), s.declare_bv("y", 8));
    let (fx, fy) = (s.apply(f, &[x]), s.apply(f, &[y]));
    let xy = s.eq(x, y);
    let fxy = s.eq(fx, fy);
    let nf = s.not(fxy);
    // x = y and f(x) != f(y) is UNSAT.
    assert!(matches!(s.check_sat_assuming(&[xy, nf]), SolveResult::Unsat(_)));
    // f(x) != f(y) alone is SAT with x != y.
    let r = s.check_sat_assuming(&[nf]);
    let m = r.model().expect("sat");
    assert_ne!(m.eval_bv(&s, x), m.eval_bv(&s, y));
    // f(f(x)) = x, f(x) != x, f(x) = y, f(y) = 3 forces x = 3.
    let ffx = s.apply(f, &[fx]);
    let a1 = s.eq(ffx, x);
    let fxx = s.eq(fx, x);
    let a2 = s.not(fxx);
    let a3 = s.eq(fx, y);
    let three = s.bv_u64(3, 8);
    let a4 = s.eq(fy, three);
    let r = s.check_sat_assuming(&[a1, a2, a3, a4]);
    assert_eq!(r.model().and_then(|m| m.eval_bv(&s, x)), Some(BvVal::from_u64(3, 8)));
    let not3 = s.eq(x, three);
    let not3 = s.not(not3);
    assert!(matches!(s.check_sat_assuming(&[a1, a2, a3, a4, not3]), SolveResult::Unsat(_)));
}

#[test]
fn function_formulas_agree_with_brute_force() {
    let mut rng = Rng::new(0xf00d);
    // f: bv2 -> bv2 has 256 interpretations; x, y: bv2.
    for round in 0..150 {
        let pick = |rng: &mut Rng| -> (u8, u8) { (rng.below(3) as u8, rng.below(4) as u8) };
        // Atoms: f(t) == c or f(t1) == f(t2), with t in {x, y, f(x)}.
        let atoms: Vec<(u8, u8, bool)> = (0..3)
            .map(|_| {
                let (t1, c) = pick(&mut rng);
                let (t2, _) = pick(&mut rng);
                if rng.bool() { (t1, c, true) } else { (t1, t2, false) }
            })
            .collect();
        let polarity: Vec<bool> = (0..3).map(|_| rng.bool()).collect();
        let eval_atoms = |table: &[u8; 4], x: u8, y: u8| -> bool {
            let arg = |t: u8| match t {
                0 => x,
                1 => y,
                _ => table[x as usize],
            };
            atoms.iter().zip(&polarity).all(|(&(t1, k, constant), &pos)| {
                let lhs = table[arg(t1) as usize];
                let rhs = if constant { k } else { table[arg(k) as usize] };
                (lhs == rhs) == pos
            })
        };
        let expected = (0..256u32).any(|code| {
            let table = [code as u8 & 3, (code >> 2) as u8 & 3, (code >> 4) as u8 & 3, (code >> 6) as u8 & 3];
            (0..16u8).any(|xy| eval_atoms(&table, xy & 3, xy >> 2))
        });
        let mut s = Solver::new();
        let f = s.declare_fun("f", &[sat_smt::Sort::BitVec(2)], sat_smt::Sort::BitVec(2));
        let (x, y) = (s.declare_bv("x", 2), s.declare_bv("y", 2));
        let fx = s.apply(f, &[x]);
        let args = [x, y, fx];
        for (&(t1, k, constant), &pos) in atoms.iter().zip(&polarity) {
            let lhs = s.apply(f, &[args[t1 as usize]]);
            let rhs = if constant { s.bv_u64(u64::from(k), 2) } else { s.apply(f, &[args[k as usize]]) };
            let e = s.eq(lhs, rhs);
            let lit = if pos { e } else { s.not(e) };
            s.assert(lit);
        }
        let r = s.check_sat();
        assert_eq!(r.status() == sat_types::Status::Sat, expected, "round {round}: {atoms:?} {polarity:?} -> {r:?}");
    }
}

// ---------------------------------------------------------------------------
// ROM tables

#[test]
fn rom_reads_agree_with_brute_force_in_every_mode() {
    let mut rng = Rng::new(0x0007_ab1e);
    for round in 0..60 {
        let len = 4 + rng.below(40) as usize;
        let bytes: Vec<u8> = (0..len).map(|_| if rng.below(3) == 0 { 0 } else { rng.below(256) as u8 }).collect();
        let base = 8 + rng.below(16);
        let table = RomTable::new(base, bytes.clone());
        let size = 1 + rng.below(4) as u32;
        let endian = if rng.bool() { Endian::Little } else { Endian::Big };
        let target = rng.below(1 << (8 * size).min(16));
        let in_bounds_only = rng.bool();
        let expected: Vec<u64> = (0..256u64)
            .filter(|&a| table.read_u64(a, size, endian, 8) == target && (!in_bounds_only || table.contains(a, size)))
            .collect();
        for config in [
            Config::default(),
            Config { exhaustive_limit: 0, rom_inline_limit: 0, rom_group_after: 2, ..Config::default() },
            Config { exhaustive_limit: 0, rom_inline_limit: 0, rom_group_after: 1000, ..Config::default() },
            Config { exhaustive_limit: 0, rom_inline_limit: 300, ..Config::default() },
        ] {
            let mut s = Solver::with_config(config.clone());
            let rom = s.add_rom(table.clone());
            let a = s.declare_bv("a", 8);
            let r = s.rom_read(rom, a, size, endian);
            let k = s.bv_u64(target, 8 * size);
            let hit = s.eq(r, k);
            s.assert(hit);
            if in_bounds_only {
                let ok = s.rom_in_bounds(rom, a, size);
                s.assert(ok);
            }
            // Enumerate every satisfying address.
            let mut found = Vec::new();
            loop {
                match s.check_sat() {
                    SolveResult::Sat(m) => {
                        let v = m.eval_bv(&s, a).map(|v| v.low_u64()).expect("address");
                        found.push(v);
                        let c = s.bv_u64(v, 8);
                        let e = s.eq(a, c);
                        let ne = s.not(e);
                        s.assert(ne);
                    }
                    SolveResult::Unsat(_) => break,
                    SolveResult::Unknown(r) => panic!("round {round}: unknown {r:?}"),
                }
            }
            found.sort_unstable();
            assert_eq!(found, expected, "round {round} config {config:?}");
        }
    }
}

#[test]
fn rom_bounds_exclude_reads_that_wrap_the_address_space() {
    // Reads wider than, or running past the top of, a narrow address space wrap.
    for aw in [1u32, 2, 3, 8] {
        let top = (1u64 << aw) - 1;
        for base in [0, top.saturating_sub(2), top] {
            let table = RomTable::new(base, vec![7u8; 12]);
            for size in 1..=8u32 {
                let mut s = Solver::new();
                let rom = s.add_rom(table.clone());
                for a in 0..=top {
                    let at = s.bv_u64(a, aw);
                    let inside = s.rom_in_bounds(rom, at, size);
                    let end = a + u64::from(size) - 1;
                    let want = a >= base && end <= top && end < base + 12;
                    assert_eq!(s.bool_value(inside), Some(want), "aw {aw} base {base} size {size} at {a}");
                }
            }
        }
    }
    // A table reaching past u64::MAX: `contains` and `rom_in_bounds` agree that no read
    // wraps into it.
    let table = RomTable::new(u64::MAX - 1, vec![0x11, 0x22, 0x33, 0x44]);
    let mut s = Solver::new();
    let rom = s.add_rom(table.clone());
    for (at, size) in [(u64::MAX - 1, 2), (u64::MAX, 1), (u64::MAX, 2), (u64::MAX - 1, 3)] {
        let address = s.bv_u64(at, 64);
        let inside = s.rom_in_bounds(rom, address, size);
        assert_eq!(table.contains(at, size), at.checked_add(u64::from(size) - 1).is_some(), "{at:#x} {size}");
        assert_eq!(s.bool_value(inside), Some(table.contains(at, size)), "{at:#x} {size}");
    }
}

#[test]
fn wide_table_reads_resolve_lazily() {
    // A 4 KiB table read at a 16-bit index: no mux, a handful of refinements.
    let bytes: Vec<u8> = (0..4096u32).map(|i| ((i * 37) >> 3) as u8).collect();
    let mut s = Solver::with_config(Config { exhaustive_limit: 0, prop_steps: 0, ..Config::default() });
    let rom = s.add_rom(RomTable::new(0x1000, bytes.clone()));
    let i = s.declare_bv("i", 16);
    let r = s.rom_read(rom, i, 1, Endian::Little);
    let want = s.bv_u64(0x99, 8);
    let e = s.eq(r, want);
    let ok = s.rom_in_bounds(rom, i, 1);
    s.assert(e);
    s.assert(ok);
    let res = s.check_sat();
    let m = res.model().expect("sat");
    let a = m.eval_bv(&s, i).map(|v| v.low_u64()).expect("value");
    assert_eq!(bytes[(a - 0x1000) as usize], 0x99);
    assert!(s.stats().theory.rom_lemmas > 0);
}

// ---------------------------------------------------------------------------
// Incremental use

#[test]
fn scopes_and_assumptions_match_fresh_solvers() {
    let mut rng = Rng::new(0x1ac);
    let widths = vec![3u32, 3, 2];
    for round in 0..80 {
        let mut s = Solver::with_config(if round % 2 == 0 { Config::default() } else { lazy_everything() });
        let vars: Vec<Term> = widths.iter().enumerate().map(|(i, &w)| s.declare_bv(&format!("x{i}"), w)).collect();
        let mut stack: Vec<Vec<B>> = vec![Vec::new()];
        for _ in 0..12 {
            match rng.below(5) {
                0 => {
                    s.push();
                    stack.push(Vec::new());
                }
                1 if stack.len() > 1 => {
                    s.pop(1);
                    stack.pop();
                }
                _ => {
                    let f = {
                        let mut g = Gen { rng: &mut rng, widths: widths.clone(), bools: 0 };
                        g.bool(2)
                    };
                    let t = bterm(&mut s, &f, &vars, &[]);
                    s.assert(t);
                    stack.last_mut().expect("scope").push(f);
                }
            }
            let assumption = {
                let mut g = Gen { rng: &mut rng, widths: widths.clone(), bools: 0 };
                g.bool(1)
            };
            let at = bterm(&mut s, &assumption, &vars, &[]);
            let all: Vec<B> = stack.iter().flatten().cloned().chain([assumption]).collect();
            let conj = all.iter().cloned().reduce(|a, b| B::And(Box::new(a), Box::new(b))).expect("nonempty");
            let expected = brute_force(&widths, 0, &conj);
            let r = s.check_sat_assuming(&[at]);
            assert_ne!(r.status(), sat_types::Status::Unknown, "{r:?}");
            assert_eq!(r.status() == sat_types::Status::Sat, expected, "{r:?}");
        }
    }
}

#[test]
fn random_formulas_and_scopes_agree_with_and_without_propagation() {
    use sat_smt::smtlib::Driver;
    use std::fmt::Write as _;

    let mut rng = Rng::new(0x0095_1f89);
    let widths = vec![6, 5, 5];
    let mut runs = 0;
    let mut hits = 0;
    for _ in 0..48 {
        let mut script = String::from("(set-logic QF_BV)\n");
        for (i, w) in widths.iter().enumerate() {
            writeln!(script, "(declare-const x{i} (_ BitVec {w}))").unwrap();
        }
        let mut g = Gen { rng: &mut rng, widths: widths.clone(), bools: 0 };
        let base = print_b(&g.bool(2), &widths);
        let scoped = print_b(&g.bool(2), &widths);
        let assume = print_b(&g.bool(2), &widths);
        writeln!(
            script,
            "(assert {base})\n(check-sat)\n(push 1)\n(assert {scoped})\n(check-sat)\n\
             (check-sat-assuming ({assume}))\n(pop 1)\n(check-sat)"
        )
        .unwrap();
        let mut outputs = [Vec::new(), Vec::new()];
        for (steps, out) in [40, 0].into_iter().zip(&mut outputs) {
            let mut driver = Driver::new(Config { prop_steps: steps, ..blasting() });
            driver.run(&script, out).unwrap();
            assert_eq!(driver.results.len(), 4);
            assert!(driver.results.iter().all(|r| r.status() != sat_types::Status::Unknown), "{script}");
            let stats = driver.solver().stats();
            if steps == 0 {
                assert_eq!(stats.prop_runs, 0);
            } else {
                runs += stats.prop_runs;
                hits += stats.prop_sat;
            }
        }
        assert_eq!(outputs[0], outputs[1], "{script}");
    }
    assert!(runs > 0 && hits > 0, "propagation must be exercised");
}

#[test]
fn budgets_return_unknown_never_an_answer() {
    // A hard multiplication inverse at 64 bits with a tiny tick budget.
    let mut s = Solver::with_config(Config { exhaustive_limit: 0, prop_steps: 0, ..Config::default() });
    let (x, y) = (s.declare_bv("x", 64), s.declare_bv("y", 64));
    let p = s.bvmul(x, y);
    let k = s.bv_u64(0x9e37_79b9_7f4a_7c15, 64);
    let e = s.eq(p, k);
    let one = s.bv_u64(1, 64);
    let gx = s.bvugt(x, one);
    let gy = s.bvugt(y, one);
    s.assert(e);
    s.assert(gx);
    s.assert(gy);
    s.set_tick_limit(Some(10));
    assert!(matches!(s.check_sat(), SolveResult::Unknown(sat_smt::Reason::TickLimit)));
    // The gate budget.
    let mut g = Solver::with_config(Config { exhaustive_limit: 0, prop_steps: 0, gate_limit: 10, ..Config::default() });
    let (x, y) = (g.declare_bv("x", 32), g.declare_bv("y", 32));
    let p = g.bvmul(x, y);
    let k = g.bv_u64(12345, 32);
    let e = g.eq(p, k);
    g.assert(e);
    assert!(matches!(g.check_sat(), SolveResult::Unknown(sat_smt::Reason::GateLimit)));
    // The refinement budget: a lazy ROM read needs refinements.
    let mut r = Solver::with_config(Config {
        exhaustive_limit: 0,
        prop_steps: 0,
        rom_inline_limit: 0,
        max_refinements: 0,
        ..Config::default()
    });
    let rom = r.add_rom(RomTable::new(0, (0..=255u8).collect::<Vec<_>>()));
    let a = r.declare_bv("a", 8);
    let v = r.rom_read(rom, a, 1, Endian::Little);
    let want = r.bv_u64(200, 8);
    let e = r.eq(v, want);
    r.assert(e);
    let res = r.check_sat();
    assert!(matches!(res, SolveResult::Unknown(sat_smt::Reason::RefinementLimit) | SolveResult::Sat(_)), "{res:?}");
}

#[test]
fn gate_limit_reports_cdcl_work_from_partial_blasting() {
    let mut s = Solver::with_config(Config { gate_limit: 32, lazy_mul_width: u32::MAX, ..blasting() });
    let (a, b) = (s.declare_bv("a", 16), s.declare_bv("b", 16));
    let sum = s.bvadd(a, b);
    let k = s.bv_u64(42, 16);
    let small = s.eq(sum, k);
    let product = s.bvmul(a, b);
    let large = s.eq(product, k);
    assert!(matches!(s.check_sat_assuming(&[small, large]), SolveResult::Unknown(sat_smt::Reason::GateLimit)));
    assert_eq!(s.stats().sat_calls, 0, "the gate limit was reached before search");
    assert!(s.stats().cdcl_ticks > 0, "{:?}", s.stats());
}

#[test]
fn rom_extensionality_bounds_index_materialization() {
    let limit = 64;
    let mut s = Solver::with_config(Config { term_limit: limit, ..blasting() });
    let rom = s.add_rom(RomTable::new(0x1000, vec![1; 65_536]));
    let array = s.rom_array(rom, 18, None);
    let zero = s.bv_zero(8);
    let empty = s.const_array(18, zero);
    let same = s.eq(array, empty);
    s.assert(same);
    assert!(matches!(s.check_sat(), SolveResult::Unknown(sat_smt::Reason::TermLimit)));
    assert!(s.terms().len() as u64 <= limit + 1, "{} terms for limit {limit}", s.terms().len());
}

#[test]
fn unconstrained_elimination_reconstructs_models() {
    let mut s = Solver::new();
    let (x, y, z) = (s.declare_bv("x", 32), s.declare_bv("y", 32), s.declare_bv("z", 32));
    // x appears once under an addition, z once under an equality.
    let sum = s.bvadd(x, y);
    let k = s.bv_u64(0xdead_beef, 32);
    let a = s.eq(sum, k);
    let five = s.bv_u64(5, 32);
    let b = s.bvugt(y, five);
    let zy = s.eq(z, y);
    let c = s.not(zy);
    s.assert(a);
    s.assert(b);
    s.assert(c);
    let r = s.check_sat();
    let m = r.model().expect("sat");
    let (xv, yv, zv) = (m.eval_bv(&s, x).expect("x"), m.eval_bv(&s, y).expect("y"), m.eval_bv(&s, z).expect("z"));
    assert_eq!(xv.add(&yv), BvVal::from_u64(0xdead_beef, 32));
    assert_ne!(zv, yv);
    assert!(s.stats().eliminated > 0);
}

#[test]
fn certified_cnf_encodes_arrays_and_functions_eagerly() {
    let mut s = Solver::new();
    let m = s.declare_array("M", 8, 8);
    let (i, j) = (s.declare_bv("i", 8), s.declare_bv("j", 8));
    let v = s.declare_bv("v", 8);
    let stored = s.store(m, i, v);
    let r = s.select(stored, j);
    let ij = s.eq(i, j);
    let rv = s.eq(r, v);
    let nrv = s.not(rv);
    s.assert(ij);
    s.assert(nrv);
    let cert = s.certified_cnf(1 << 16).expect("eager encoding");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::baseline());
    cdcl.add_cnf(cert.cnf());
    assert_eq!(cdcl.solve(), sat_types::Status::Unsat);
    // Without i = j the eager CNF is satisfiable and its model validates.
    let mut s = Solver::new();
    let m = s.declare_array("M", 8, 8);
    let (i, j) = (s.declare_bv("i", 8), s.declare_bv("j", 8));
    let v = s.declare_bv("v", 8);
    let stored = s.store(m, i, v);
    let r = s.select(stored, j);
    let rv = s.eq(r, v);
    let nrv = s.not(rv);
    s.assert(nrv);
    let cert = s.certified_cnf(1 << 16).expect("eager encoding");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::baseline());
    cdcl.add_cnf(cert.cnf());
    assert_eq!(cdcl.solve(), sat_types::Status::Sat);
    let bits: Vec<bool> = (0..cert.cnf().num_vars())
        .map(|k| cdcl.model_value(sat_types::Var::from_index(k).positive()) == Some(true))
        .collect();
    let model = s.certified_model(&cert, &bits).expect("validated model");
    assert_ne!(model.eval_bv(&s, i), model.eval_bv(&s, j));
}

#[test]
fn wide_array_equalities_see_rom_contents() {
    // A 9-bit ROM array with byte 7 at index 300 cannot equal the all-zero array, in the
    // lazy engine and in the eager certified CNF alike.
    let build = || {
        let mut s = Solver::with_config(Config { exhaustive_limit: 0, ..Config::default() });
        let rom = s.add_rom(RomTable::new(300, vec![7u8]));
        let a = s.rom_array(rom, 9, None);
        let zero = s.bv_u64(0, 8);
        let b = s.const_array(9, zero);
        let same = s.eq(a, b);
        s.assert(same);
        s
    };
    assert!(matches!(build().check_sat(), SolveResult::Unsat(_)));
    let mut s = build();
    let cert = s.certified_cnf(1 << 16).expect("eager encoding");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::baseline());
    cdcl.add_cnf(cert.cnf());
    assert_eq!(cdcl.solve(), sat_types::Status::Unsat);
    // Equal contents through a store are still equal.
    let mut s = Solver::with_config(Config { exhaustive_limit: 0, ..Config::default() });
    let rom = s.add_rom(RomTable::new(300, vec![7u8]));
    let a = s.rom_array(rom, 9, None);
    let zero = s.bv_u64(0, 8);
    let b = s.const_array(9, zero);
    let (at, seven) = (s.bv_u64(300, 9), s.bv_u64(7, 8));
    let b7 = s.store(b, at, seven);
    let same = s.eq(a, b7);
    s.assert(same);
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));
}

#[test]
fn rom_array_equalities_share_their_generic_index_safely() {
    // Two true equalities whose ROM spans, [0, 256) and [256, 512), cover the whole 9-bit
    // index sort: the shared generic index cannot avoid both, which must not turn a
    // satisfiable query unsat (in the lazy engine or the eager certified CNF).
    let build = || {
        let mut s = Solver::with_config(Config { exhaustive_limit: 0, ..Config::default() });
        for base in [0u64, 256] {
            let rom = s.add_rom(RomTable::new(base, vec![7u8; 256]));
            let a = s.rom_array(rom, 9, None);
            let (at, seven) = (s.bv_u64(base, 9), s.bv_u64(7, 8));
            let rewritten = s.store(a, at, seven);
            let same = s.eq(a, rewritten);
            s.assert(same);
        }
        s
    };
    assert!(matches!(build().check_sat(), SolveResult::Sat(_)));
    let mut s = build();
    let cert = s.certified_cnf(1 << 16).expect("eager encoding");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::baseline());
    cdcl.add_cnf(cert.cnf());
    assert_eq!(cdcl.solve(), sat_types::Status::Sat);
}

#[test]
fn full_rom_array_equalities_stay_tractable() {
    // A declared 16-bit array equal to a ROM covering the whole sort: every index is
    // instantiated, and the eager encoding must not pair those constant reads up.
    let build = || {
        let mut s = Solver::with_config(Config { exhaustive_limit: 0, ..Config::default() });
        let rom = s.add_rom(RomTable::new(0, vec![1u8; 1 << 16]));
        let r = s.rom_array(rom, 16, None);
        let a = s.declare_array("A", 16, 8);
        let same = s.eq(a, r);
        s.assert(same);
        s
    };
    assert!(matches!(build().check_sat(), SolveResult::Sat(_)));
    let mut s = build();
    let cert = s.certified_cnf(1 << 16).expect("eager encoding");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::baseline());
    cdcl.add_cnf(cert.cnf());
    assert_eq!(cdcl.solve(), sat_types::Status::Sat);
    // Two equalities on one solver whose tables split [0, 65536) of a 17-bit sort: the
    // instantiated constant reads lie inside the tables and leave the rest free.
    let mut s = Solver::with_config(Config { exhaustive_limit: 0, ..Config::default() });
    for (k, base) in [0u64, 1 << 15].into_iter().enumerate() {
        let rom = s.add_rom(RomTable::new(base, vec![1u8; 1 << 15]));
        let r = s.rom_array(rom, 17, None);
        let a = s.declare_array(&format!("A{k}"), 17, 8);
        let same = s.eq(a, r);
        s.push();
        s.assert(same);
        assert!(matches!(s.check_sat(), SolveResult::Sat(_)), "equality {k}");
    }
    // A table alternating 1, 2 over a 15-bit sort has runs of one address: reading an
    // even index as 2 contradicts it at 16,384 addresses, more than the refinement
    // budget would rule out one at a time.
    for contradiction in [false, true] {
        let mut s = Solver::with_config(Config { exhaustive_limit: 0, ..Config::default() });
        let table: Vec<u8> = (0..1u32 << 15).map(|i| 1 + (i % 2) as u8).collect();
        let rom = s.add_rom(RomTable::new(0, table));
        let r = s.rom_array(rom, 15, None);
        let a = s.declare_array("A", 15, 8);
        let same = s.eq(a, r);
        s.assert(same);
        if contradiction {
            let x = s.declare_bv("x", 14);
            let zero = s.bv_u64(0, 1);
            let even = s.concat(x, zero);
            let read = s.select(a, even);
            let two = s.bv_u64(2, 8);
            let bad = s.eq(read, two);
            s.assert(bad);
        }
        let result = s.check_sat();
        assert_eq!(matches!(result, SolveResult::Unsat(_)), contradiction, "{contradiction}");
        assert!(!matches!(result, SolveResult::Unknown(_)), "{contradiction}");
    }
}

#[test]
fn adjacent_table_reads_through_different_address_widths_stay_separate() {
    let mut s = Solver::new();
    let rom = s.add_rom(RomTable::new(0, vec![1u8, 2, 3, 4]));
    let (narrow, wide) = (s.declare_bv("narrow", 1), s.declare_bv("wide", 2));
    let low = s.rom_read(rom, narrow, 1, Endian::Little);
    let high = s.rom_read(rom, wide, 1, Endian::Little);
    let both = s.concat(high, low);
    let (n0, w1) = (s.bv_u64(0, 1), s.bv_u64(1, 2));
    let at_n = s.eq(narrow, n0);
    let at_w = s.eq(wide, w1);
    s.assert(at_n);
    s.assert(at_w);
    let model = s.check_sat().model().cloned().expect("sat");
    assert_eq!(model.eval_bv(&s, both).map(|v| v.low_u64()), Some(0x0201));
}

// ---------------------------------------------------------------------------
// Optional cross-check against Z3 (needs a `z3` executable, or `SAT_SMT_Z3`)

fn print_e(e: &E, widths: &[u32]) -> String {
    let w = width(e, widths);
    match e {
        E::Var(i) => format!("x{i}"),
        E::Const(v, w) => format!("(_ bv{v} {w})"),
        E::Not(x) => format!("(bvnot {})", print_e(x, widths)),
        E::Neg(x) => format!("(bvneg {})", print_e(x, widths)),
        E::Bin(op, x, y) => {
            let (a, b) = (print_e(x, widths), print_e(y, widths));
            let name = match op {
                Bin::And => "bvand",
                Bin::Or => "bvor",
                Bin::Xor => "bvxor",
                Bin::Add => "bvadd",
                Bin::Sub => "bvsub",
                Bin::Mul => "bvmul",
                Bin::Udiv => "bvudiv",
                Bin::Urem => "bvurem",
                Bin::Sdiv => "bvsdiv",
                Bin::Srem => "bvsrem",
                Bin::Smod => "bvsmod",
                Bin::Shl => "bvshl",
                Bin::Lshr => "bvlshr",
                Bin::Ashr => "bvashr",
                Bin::Rol | Bin::Ror => {
                    // Variable rotation as in the IR exporter.
                    let (first, second) = if *op == Bin::Rol { ("bvshl", "bvlshr") } else { ("bvlshr", "bvshl") };
                    return format!(
                        "(let ((rot (bvurem {b} (_ bv{w} {w})))) (bvor ({first} {a} rot) ({second} {a} (bvsub (_ bv{w} {w}) rot))))"
                    );
                }
            };
            format!("({name} {a} {b})")
        }
        E::Ite(c, x, y) => format!("(ite {} {} {})", print_b(c, widths), print_e(x, widths), print_e(y, widths)),
        E::Extract(hi, lo, x) => format!("((_ extract {hi} {lo}) {})", print_e(x, widths)),
        E::Concat(x, y) => format!("(concat {} {})", print_e(x, widths), print_e(y, widths)),
        E::Zext(k, x) => format!("((_ zero_extend {k}) {})", print_e(x, widths)),
        E::Sext(k, x) => format!("((_ sign_extend {k}) {})", print_e(x, widths)),
        E::RotC(left, k, x) => {
            format!("((_ {} {k}) {})", if *left { "rotate_left" } else { "rotate_right" }, print_e(x, widths))
        }
    }
}

fn print_b(b: &B, widths: &[u32]) -> String {
    match b {
        B::Var(i) => format!("b{i}"),
        B::Not(x) => format!("(not {})", print_b(x, widths)),
        B::And(x, y) => format!("(and {} {})", print_b(x, widths), print_b(y, widths)),
        B::Or(x, y) => format!("(or {} {})", print_b(x, widths), print_b(y, widths)),
        B::Xor(x, y) => format!("(xor {} {})", print_b(x, widths), print_b(y, widths)),
        B::Eq(x, y) => format!("(= {} {})", print_e(x, widths), print_e(y, widths)),
        B::Ult(x, y) => format!("(bvult {} {})", print_e(x, widths), print_e(y, widths)),
        B::Ule(x, y) => format!("(bvule {} {})", print_e(x, widths), print_e(y, widths)),
        B::Slt(x, y) => format!("(bvslt {} {})", print_e(x, widths), print_e(y, widths)),
        B::Sle(x, y) => format!("(bvsle {} {})", print_e(x, widths), print_e(y, widths)),
    }
}

fn print_a(a: &A, widths: &[u32], iw: u32, vw: u32) -> String {
    match a {
        A::Base(i) => format!("arr{i}"),
        A::Const(v) => format!("((as const (Array (_ BitVec {iw}) (_ BitVec {vw}))) (_ bv{v} {vw}))"),
        A::Store(inner, i, v) => {
            format!("(store {} {} {})", print_a(inner, widths, iw, vw), print_e(i, widths), print_e(v, widths))
        }
        A::Ite(c, x, y) => {
            format!("(ite {} {} {})", print_b(c, widths), print_a(x, widths, iw, vw), print_a(y, widths, iw, vw))
        }
    }
}

fn print_f(f: &F, widths: &[u32], iw: u32, vw: u32) -> String {
    match f {
        F::B(b) => print_b(b, widths),
        F::Sel(a, i, v) => {
            format!("(= (select {} {}) {})", print_a(a, widths, iw, vw), print_e(i, widths), print_e(v, widths))
        }
        F::ArrEq(x, y) => format!("(= {} {})", print_a(x, widths, iw, vw), print_a(y, widths, iw, vw)),
        F::Not(x) => format!("(not {})", print_f(x, widths, iw, vw)),
        F::And(x, y) => format!("(and {} {})", print_f(x, widths, iw, vw), print_f(y, widths, iw, vw)),
        F::Or(x, y) => format!("(or {} {})", print_f(x, widths, iw, vw), print_f(y, widths, iw, vw)),
    }
}

fn gen_array_sorted(rng: &mut Rng, widths: &[u32], iw: u32, vw: u32, depth: u32) -> A {
    if depth == 0 || rng.below(3) == 0 {
        return if rng.below(4) == 0 {
            A::Const(u128::from(rng.below(1 << vw.min(16))))
        } else {
            A::Base(rng.below(2) as usize)
        };
    }
    let mut g = Gen { rng, widths: widths.to_vec(), bools: 2 };
    match g.rng.below(4) {
        0 => {
            let c = g.bool(1);
            A::Ite(
                Box::new(c),
                Box::new(gen_array_sorted(rng, widths, iw, vw, depth - 1)),
                Box::new(gen_array_sorted(rng, widths, iw, vw, depth - 1)),
            )
        }
        _ => {
            let (i, v) = (g.expr(iw, 1), g.expr(vw, 1));
            A::Store(Box::new(gen_array_sorted(rng, widths, iw, vw, depth - 1)), i, v)
        }
    }
}

fn gen_formula_sorted(rng: &mut Rng, widths: &[u32], iw: u32, vw: u32, depth: u32) -> F {
    if depth == 0 || rng.below(3) == 0 {
        return match rng.below(4) {
            0 => {
                let a = gen_array_sorted(rng, widths, iw, vw, 3);
                let mut g = Gen { rng, widths: widths.to_vec(), bools: 2 };
                let (i, v) = (g.expr(iw, 2), g.expr(vw, 2));
                F::Sel(a, i, v)
            }
            1 => F::ArrEq(gen_array_sorted(rng, widths, iw, vw, 3), gen_array_sorted(rng, widths, iw, vw, 3)),
            _ => {
                let mut g = Gen { rng, widths: widths.to_vec(), bools: 2 };
                F::B(g.bool(2))
            }
        };
    }
    match rng.below(3) {
        0 => F::Not(Box::new(gen_formula_sorted(rng, widths, iw, vw, depth - 1))),
        1 => F::And(
            Box::new(gen_formula_sorted(rng, widths, iw, vw, depth - 1)),
            Box::new(gen_formula_sorted(rng, widths, iw, vw, depth - 1)),
        ),
        _ => F::Or(
            Box::new(gen_formula_sorted(rng, widths, iw, vw, depth - 1)),
            Box::new(gen_formula_sorted(rng, widths, iw, vw, depth - 1)),
        ),
    }
}

#[test]
#[ignore = "needs the z3 executable (or SAT_SMT_Z3)"]
fn random_qf_aufbv_agrees_with_z3() {
    use std::io::Write as _;
    let z3 = std::env::var("SAT_SMT_Z3").unwrap_or_else(|_| "z3".into());
    let cases: usize = std::env::var("SAT_SMT_Z3_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(150);
    let mut rng = Rng::new(0x0023_c4ec);
    let (iw, vw) = (16u32, 8u32);
    let widths = vec![iw, vw, 32, iw];
    let mut scripts = Vec::new();
    for case in 0..cases {
        let f = gen_formula_sorted(&mut rng, &widths, iw, vw, 3);
        let mut script = String::from("(set-logic QF_AUFBV)\n");
        for (i, w) in widths.iter().enumerate() {
            script.push_str(&format!("(declare-const x{i} (_ BitVec {w}))\n"));
        }
        script.push_str("(declare-const b0 Bool)\n(declare-const b1 Bool)\n");
        for a in 0..2 {
            script.push_str(&format!("(declare-const arr{a} (Array (_ BitVec {iw}) (_ BitVec {vw})))\n"));
        }
        script.push_str("(declare-fun h ((_ BitVec 8)) (_ BitVec 8))\n");
        if case % 3 == 0 {
            script.push_str("(assert (not (= (h x1) (h (bvadd x1 (_ bv1 8))))))\n");
        }
        script.push_str(&format!("(assert {})\n(check-sat)\n", print_f(&f, &widths, iw, vw)));
        scripts.push(script);
    }
    let mut all = String::new();
    for (i, s) in scripts.iter().enumerate() {
        all.push_str(&format!("(echo \"case {i}\")\n{s}(reset)\n"));
    }
    let mut child = std::process::Command::new(&z3)
        .args(["-in", "-smt2", "-t:30000"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("start z3");
    child.stdin.take().expect("stdin").write_all(all.as_bytes()).expect("write");
    let out = child.wait_with_output().expect("z3 output");
    let text = String::from_utf8_lossy(&out.stdout);
    let z3_status: Vec<String> = text.lines().filter(|l| !l.starts_with("case")).map(str::to_owned).collect();
    assert_eq!(z3_status.len(), scripts.len(), "{text}");
    let mut decided = 0;
    for (i, (script, want)) in scripts.iter().zip(&z3_status).enumerate() {
        let (_, results) = sat_smt::smtlib::run_script(script, Config::default()).expect("sat-smt runs the script");
        let got = match results.first() {
            Some(SolveResult::Sat(_)) => "sat",
            Some(SolveResult::Unsat(_)) => "unsat",
            _ => "unknown",
        };
        if want == "unknown" || got == "unknown" {
            continue;
        }
        assert_eq!(got, want, "case {i} disagrees with z3:\n{script}");
        decided += 1;
    }
    eprintln!("sat-smt agrees with z3 on {decided}/{} random QF_AUFBV scripts", scripts.len());
    assert!(decided >= scripts.len() * 9 / 10);
}

/// An expression of width `w` rich in products and divisions (operands from `g`'s
/// leaves: variables, slices, extensions and corner constants like 0, 1, -1, INT_MIN).
fn arith(g: &mut Gen, w: u32, depth: u32) -> E {
    if depth == 0 || g.rng.below(4) == 0 {
        return g.leaf(w);
    }
    let op = match g.rng.below(10) {
        0 | 1 => Bin::Mul,
        2 => Bin::Udiv,
        3 => Bin::Urem,
        4 => Bin::Sdiv,
        5 => Bin::Srem,
        6 => Bin::Smod,
        7 => Bin::Add,
        8 => Bin::Sub,
        _ => return E::Neg(Box::new(arith(g, w, depth - 1))),
    };
    E::Bin(op, Box::new(arith(g, w, depth - 1)), Box::new(arith(g, w, depth - 1)))
}

fn arith_atom(g: &mut Gen, depth: u32) -> B {
    let w = g.widths[g.rng.below(g.widths.len() as u64) as usize];
    let (x, y) = (arith(g, w, depth), arith(g, w, depth));
    let atom = match g.rng.below(4) {
        0 | 1 => B::Eq(x, y),
        2 => B::Ult(x, y),
        _ => B::Slt(x, y),
    };
    match g.rng.below(4) {
        0 => B::Not(Box::new(atom)),
        1 => B::Or(Box::new(atom), Box::new(arith_atom(g, depth.saturating_sub(1)))),
        _ => atom,
    }
}

/// 32- and 64-bit products and divisions (lazy terms, division facts, congruence)
/// across `push`/`pop`: every `check-sat` of each script against Z3.
#[test]
#[ignore = "needs the z3 executable (or SAT_SMT_Z3)"]
fn random_wide_arithmetic_with_scopes_agrees_with_z3() {
    use std::io::Write as _;
    let z3 = std::env::var("SAT_SMT_Z3").unwrap_or_else(|_| "z3".into());
    let cases: usize = std::env::var("SAT_SMT_Z3_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(150);
    let mut rng = Rng::new(0x00d1_7a5e);
    let widths = vec![32u32, 32, 64, 64, 8];
    let mut scripts = Vec::new();
    for _ in 0..cases {
        let mut g = Gen { rng: &mut rng, widths: widths.clone(), bools: 0 };
        let atoms: Vec<String> = (0..4).map(|_| print_b(&arith_atom(&mut g, 2), &widths)).collect();
        let mut script = String::from("(set-logic QF_BV)\n");
        for (i, w) in widths.iter().enumerate() {
            script.push_str(&format!("(declare-const x{i} (_ BitVec {w}))\n"));
        }
        script.push_str(&format!(
            "(assert {})\n(push 1)\n(assert {})\n(check-sat)\n(pop 1)\n(push 1)\n(assert {})\n(check-sat)\n\
             (assert {})\n(check-sat)\n(pop 1)\n(check-sat)\n",
            atoms[0], atoms[1], atoms[2], atoms[3]
        ));
        scripts.push(script);
    }
    // Z3 is the slow side here (its timeouts): one process per chunk, in parallel.
    let started = std::time::Instant::now();
    let chunks: Vec<String> = scripts
        .chunks(scripts.len().div_ceil(8).max(1))
        .map(|c| c.iter().map(|s| format!("{s}(reset)\n")).collect())
        .collect();
    let outputs: Vec<String> = std::thread::scope(|scope| {
        let handles: Vec<_> = chunks
            .iter()
            .map(|chunk| {
                let z3 = &z3;
                scope.spawn(move || {
                    let mut child = std::process::Command::new(z3)
                        .args(["-in", "-smt2", "-t:2000"])
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::piped())
                        .spawn()
                        .expect("start z3");
                    child.stdin.take().expect("stdin").write_all(chunk.as_bytes()).expect("write");
                    let out = child.wait_with_output().expect("z3 output");
                    String::from_utf8_lossy(&out.stdout).into_owned()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("z3 thread")).collect()
    });
    let text = outputs.concat();
    // A check-sat cut short by `-t` may print a `canceled` error besides its `unknown`.
    let z3_status: Vec<&str> = text.lines().filter(|l| !(l.starts_with("(error") && l.contains("canceled"))).collect();
    assert_eq!(z3_status.len(), 4 * scripts.len(), "{text}");
    let z3_time = started.elapsed();
    let started = std::time::Instant::now();
    let (mut decided, mut total, mut ours_unknown) = (0, 0, 0);
    for (i, script) in scripts.iter().enumerate() {
        let config = Config { tick_limit: Some(100_000_000), ..Config::default() };
        let (_, results) = sat_smt::smtlib::run_script(script, config).expect("sat-smt runs the script");
        assert_eq!(results.len(), 4);
        for (k, (r, want)) in results.iter().zip(&z3_status[4 * i..4 * i + 4]).enumerate() {
            total += 1;
            let got = match r {
                SolveResult::Sat(_) => "sat",
                SolveResult::Unsat(_) => "unsat",
                SolveResult::Unknown(_) => "unknown",
            };
            ours_unknown += usize::from(got == "unknown");
            if *want == "unknown" || got == "unknown" {
                continue;
            }
            assert_eq!(got, *want, "script {i}, check {k} disagrees with z3:\n{script}");
            decided += 1;
        }
    }
    eprintln!(
        "sat-smt agrees with z3 on {decided}/{total} wide-arithmetic checks with scopes \
         ({ours_unknown} sat-smt unknowns; z3 {z3_time:?}, sat-smt {:?})",
        started.elapsed()
    );
    // Z3 gives up on more of these than sat-smt (its 2 s timeouts): bound sat-smt's own
    // unknowns, and require most checks to be compared.
    assert!(ours_unknown * 20 <= total, "{ours_unknown} sat-smt unknowns of {total}");
    assert!(decided * 4 >= total * 3);
}

/// Static index disequalities (which skip read-over-write lemmas) hold at every point.
#[test]
fn static_index_disequalities_hold_concretely() {
    let mut t = sat_smt::Terms::new();
    let y = t.declare_bv("y", 4);
    // `y + inner` (4 bits), or `zext(y + inner) + outer` (8 bits) for `Some(outer)`.
    let mut shapes: Vec<(Term, u64, Option<u64>)> = Vec::new();
    for inner in [0u64, 1, 3, 8, 15] {
        let c = t.bv_u64(inner, 4);
        let sum = t.bvadd(y, c);
        shapes.push((sum, inner, None));
        let wide = t.zext(sum, 4);
        for outer in [0u64, 1, 2, 15, 16, 17, 255] {
            let d = t.bv_u64(outer, 8);
            shapes.push((t.bvadd(wide, d), inner, Some(outer)));
        }
    }
    let value = |inner: u64, outer: Option<u64>, y: u64| match outer {
        None => (y + inner) % 16,
        Some(outer) => ((y + inner) % 16 + outer) % 256,
    };
    let mut proved = 0;
    for &(a, ia, oa) in &shapes {
        for &(b, ib, ob) in &shapes {
            if oa.is_some() != ob.is_some() || !t.indices_differ(a, b) {
                continue;
            }
            proved += 1;
            for v in 0..16 {
                assert_ne!(value(ia, oa, v), value(ib, ob, v), "claimed distinct indices coincide at y = {v}");
            }
        }
    }
    assert!(proved > 100, "only {proved} pairs decided");
}

#[test]
fn offset_differences_through_deep_ite_chains_give_up_early() {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 8);
    let one = s.bv_u64(1, 8);
    let mut a = s.bvadd(x, one);
    for k in 0..100_000 {
        let c = s.declare_bool(&format!("c{k}"));
        a = s.ite(c, a, x);
    }
    let gap = s.bvsub(a, x);
    assert!(s.bv_value(gap).is_none());
}

#[test]
fn certified_rom_reads_beyond_the_domain_limit_cover_the_table() {
    // A one-byte table at the top of the address space read at a 64-bit address whose
    // domain is unbounded: the eager encoding needs only the table's addresses.
    let build = |expected: u64| {
        let mut s = Solver::with_config(Config { exhaustive_limit: 0, ..Config::default() });
        let rom = s.add_rom(RomTable::new(u64::MAX, vec![1u8]));
        let a = s.declare_bv("a", 64);
        let read = s.rom_read(rom, a, 1, Endian::Little);
        let want = s.bv_u64(expected, 8);
        let same = s.eq(read, want);
        s.assert(same);
        (s, a)
    };
    for (expected, sat) in [(1, true), (0, true), (2, false)] {
        let (mut s, a) = build(expected);
        let cert = s.certified_cnf(1 << 16).expect("eager encoding");
        let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::baseline());
        cdcl.add_cnf(cert.cnf());
        let status = cdcl.solve();
        assert_eq!(status == sat_types::Status::Sat, sat, "{expected}: {status:?}");
        if sat {
            let bits: Vec<bool> = (0..cert.cnf().num_vars())
                .map(|k| cdcl.model_value(sat_types::Var::from_index(k).positive()) == Some(true))
                .collect();
            let model = s.certified_model(&cert, &bits).expect("validated model");
            let at = model.eval_bv(&s, a).expect("address value");
            assert_eq!(at.to_u64() == Some(u64::MAX), expected == 1, "{at:?}");
        }
    }
}

/// One random check about the algebraic rewrites and lemmas: products of masked
/// values or-ed with constants (disjoint or overlapping), of zero-extended sums
/// (carry-free or not), and quotient/remainder identities with zero or sign extensions
/// against division terms, under complete or partial premises.
fn algebra_check(rng: &mut Rng) -> String {
    let hex = |v: u64, w: u32| format!("(_ bv{} {w})", v & ((1u64 << w) - 1));
    match rng.below(3) {
        0 => {
            let shift = 1 + rng.below(8) as u32;
            let mask = (u32::MAX << shift) as u64;
            let overlap = u32::from(rng.chance(0.3));
            let c = rng.below(1 << (shift + overlap));
            let masked = format!("(bvand x {})", hex(mask, 32));
            let lhs = format!("(bvmul (bvor {masked} {}) y)", hex(c, 32));
            let rhs = format!("(bvadd (bvmul {masked} y) (bvmul y {}))", hex(c, 32));
            let extra =
                if rng.bool() { format!("(= ((_ extract 7 0) y) {})", hex(rng.below(256), 8)) } else { "true".into() };
            format!("(assert (and {extra} (distinct {lhs} {rhs})))")
        }
        1 => {
            // Up to 16 bits wide: the widest sums can carry out of their 16 bits.
            let narrow = 4 + rng.below(13) as u32;
            let c = rng.below(1 << narrow);
            let sum =
                format!("(bvadd ((_ zero_extend {}) ((_ extract {} 0) x)) {})", 16 - narrow, narrow - 1, hex(c, 16));
            let lhs = format!("(bvmul ((_ zero_extend 16) {sum}) y)");
            let base = format!("((_ zero_extend {}) ((_ extract {} 0) x))", 32 - narrow, narrow - 1);
            let rhs = format!("(bvadd (bvmul {base} y) (bvmul y {}))", hex(c, 32));
            format!("(assert (distinct {lhs} {rhs}))")
        }
        _ => {
            let signed = rng.bool();
            let ext = |v: &str| {
                if signed { format!("((_ sign_extend 32) {v})") } else { format!("((_ zero_extend 32) {v})") }
            };
            let identity = format!("(= (bvadd (bvmul {} {}) {}) {})", ext("q"), ext("d"), ext("r"), ext("n"));
            let magnitude = |v: &str| format!("(ite (bvslt {v} (_ bv0 32)) (bvneg {v}) {v})");
            let bounded =
                if signed { format!("(bvult {} {})", magnitude("r"), magnitude("d")) } else { "(bvult r d)".into() };
            let sign = "(or (= r (_ bv0 32)) (= (bvslt r (_ bv0 32)) (bvslt n (_ bv0 32))))";
            let premise: Vec<&str> =
                ["(distinct d (_ bv0 32))", bounded.as_str(), sign].into_iter().filter(|_| rng.chance(0.8)).collect();
            let (div, rem) = if signed { ("bvsdiv", "bvsrem") } else { ("bvudiv", "bvurem") };
            let goal = match rng.below(3) {
                0 => format!("(distinct q ({div} n d))"),
                1 => format!("(distinct r ({rem} n d))"),
                _ => format!("(not (and (= q ({div} n d)) (= r ({rem} n d))))"),
            };
            let pin = if rng.bool() { format!("(= d {})", hex(rng.below(1 << 32), 32)) } else { "true".into() };
            format!("(assert (and {identity} {} {goal} {pin}))", premise.join(" "))
        }
    }
}

/// The distributed products and Euclidean uniqueness lemmas against Z3: every check of
/// random scripts built from [`algebra_check`].
#[test]
#[ignore = "needs the z3 executable (or SAT_SMT_Z3)"]
fn random_offset_products_and_euclidean_identities_agree_with_z3() {
    let cases = z3_cases();
    let mut rng = Rng::new(0x0e0c_11d0);
    let scripts: Vec<String> = (0..cases)
        .map(|_| {
            let mut script = String::from("(set-logic QF_BV)\n");
            for v in ["x", "y", "q", "d", "r", "n"] {
                script.push_str(&format!("(declare-const {v} (_ BitVec 32))\n"));
            }
            script.push_str(&format!("{}\n(check-sat)\n", algebra_check(&mut rng)));
            script
        })
        .collect();
    compare_algebra_with_z3(&scripts);
}

fn z3_cases() -> usize {
    std::env::var("SAT_SMT_Z3_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(150)
}

/// Check independently expanded products against products of nested branch updates.
/// The narrow inputs keep counterexamples and exact equivalences cheap to decide,
/// while the product and its offsets exercise both sides of the 64-bit domain limit.
#[test]
#[ignore = "needs the z3 executable (or SAT_SMT_Z3)"]
fn random_nested_ite_products_agree_with_z3() {
    let mut rng = Rng::new(0x6465_c71e);
    let scripts: Vec<_> = (0..z3_cases())
        .map(|_| {
            let w = [64, 65, 96, 129][rng.below(4) as usize];
            let n = 6 + rng.below(5);
            let narrow = |v: u64| format!("(_ bv{v} {n})");
            let wide = |v: u64| format!("(_ bv{v} {w})");
            let kind = rng.below(6);
            let ext = if kind == 4 { "sign_extend" } else { "zero_extend" };
            let extend = |v: &str| format!("((_ {ext} {}) {v})", w - n);
            let base = if kind == 2 { format!("(bvand x {})", narrow((1 << (n - 2)) - 1)) } else { "x".into() };
            let op = if kind <= 1 { "bvor" } else { "bvadd" };
            let a = 1 << rng.below(if kind == 0 { 2 } else { n });
            let b = 1 << rng.below(if kind == 0 { 2 } else { n });
            let k = rng.below(if kind == 0 { 4 } else { 1 << n });
            let tree = |a: &str, b: &str, k: &str, z: &str| format!("(ite c (ite d {a} {b}) (ite e {k} {z}))");
            let with_base = |v| format!("({op} {base} {})", narrow(v));
            let lhs = if kind == 5 {
                tree(&wide(a), &wide(b), &wide(k), &wide(0))
            } else {
                extend(&tree(&with_base(a), &with_base(b), &with_base(k), &base))
            };
            let addend = |v| format!("(bvmul {} y)", wide(v));
            let delta_product = tree(&addend(a), &addend(b), &addend(k), &wide(0));
            let rhs =
                if kind == 5 { delta_product } else { format!("(bvadd (bvmul {} y) {delta_product})", extend(&base)) };
            let rhs = if rng.chance(0.15) { format!("(bvxor {rhs} {})", wide(1)) } else { rhs };
            let known_bits =
                if kind == 0 { format!("(assert (= (bvand x {}) {}))", narrow(3), narrow(0)) } else { String::new() };
            format!(
                "(set-logic QF_BV)\n(declare-const x (_ BitVec {n}))\n(declare-const y0 (_ BitVec 2))\n\
                 (declare-const c Bool) (declare-const d Bool) (declare-const e Bool)\n\
                 (define-fun y () (_ BitVec {w}) ((_ zero_extend {}) y0))\n{known_bits}\n\
                 (assert (distinct (bvmul {lhs} y) {rhs}))\n(check-sat)\n",
                w - 2
            )
        })
        .collect();
    compare_algebra_with_z3(&scripts);
}

#[test]
#[ignore = "needs the z3 executable (or SAT_SMT_Z3)"]
fn random_sum_anchors_with_nested_comparisons_agree_with_z3() {
    let mut rng = Rng::new(0xb2b8_160f);
    let scripts: Vec<_> = (0..z3_cases())
        .map(|_| {
            let w = 2 + rng.below(11);
            let nonzero = (1 << w) - 1;
            let k = 1 + rng.below(nonzero);
            let other = 1 + (k + rng.below(nonzero - 1)) % nonzero;
            let test = if rng.bool() { "t" } else { "(not t)" };
            let (yes, no) = if rng.bool() { (k, other) } else { (other, k) };
            format!(
                "(set-logic QF_BV)\n(declare-const n (_ BitVec {w}))\n(declare-const x (_ BitVec {w}))\n\
                 (define-fun t () Bool (= n (bvadd x (_ bv{k} {w}))))\n\
                 (assert (= n (bvadd x (ite {test} (_ bv{yes} {w}) (_ bv{no} {w})))))\n(check-sat)\n"
            )
        })
        .collect();
    compare_algebra_with_z3(&scripts);
}

fn compare_algebra_with_z3(scripts: &[String]) {
    use std::io::Write as _;
    let z3 = std::env::var("SAT_SMT_Z3").unwrap_or_else(|_| "z3".into());
    let chunks: Vec<String> = scripts
        .chunks(scripts.len().div_ceil(8).max(1))
        .map(|c| c.iter().map(|s| format!("{s}(reset)\n")).collect())
        .collect();
    let outputs: Vec<String> = std::thread::scope(|scope| {
        let handles: Vec<_> = chunks
            .iter()
            .map(|chunk| {
                let z3 = &z3;
                scope.spawn(move || {
                    let mut child = std::process::Command::new(z3)
                        .args(["-in", "-smt2", "-t:2000"])
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::piped())
                        .spawn()
                        .expect("start z3");
                    child.stdin.take().expect("stdin").write_all(chunk.as_bytes()).expect("write");
                    let out = child.wait_with_output().expect("z3 output");
                    String::from_utf8_lossy(&out.stdout).into_owned()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("z3 thread")).collect()
    });
    let text = outputs.concat();
    let z3_status: Vec<&str> = text.lines().filter(|l| !(l.starts_with("(error") && l.contains("canceled"))).collect();
    assert_eq!(z3_status.len(), scripts.len(), "{text}");
    let (mut decided, mut ours_unknown, mut z3_unknown, mut sat) = (0, 0, 0, 0);
    for (i, (script, want)) in scripts.iter().zip(&z3_status).enumerate() {
        let config = Config { tick_limit: Some(100_000_000), ..Config::default() };
        let (_, results) = sat_smt::smtlib::run_script(script, config).expect("sat-smt runs the script");
        let got = match &results[0] {
            SolveResult::Sat(_) => "sat",
            SolveResult::Unsat(_) => "unsat",
            SolveResult::Unknown(_) => "unknown",
        };
        ours_unknown += usize::from(got == "unknown");
        z3_unknown += usize::from(*want == "unknown");
        if *want == "unknown" || got == "unknown" {
            continue;
        }
        assert_eq!(got, *want, "script {i} disagrees with z3:\n{script}");
        decided += 1;
        sat += usize::from(got == "sat");
    }
    eprintln!(
        "sat-smt agrees with z3 on {decided}/{} algebra checks ({sat} sat; {ours_unknown} sat-smt unknowns; {z3_unknown} Z3 unknowns)",
        scripts.len()
    );
    assert!(decided * 4 >= scripts.len() * 3, "{decided} of {} decided", scripts.len());
    assert!(sat > 0 && sat < decided, "both answers occur: {sat} of {decided}");
}
