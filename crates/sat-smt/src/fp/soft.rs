//! Layer 1: an exact IEEE-754 evaluator over integers.
//!
//! A finite value is `mag * 2^exp` for an integer `mag` ([`BvVal`] of any width) and an
//! integer `exp`. Every rounded operation computes its exact result (or the result with
//! a sticky bit below its last kept digit, which decides rounding the same way) and
//! rounds it once with [`round`], after any gradual underflow. NaN results are the
//! canonical NaN.

use std::cmp::Ordering;

use super::{Format, Rounded, RoundingMode};
use crate::bv::BvVal;

/// IEEE exception flags of one operation. Underflow is `inexact` and tiny, with
/// tininess detected before or after rounding.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub invalid: bool,
    pub divzero: bool,
    pub overflow: bool,
    pub inexact: bool,
    pub tiny_before: bool,
    pub tiny_after: bool,
}

impl Flags {
    const INVALID: Flags =
        Flags { invalid: true, divzero: false, overflow: false, inexact: false, tiny_before: false, tiny_after: false };

    /// `invalid divzero overflow underflow inexact`, bit 4 to bit 0.
    pub fn bits(self, after: bool) -> u64 {
        let tiny = if after { self.tiny_after } else { self.tiny_before };
        u64::from(self.invalid) << 4
            | u64::from(self.divzero) << 3
            | u64::from(self.overflow) << 2
            | u64::from(self.inexact && tiny) << 1
            | u64::from(self.inexact)
    }
}

/// What an encoding denotes, apart from its sign.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Class {
    Nan,
    Inf,
    Zero,
    /// `mag * 2^exp` with `mag > 0`.
    Finite {
        mag: BvVal,
        exp: i64,
    },
}

/// The sign and class of an encoding of format `f`.
pub fn classify(f: Format, bits: &BvVal) -> (bool, Class) {
    let p = f.frac_bits();
    let sign = bits.bit(f.sign_bit());
    let field = bits.extract(f.sign_bit() - 1, p).low_u64();
    let frac = bits.extract(p - 1, 0);
    let class = if field == f.max_field() {
        if frac.is_zero() { Class::Inf } else { Class::Nan }
    } else if field == 0 {
        if frac.is_zero() { Class::Zero } else { Class::Finite { mag: frac, exp: f.emin() - i64::from(p) } }
    } else {
        let mag = BvVal::from_u64(1, 1).concat(&frac);
        Class::Finite { mag, exp: field as i64 - f.bias() - i64::from(p) }
    };
    (sign, class)
}

pub fn is_nan(f: Format, bits: &BvVal) -> bool {
    classify(f, bits).1 == Class::Nan
}

/// The encoding with any NaN replaced by the canonical NaN.
pub fn canon(f: Format, bits: &BvVal) -> BvVal {
    if is_nan(f, bits) { f.nan() } else { bits.clone() }
}

/// Structural equality of SMT-LIB2 values: equal encodings, or both NaN.
pub fn same(f: Format, a: &BvVal, b: &BvVal) -> bool {
    canon(f, a) == canon(f, b)
}

// ----------------------------------------------------------------------
// Unbounded naturals on `BvVal`

fn bitlen(v: &BvVal) -> u32 {
    v.width() - v.leading_zeros()
}

fn nat(v: u64) -> BvVal {
    BvVal::from_u64(v, 64)
}

/// `v` in its least width (at least one bit) plus `extra` bits.
fn fit(v: &BvVal, extra: u32) -> BvVal {
    v.resize(bitlen(v).max(1) + extra)
}

fn shl(v: &BvVal, k: u32) -> BvVal {
    fit(v, k).shl_const(k)
}

fn add(a: &BvVal, b: &BvVal) -> BvVal {
    let w = bitlen(a).max(bitlen(b)).max(1) + 1;
    a.resize(w).add(&b.resize(w))
}

/// `a - b` for `a >= b`.
fn sub(a: &BvVal, b: &BvVal) -> BvVal {
    let w = bitlen(a).max(bitlen(b)).max(1);
    a.resize(w).sub(&b.resize(w))
}

fn mul(a: &BvVal, b: &BvVal) -> BvVal {
    let w = (bitlen(a) + bitlen(b)).max(1);
    a.resize(w).mul(&b.resize(w))
}

fn cmp(a: &BvVal, b: &BvVal) -> Ordering {
    let w = bitlen(a).max(bitlen(b)).max(1);
    a.resize(w).cmp_unsigned(&b.resize(w))
}

fn divrem(a: &BvVal, b: &BvVal) -> (BvVal, BvVal) {
    let w = bitlen(a).max(bitlen(b)).max(1);
    a.resize(w).udivrem(&b.resize(w))
}

/// `v >> k` and whether any shifted-out bit was set.
fn shr_sticky(v: &BvVal, k: u64) -> (BvVal, bool) {
    if k == 0 {
        return (v.clone(), false);
    }
    if k >= u64::from(bitlen(v)) {
        return (nat(0), !v.is_zero());
    }
    let k = k as u32;
    let lost = !v.extract(k - 1, 0).is_zero();
    (v.lshr_const(k), lost)
}

/// The integer square root of `v` and whether it is inexact.
fn isqrt(v: &BvVal) -> (BvVal, bool) {
    let n = bitlen(v);
    if n == 0 {
        return (nat(0), false);
    }
    let w = n + 2;
    let mut num = v.resize(w);
    let mut res = BvVal::zero(w);
    let mut bit = BvVal::from_u64(1, w).shl_const((n - 1) & !1);
    while !bit.is_zero() {
        let trial = res.add(&bit);
        if num.cmp_unsigned(&trial) != Ordering::Less {
            num = num.sub(&trial);
            res = res.lshr_const(1).add(&bit);
        } else {
            res = res.lshr_const(1);
        }
        bit = bit.lshr_const(2);
    }
    (res, !num.is_zero())
}

// ----------------------------------------------------------------------
// Rounding

/// Whether `rm` rounds a magnitude up, given the kept value's parity, the first dropped
/// bit and whether anything below it is set.
fn increments(rm: RoundingMode, sign: bool, odd: bool, guard: bool, tail: bool) -> bool {
    match rm {
        RoundingMode::Rne => guard && (tail || odd),
        RoundingMode::Rna => guard,
        RoundingMode::Rtp => !sign && (guard || tail),
        RoundingMode::Rtn => sign && (guard || tail),
        RoundingMode::Rtz => false,
    }
}

/// `(mag + sticky) / 2^shift` rounded to an integer, and whether that was inexact. A
/// left shift (`shift <= 0`) is exact and requires `!sticky`.
fn round_integer(mag: &BvVal, shift: i64, sticky: bool, sign: bool, rm: RoundingMode) -> (BvVal, bool) {
    if shift <= 0 {
        debug_assert!(!sticky, "a left shift keeps no sticky bit");
        return (shl(mag, u32::try_from(-shift).expect("bounded left shift")), false);
    }
    let (above, tail) = shr_sticky(mag, (shift - 1) as u64);
    let tail = tail || sticky;
    let guard = above.bit(0);
    let main = if above.width() > 1 { above.lshr_const(1) } else { nat(0) };
    let inc = increments(rm, sign, main.bit(0), guard, tail);
    let rounded = if inc { add(&main, &nat(1)) } else { main };
    (rounded, guard || tail)
}

/// The encoding of `(-1)^sign * (mag + sticky) * 2^exp` rounded into `f`, where a set
/// `sticky` means a nonzero fraction of one unit of `mag`'s last bit. A nonzero result
/// keeps `mag > 0`.
pub fn round(f: Format, rm: RoundingMode, sign: bool, mag: &BvVal, exp: i64, sticky: bool) -> (BvVal, Flags) {
    if mag.is_zero() {
        debug_assert!(!sticky, "a sticky fraction needs a leading bit");
        return (f.zero(sign), Flags::default());
    }
    let p = i64::from(f.sb);
    let top = i64::from(bitlen(mag)) - 1 + exp;
    let (emin, emax) = (f.emin(), f.bias());
    let mut exponent = top.max(emin);
    let (mut sig, inexact) = round_integer(mag, exponent - (p - 1) - exp, sticky, sign, rm);
    if i64::from(bitlen(&sig)) > p {
        sig = sig.lshr_const(1);
        exponent += 1;
    }
    if exponent > emax {
        let infinite = match rm {
            RoundingMode::Rne | RoundingMode::Rna => true,
            RoundingMode::Rtz => false,
            RoundingMode::Rtp => !sign,
            RoundingMode::Rtn => sign,
        };
        let bits = if infinite { f.inf(sign) } else { f.max_finite(sign) };
        return (bits, Flags { overflow: true, inexact: true, ..Flags::default() });
    }
    let subnormal = i64::from(bitlen(&sig)) < p;
    let tiny_before = top < emin;
    // Tininess after rounding: rounded to `sb` bits with an unbounded exponent, the
    // result is below the least normal magnitude.
    let tiny_after = tiny_before
        && (subnormal
            || top < emin - 1
            || i64::from(bitlen(&round_integer(mag, top - (p - 1) - exp, sticky, sign, rm).0)) <= p);
    let field = if subnormal { 0 } else { (exponent + f.bias()) as u64 };
    let bits = f.pack(sign, field, &sig.resize(f.frac_bits().max(bitlen(&sig))));
    (bits, Flags { inexact, tiny_before, tiny_after, ..Flags::default() })
}

// ----------------------------------------------------------------------
// Exact sums

/// A signed term `(-1)^sign * mag * 2^exp` with `mag > 0`.
#[derive(Clone)]
struct Signed {
    sign: bool,
    mag: BvVal,
    exp: i64,
}

impl Signed {
    fn top(&self) -> i64 {
        i64::from(bitlen(&self.mag)) - 1 + self.exp
    }
}

/// `a + b` exactly, or with a sticky fraction when one term is far below the other;
/// `None` when they cancel.
fn exact_sum(sb: u32, a: Signed, b: Signed) -> Option<(Signed, bool)> {
    let (big, small) = if a.top() >= b.top() { (a, b) } else { (b, a) };
    // Keep sb + 3 extra bits below the larger term: a smaller term entirely below half a
    // unit of the last of them only decides which side of a unit the sum falls on.
    let extra = i64::from(sb) + 3;
    if small.top() < big.exp - extra - 1 {
        let shifted = shl(&big.mag, sb + 3);
        let mag = if big.sign == small.sign { shifted } else { sub(&shifted, &nat(1)) };
        return Some((Signed { sign: big.sign, mag, exp: big.exp - extra }, true));
    }
    let low = big.exp.min(small.exp);
    let align = |t: &Signed| shl(&t.mag, u32::try_from(t.exp - low).expect("aligned terms are close"));
    let (x, y) = (align(&big), align(&small));
    if big.sign == small.sign {
        return Some((Signed { sign: big.sign, mag: add(&x, &y), exp: low }, false));
    }
    match cmp(&x, &y) {
        Ordering::Greater => Some((Signed { sign: big.sign, mag: sub(&x, &y), exp: low }, false)),
        Ordering::Less => Some((Signed { sign: small.sign, mag: sub(&y, &x), exp: low }, false)),
        Ordering::Equal => None,
    }
}

/// The sign of an exact zero sum of operands with signs `a` and `b`.
fn zero_sum_sign(rm: RoundingMode, a: bool, b: bool) -> bool {
    if a == b { a } else { rm == RoundingMode::Rtn }
}

fn finite(sign: bool, class: &Class) -> Option<Signed> {
    match class {
        Class::Finite { mag, exp } => Some(Signed { sign, mag: mag.clone(), exp: *exp }),
        Class::Nan | Class::Inf | Class::Zero => None,
    }
}

// ----------------------------------------------------------------------
// Rounded operations

/// The result and flags of a rounded operation; `args` are the rounding mode's
/// operands (floating-point encodings of format `f`, or the integer of a conversion
/// from a bit-vector). `f` is the operand format (the result format for `FromSbv` and
/// `FromUbv`, whose operand is an integer).
pub fn rounded(op: Rounded, f: Format, rm: RoundingMode, args: &[&BvVal]) -> (BvVal, Flags) {
    match op {
        Rounded::Add => add_op(f, rm, args[0], args[1], false),
        Rounded::Sub => add_op(f, rm, args[0], args[1], true),
        Rounded::Mul => mul_op(f, rm, args[0], args[1]),
        Rounded::Div => div_op(f, rm, args[0], args[1]),
        Rounded::Fma => fma_op(f, rm, args[0], args[1], args[2]),
        Rounded::Sqrt => sqrt_op(f, rm, args[0]),
        Rounded::ToFp(to) => to_fp(f, to, rm, args[0]),
        Rounded::FromSbv(to) => from_int(to, rm, args[0], true),
        Rounded::FromUbv(to) => from_int(to, rm, args[0], false),
    }
}

fn nan(f: Format) -> (BvVal, Flags) {
    (f.nan(), Flags::default())
}

fn invalid(f: Format) -> (BvVal, Flags) {
    (f.nan(), Flags::INVALID)
}

fn exact(bits: BvVal) -> (BvVal, Flags) {
    (bits, Flags::default())
}

fn add_op(f: Format, rm: RoundingMode, x: &BvVal, y: &BvVal, negate: bool) -> (BvVal, Flags) {
    let (sx, cx) = classify(f, x);
    let (sy, cy) = classify(f, y);
    let sy = sy != negate;
    match (&cx, &cy) {
        (Class::Nan, _) | (_, Class::Nan) => nan(f),
        (Class::Inf, Class::Inf) if sx != sy => invalid(f),
        (Class::Inf, _) => exact(f.inf(sx)),
        (_, Class::Inf) => exact(f.inf(sy)),
        (Class::Zero, Class::Zero) => exact(f.zero(zero_sum_sign(rm, sx, sy))),
        (Class::Zero, Class::Finite { .. }) => exact(neg_if(f, y, negate)),
        (Class::Finite { .. }, Class::Zero) => exact(x.clone()),
        (Class::Finite { .. }, Class::Finite { .. }) => {
            let (a, b) = (finite(sx, &cx).expect("finite"), finite(sy, &cy).expect("finite"));
            match exact_sum(f.sb, a, b) {
                Some((s, sticky)) => round(f, rm, s.sign, &s.mag, s.exp, sticky),
                None => exact(f.zero(rm == RoundingMode::Rtn)),
            }
        }
    }
}

fn neg_if(f: Format, bits: &BvVal, negate: bool) -> BvVal {
    if negate { neg(f, bits) } else { bits.clone() }
}

fn mul_op(f: Format, rm: RoundingMode, x: &BvVal, y: &BvVal) -> (BvVal, Flags) {
    let (sx, cx) = classify(f, x);
    let (sy, cy) = classify(f, y);
    let sign = sx != sy;
    match (&cx, &cy) {
        (Class::Nan, _) | (_, Class::Nan) => nan(f),
        (Class::Inf, Class::Zero) | (Class::Zero, Class::Inf) => invalid(f),
        (Class::Inf, _) | (_, Class::Inf) => exact(f.inf(sign)),
        (Class::Zero, _) | (_, Class::Zero) => exact(f.zero(sign)),
        (Class::Finite { mag: mx, exp: ex }, Class::Finite { mag: my, exp: ey }) => {
            round(f, rm, sign, &mul(mx, my), ex + ey, false)
        }
    }
}

fn div_op(f: Format, rm: RoundingMode, x: &BvVal, y: &BvVal) -> (BvVal, Flags) {
    let (sx, cx) = classify(f, x);
    let (sy, cy) = classify(f, y);
    let sign = sx != sy;
    match (&cx, &cy) {
        (Class::Nan, _) | (_, Class::Nan) => nan(f),
        (Class::Inf, Class::Inf) | (Class::Zero, Class::Zero) => invalid(f),
        (Class::Inf, _) => exact(f.inf(sign)),
        (_, Class::Inf) | (Class::Zero, _) => exact(f.zero(sign)),
        (Class::Finite { .. }, Class::Zero) => (f.inf(sign), Flags { divzero: true, ..Flags::default() }),
        (Class::Finite { mag: mx, exp: ex }, Class::Finite { mag: my, exp: ey }) => {
            // A quotient of at least sb + 2 bits keeps a guard bit; the remainder is sticky.
            let shift = (f.sb + 3 + bitlen(my)).saturating_sub(bitlen(mx));
            let (q, r) = divrem(&shl(mx, shift), my);
            round(f, rm, sign, &q, ex - ey - i64::from(shift), !r.is_zero())
        }
    }
}

fn sqrt_op(f: Format, rm: RoundingMode, x: &BvVal) -> (BvVal, Flags) {
    let (sign, class) = classify(f, x);
    match class {
        Class::Nan => nan(f),
        Class::Zero => exact(x.clone()),
        Class::Inf | Class::Finite { .. } if sign => invalid(f),
        Class::Inf => exact(f.inf(false)),
        Class::Finite { mag, exp } => {
            // An even exponent and a root of at least sb + 2 bits.
            let mut shift = (2 * f.sb + 5).saturating_sub(bitlen(&mag));
            if (exp - i64::from(shift)) % 2 != 0 {
                shift += 1;
            }
            let (root, inexact) = isqrt(&shl(&mag, shift));
            round(f, rm, false, &root, (exp - i64::from(shift)) / 2, inexact)
        }
    }
}

fn fma_op(f: Format, rm: RoundingMode, x: &BvVal, y: &BvVal, z: &BvVal) -> (BvVal, Flags) {
    let (sx, cx) = classify(f, x);
    let (sy, cy) = classify(f, y);
    let (sz, cz) = classify(f, z);
    let sp = sx != sy;
    // `0 * inf` is invalid even when the addend is NaN (IEEE leaves that choice open).
    if matches!((&cx, &cy), (Class::Inf, Class::Zero) | (Class::Zero, Class::Inf)) {
        return invalid(f);
    }
    if cx == Class::Nan || cy == Class::Nan || cz == Class::Nan {
        return nan(f);
    }
    let product_inf = cx == Class::Inf || cy == Class::Inf;
    match (product_inf, &cz) {
        (true, Class::Inf) if sp != sz => return invalid(f),
        (true, _) => return exact(f.inf(sp)),
        (false, Class::Inf) => return exact(f.inf(sz)),
        _ => {}
    }
    let product = match (finite(sx, &cx), finite(sy, &cy)) {
        (Some(a), Some(b)) => Some(Signed { sign: sp, mag: mul(&a.mag, &b.mag), exp: a.exp + b.exp }),
        _ => None,
    };
    match (product, finite(sz, &cz)) {
        (None, None) => exact(f.zero(zero_sum_sign(rm, sp, sz))),
        (None, Some(_)) => exact(z.clone()),
        (Some(p), None) => round(f, rm, p.sign, &p.mag, p.exp, false),
        (Some(p), Some(c)) => match exact_sum(f.sb, p, c) {
            Some((s, sticky)) => round(f, rm, s.sign, &s.mag, s.exp, sticky),
            None => exact(f.zero(rm == RoundingMode::Rtn)),
        },
    }
}

fn to_fp(from: Format, to: Format, rm: RoundingMode, x: &BvVal) -> (BvVal, Flags) {
    let (sign, class) = classify(from, x);
    match class {
        Class::Nan => nan(to),
        Class::Inf => exact(to.inf(sign)),
        Class::Zero => exact(to.zero(sign)),
        Class::Finite { mag, exp } => round(to, rm, sign, &mag, exp, false),
    }
}

fn from_int(to: Format, rm: RoundingMode, v: &BvVal, signed: bool) -> (BvVal, Flags) {
    let negative = signed && v.msb();
    // Negation at the input's width is the magnitude as an unsigned number, the least
    // signed value included.
    let mag = if negative { v.neg() } else { v.clone() };
    round(to, rm, negative, &mag, 0, false)
}

// ----------------------------------------------------------------------
// Unrounded operations

pub fn abs(f: Format, x: &BvVal) -> BvVal {
    if is_nan(f, x) { f.nan() } else { x.extract(f.sign_bit() - 1, 0).zero_extend(1) }
}

pub fn neg(f: Format, x: &BvVal) -> BvVal {
    if is_nan(f, x) { f.nan() } else { x.xor(&BvVal::from_u64(1, f.width()).shl_const(f.sign_bit())) }
}

/// `x` rounded to an integral value in its format.
pub fn round_to_integral(f: Format, rm: RoundingMode, x: &BvVal) -> BvVal {
    let (sign, class) = classify(f, x);
    match class {
        Class::Nan => f.nan(),
        Class::Inf | Class::Zero => x.clone(),
        Class::Finite { exp, .. } if exp >= 0 => x.clone(),
        Class::Finite { mag, exp } => {
            let (n, _) = round_integer(&mag, -exp, false, sign, rm);
            round(f, rm, sign, &n, 0, false).0
        }
    }
}

/// `x` rounded to a `w`-bit integer (two's complement when `signed`), or `None` when
/// that is NaN, infinite or out of range (SMT-LIB2 leaves the result unspecified).
pub fn to_int(f: Format, rm: RoundingMode, x: &BvVal, w: u32, signed: bool) -> Option<BvVal> {
    let (sign, class) = classify(f, x);
    let n = match class {
        Class::Nan | Class::Inf => return None,
        Class::Zero => return Some(BvVal::zero(w)),
        Class::Finite { mag, exp } if exp >= 0 => {
            // Every representable integer has at most `w` bits.
            if i64::from(bitlen(&mag)) + exp > i64::from(w) {
                return None;
            }
            shl(&mag, exp as u32)
        }
        Class::Finite { mag, exp } => round_integer(&mag, -exp, false, sign, rm).0,
    };
    if n.is_zero() {
        return Some(BvVal::zero(w));
    }
    let limit_bits = if signed { w - 1 } else { w };
    let fits = match (signed, sign) {
        (false, true) => false,
        (false, false) | (true, false) => bitlen(&n) <= limit_bits,
        // -2^(w-1) is the least signed value.
        (true, true) => bitlen(&n) <= limit_bits || (bitlen(&n) == w && n.power_of_two() == Some(w - 1)),
    };
    if !fits {
        return None;
    }
    let value = n.resize(w);
    Some(if sign { value.neg() } else { value })
}

/// The smaller (`max`: larger) of `x` and `y`, the non-NaN one if one is NaN, or `None`
/// for zeros of opposite signs (unspecified).
pub fn min_max(f: Format, x: &BvVal, y: &BvVal, max: bool) -> Option<BvVal> {
    match (is_nan(f, x), is_nan(f, y)) {
        (true, true) => return Some(f.nan()),
        (true, false) => return Some(y.clone()),
        (false, true) => return Some(x.clone()),
        (false, false) => {}
    }
    if is_zero(f, x) && is_zero(f, y) && x != y {
        return None;
    }
    let pick_y = if max { lt(f, x, y) } else { lt(f, y, x) };
    Some(if pick_y { y.clone() } else { x.clone() })
}

pub fn is_zero(f: Format, x: &BvVal) -> bool {
    classify(f, x).1 == Class::Zero
}

pub fn is_inf(f: Format, x: &BvVal) -> bool {
    classify(f, x).1 == Class::Inf
}

pub fn is_normal(f: Format, x: &BvVal) -> bool {
    let field = x.extract(f.sign_bit() - 1, f.frac_bits()).low_u64();
    field != 0 && field != f.max_field()
}

pub fn is_subnormal(f: Format, x: &BvVal) -> bool {
    let field = x.extract(f.sign_bit() - 1, f.frac_bits()).low_u64();
    field == 0 && !x.extract(f.frac_bits() - 1, 0).is_zero()
}

pub fn is_negative(f: Format, x: &BvVal) -> bool {
    !is_nan(f, x) && x.bit(f.sign_bit())
}

pub fn is_positive(f: Format, x: &BvVal) -> bool {
    !is_nan(f, x) && !x.bit(f.sign_bit())
}

/// The ordering of two non-NaN values (`-0 == +0`).
fn order(f: Format, x: &BvVal, y: &BvVal) -> Ordering {
    let (sx, sy) = (x.bit(f.sign_bit()), y.bit(f.sign_bit()));
    let (mx, my) = (x.extract(f.sign_bit() - 1, 0), y.extract(f.sign_bit() - 1, 0));
    if mx.is_zero() && my.is_zero() {
        return Ordering::Equal;
    }
    match (sx, sy) {
        (false, false) => mx.cmp_unsigned(&my),
        (true, true) => my.cmp_unsigned(&mx),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
    }
}

pub fn eq(f: Format, x: &BvVal, y: &BvVal) -> bool {
    !is_nan(f, x) && !is_nan(f, y) && order(f, x, y) == Ordering::Equal
}

pub fn lt(f: Format, x: &BvVal, y: &BvVal) -> bool {
    !is_nan(f, x) && !is_nan(f, y) && order(f, x, y) == Ordering::Less
}

pub fn leq(f: Format, x: &BvVal, y: &BvVal) -> bool {
    !is_nan(f, x) && !is_nan(f, y) && order(f, x, y) != Ordering::Greater
}

/// `to_ieee_bv`: the encoding of `x`, with `nan` standing for NaN when it encodes one.
pub fn to_ieee(f: Format, x: &BvVal, nan: &BvVal) -> BvVal {
    match (is_nan(f, x), is_nan(f, nan)) {
        (false, _) => x.clone(),
        (true, true) => nan.clone(),
        (true, false) => f.nan(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f32_bits(v: f32) -> BvVal {
        BvVal::from_u64(u64::from(v.to_bits()), 32)
    }

    fn f64_bits(v: f64) -> BvVal {
        BvVal::from_u64(v.to_bits(), 64)
    }

    #[test]
    fn rounding_boundaries_of_float32() {
        let f = Format::F32;
        let rne = RoundingMode::Rne;
        // 1 + 2^-24 is a tie between 1 and 1 + 2^-23: even keeps 1, away rounds up.
        let (one, tie) = (f32_bits(1.0), f32_bits(2f32.powi(-24)));
        assert_eq!(rounded(Rounded::Add, f, rne, &[&one, &tie]).0, one);
        let up = rounded(Rounded::Add, f, RoundingMode::Rna, &[&one, &tie]);
        assert_eq!(up.0, f32_bits(1.0 + 2f32.powi(-23)));
        assert_eq!(up.1.bits(true), 1, "inexact only");
        // Overflow: RNE to infinity, RTZ to the largest finite value.
        let max = f32_bits(f32::MAX);
        let (inf, flags) = rounded(Rounded::Add, f, rne, &[&max, &max]);
        assert_eq!((inf, flags.bits(true)), (f32_bits(f32::INFINITY), 0b00101));
        assert_eq!(rounded(Rounded::Add, f, RoundingMode::Rtz, &[&max, &max]).0, max);
        // Tininess: the least normal divided by 2 is an exact subnormal (no underflow).
        let least = f32_bits(f32::MIN_POSITIVE);
        let two = f32_bits(2.0);
        let (half, flags) = rounded(Rounded::Div, f, rne, &[&least, &two]);
        assert_eq!((half, flags.bits(false)), (f32_bits(f32::MIN_POSITIVE / 2.0), 0));
        // x - x is +0, except -0 toward negative.
        let x = f32_bits(3.5);
        assert_eq!(rounded(Rounded::Sub, f, rne, &[&x, &x]).0, f32_bits(0.0));
        assert_eq!(rounded(Rounded::Sub, f, RoundingMode::Rtn, &[&x, &x]).0, f32_bits(-0.0));
        // Invalid operations and division by zero.
        let (inf, zero) = (f32_bits(f32::INFINITY), f32_bits(0.0));
        assert_eq!(rounded(Rounded::Sub, f, rne, &[&inf, &inf]), (f.nan(), Flags::INVALID));
        assert_eq!(rounded(Rounded::Div, f, rne, &[&one, &zero]).1.bits(true), 0b01000);
        assert_eq!(rounded(Rounded::Sqrt, f, rne, &[&f32_bits(-1.0)]).0, f.nan());
    }

    /// Tininess after rounding differs from before at the least normal boundary.
    #[test]
    fn tininess_before_and_after_rounding() {
        let f = Format::F32;
        // (2^-126)(1 - 2^-25): below the least normal, but rounds to it at 24 bits.
        let mag = BvVal::from_u64((1 << 25) - 1, 64);
        let (bits, flags) = round(f, RoundingMode::Rne, false, &mag, -126 - 25, false);
        assert_eq!(bits, f32_bits(f32::MIN_POSITIVE));
        assert!(flags.inexact && flags.tiny_before && !flags.tiny_after);
        assert_eq!((flags.bits(false), flags.bits(true)), (0b00011, 0b00001));
    }

    #[test]
    fn integer_conversions_saturate_to_unspecified() {
        let f = Format::F32;
        let rne = RoundingMode::Rne;
        assert_eq!(to_int(f, rne, &f32_bits(255.4), 8, false), Some(BvVal::from_u64(255, 8)));
        assert_eq!(to_int(f, rne, &f32_bits(255.5), 8, false), None);
        assert_eq!(to_int(f, rne, &f32_bits(-0.4), 8, false), Some(BvVal::zero(8)));
        assert_eq!(to_int(f, rne, &f32_bits(-0.6), 8, false), None);
        assert_eq!(to_int(f, rne, &f32_bits(-128.0), 8, true), Some(BvVal::from_u64(0x80, 8)));
        assert_eq!(to_int(f, rne, &f32_bits(-128.6), 8, true), None);
        assert_eq!(to_int(f, rne, &f32_bits(127.4), 8, true), Some(BvVal::from_u64(127, 8)));
        assert_eq!(to_int(f, RoundingMode::Rtp, &f32_bits(127.4), 8, true), None);
        assert_eq!(to_int(f, rne, &f32_bits(f32::NAN), 8, true), None);
        let big = BvVal::from_u64(u64::MAX, 64);
        assert_eq!(rounded(Rounded::FromUbv(f), f, rne, &[&big]).0, f32_bits(u64::MAX as f32));
        assert_eq!(rounded(Rounded::FromSbv(f), f, rne, &[&big]).0, f32_bits(-1.0));
    }

    /// A deterministic xorshift stream biased toward special encodings.
    struct Stream(u64);

    impl Stream {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn f64(&mut self) -> f64 {
            const SPECIAL: [f64; 12] = [
                0.0,
                -0.0,
                1.0,
                -1.0,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NAN,
                f64::MAX,
                f64::MIN_POSITIVE,
                5e-324,
                -5e-324,
                0.5,
            ];
            let r = self.next();
            match r % 8 {
                0 => SPECIAL[(r >> 8) as usize % SPECIAL.len()],
                // Nearby exponents make cancellation and ties likely.
                1..=3 => f64::from_bits((r >> 4) & 0x800f_ffff_ffff_ffff | 0x3ff0_0000_0000_0000),
                // Subnormals and tiny values.
                4 => f64::from_bits((r >> 4) & 0x801f_ffff_ffff_ffff),
                _ => f64::from_bits(r),
            }
        }

        fn f32(&mut self) -> f32 {
            let r = self.next();
            match r % 8 {
                0 => self.f64() as f32,
                1..=3 => f32::from_bits((r >> 8) as u32 & 0x807f_ffff | 0x3f80_0000),
                4 => f32::from_bits((r >> 8) as u32 & 0x80ff_ffff),
                _ => f32::from_bits((r >> 16) as u32),
            }
        }
    }

    fn same32(f: Format, got: &BvVal, want: f32) -> bool {
        same(f, got, &f32_bits(want))
    }

    fn same64(f: Format, got: &BvVal, want: f64) -> bool {
        same(f, got, &f64_bits(want))
    }

    /// Round-to-nearest-even arithmetic matches the host's IEEE hardware bit for bit.
    #[test]
    fn nearest_even_matches_host_arithmetic() {
        let rne = RoundingMode::Rne;
        let mut s = Stream(0x9e37_79b9_7f4a_7c15);
        let f = Format::F32;
        for _ in 0..20_000 {
            let (a, b, c) = (s.f32(), s.f32(), s.f32());
            let (x, y, z) = (f32_bits(a), f32_bits(b), f32_bits(c));
            for (op, want) in [
                (Rounded::Add, a + b),
                (Rounded::Sub, a - b),
                (Rounded::Mul, a * b),
                (Rounded::Div, a / b),
                (Rounded::Fma, a.mul_add(b, c)),
                (Rounded::Sqrt, a.sqrt()),
            ] {
                let got = rounded(op, f, rne, &[&x, &y, &z]).0;
                assert!(same32(f, &got, want), "{op:?} {a:e} {b:e} {c:e}: {got:?} != {want:e}");
            }
            assert!(same32(
                f,
                &rounded(Rounded::ToFp(f), Format::F64, rne, &[&f64_bits(f64::from(a) * 3.0)]).0,
                (f64::from(a) * 3.0) as f32
            ));
            assert!(same64(Format::F64, &rounded(Rounded::ToFp(Format::F64), f, rne, &[&x]).0, f64::from(a)));
            let n = s.next();
            assert!(same32(f, &rounded(Rounded::FromSbv(f), f, rne, &[&BvVal::from_u64(n, 64)]).0, n as i64 as f32));
            assert_eq!(eq(f, &x, &y), a == b);
            assert_eq!(lt(f, &x, &y), a < b);
            assert_eq!(leq(f, &x, &y), a <= b);
            if a.is_finite() && a.abs() < 2e9 {
                let want = a.trunc() as i64 as u64 & 0xffff_ffff;
                assert_eq!(to_int(f, RoundingMode::Rtz, &x, 32, true).map(|v| v.low_u64()), Some(want), "{a:e}");
            }
            let r = round_to_integral(f, rne, &x);
            assert!(same32(f, &r, a.round_ties_even()), "{a:e}");
        }
        let f = Format::F64;
        for _ in 0..20_000 {
            let (a, b, c) = (s.f64(), s.f64(), s.f64());
            let (x, y, z) = (f64_bits(a), f64_bits(b), f64_bits(c));
            for (op, want) in [
                (Rounded::Add, a + b),
                (Rounded::Sub, a - b),
                (Rounded::Mul, a * b),
                (Rounded::Div, a / b),
                (Rounded::Fma, a.mul_add(b, c)),
                (Rounded::Sqrt, a.sqrt()),
            ] {
                let got = rounded(op, f, rne, &[&x, &y, &z]).0;
                assert!(same64(f, &got, want), "{op:?} {a:e} {b:e} {c:e}: {got:?} != {want:e}");
            }
        }
    }

    /// Directed modes bracket the exact result: `RTN <= RNE, RNA <= RTP`, equal exactly
    /// when the result is exact, adjacent otherwise, and `RTZ` is the one toward zero.
    #[test]
    fn directed_modes_bracket_the_exact_result() {
        let f = Format::F32;
        let mut s = Stream(0x2545_f491_4f6c_dd1d);
        let next_up = |bits: &BvVal| {
            let v = f32::from_bits(bits.low_u64() as u32);
            if v == 0.0 {
                f32::from_bits(1)
            } else if v > 0.0 {
                f32::from_bits(v.to_bits() + 1)
            } else {
                f32::from_bits(v.to_bits() - 1)
            }
        };
        for _ in 0..20_000 {
            let (x, y, z) = (f32_bits(s.f32()), f32_bits(s.f32()), f32_bits(s.f32()));
            for op in [Rounded::Add, Rounded::Mul, Rounded::Div, Rounded::Fma, Rounded::Sqrt] {
                let r = |rm| rounded(op, f, rm, &[&x, &y, &z]);
                let ((down, fd), (up, fu)) = (r(RoundingMode::Rtn), r(RoundingMode::Rtp));
                let (near, away, zero) = (r(RoundingMode::Rne).0, r(RoundingMode::Rna).0, r(RoundingMode::Rtz).0);
                if is_nan(f, &down) {
                    assert!([&up, &near, &away, &zero].iter().all(|v| is_nan(f, v)));
                    continue;
                }
                assert_eq!(fd.inexact, fu.inexact, "{op:?}");
                let (lo, hi) = (f32::from_bits(down.low_u64() as u32), f32::from_bits(up.low_u64() as u32));
                if !fd.inexact {
                    assert!(lo == hi, "{op:?} exact {lo:e} {hi:e}");
                    continue;
                }
                if lo.is_finite() && hi.is_finite() {
                    assert_eq!(next_up(&down), hi, "{op:?} adjacent");
                }
                for v in [&near, &away] {
                    assert!(*v == down || *v == up, "{op:?} nearest is a neighbour");
                }
                let toward_zero = if hi <= 0.0 { &up } else { &down };
                assert!(zero == *toward_zero || (lo < 0.0 && hi > 0.0), "{op:?} toward zero");
            }
        }
    }

    #[test]
    fn small_formats_round_every_value_like_the_wide_one() {
        // Every binary8-like (4, 4) sum equals the f32 sum rounded into (4, 4).
        let small = Format { eb: 4, sb: 4 };
        let wide = Format::F32;
        for a in 0..256u64 {
            for b in (0..256u64).step_by(3) {
                let (x, y) = (BvVal::from_u64(a, 8), BvVal::from_u64(b, 8));
                for rm in RoundingMode::ALL {
                    let (wx, wy) = (to_fp(small, wide, rm, &x).0, to_fp(small, wide, rm, &y).0);
                    // The f32 sum of two (4, 4) values is exact.
                    let (sum, flags) = rounded(Rounded::Add, wide, rm, &[&wx, &wy]);
                    assert!(!flags.inexact);
                    let want = to_fp(wide, small, rm, &sum).0;
                    let got = rounded(Rounded::Add, small, rm, &[&x, &y]).0;
                    assert!(same(small, &got, &want), "{a:#x} + {b:#x} {rm:?}: {got:?} != {want:?}");
                }
            }
        }
    }
}
