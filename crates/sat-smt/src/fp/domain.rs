//! Layer 2: the special values and finite bounds a floating-point term may take.
//!
//! An [`FpDomain`] over-approximates a term's values for every assignment: the classes
//! it may belong to and, when known, bounds of its finite values computed with outward
//! (directed) rounding through [`soft`]. Constructors use it to fold classification
//! tests, sign tests and comparisons whose answer it determines.

use super::{Format, FpOp, Rounded, RoundingMode, soft};
use crate::bv::BvVal;
use crate::term::{Kind, Term, Terms};

pub const NAN: u16 = 1;
pub const POS_INF: u16 = 2;
pub const NEG_INF: u16 = 4;
pub const POS_ZERO: u16 = 8;
pub const NEG_ZERO: u16 = 16;
pub const POS_SUB: u16 = 32;
pub const NEG_SUB: u16 = 64;
pub const POS_NORM: u16 = 128;
pub const NEG_NORM: u16 = 256;
pub const ALL: u16 = 511;

const INF: u16 = POS_INF | NEG_INF;
const ZERO: u16 = POS_ZERO | NEG_ZERO;
const SUB: u16 = POS_SUB | NEG_SUB;
const NORM: u16 = POS_NORM | NEG_NORM;
const FINITE: u16 = ZERO | SUB | NORM;
const NEGATIVE: u16 = NEG_INF | NEG_ZERO | NEG_SUB | NEG_NORM;
const POSITIVE: u16 = POS_INF | POS_ZERO | POS_SUB | POS_NORM;

/// Classes a value may take and, when known, the least and greatest of its finite
/// values (encodings; both zeros count as 0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FpDomain {
    pub classes: u16,
    pub bounds: Option<(BvVal, BvVal)>,
}

impl FpDomain {
    pub fn top(_f: Format) -> FpDomain {
        FpDomain { classes: ALL, bounds: None }
    }

    /// The domain of one encoding.
    pub fn constant(f: Format, bits: &BvVal) -> FpDomain {
        let class = class_of(f, bits);
        let bounds = (class & FINITE != 0).then(|| (bits.clone(), bits.clone()));
        FpDomain { classes: class, bounds }
    }

    pub fn may(&self, classes: u16) -> bool {
        self.classes & classes != 0
    }

    fn join(&self, other: &FpDomain, f: Format) -> FpDomain {
        let bounds = match (self.finite_bounds(f), other.finite_bounds(f)) {
            (Some((a, b)), Some((c, d))) => Some((min(f, a, c), max(f, b, d))),
            (Some(x), None) if !other.may(FINITE) => Some(x),
            (None, Some(x)) if !self.may(FINITE) => Some(x),
            _ => None,
        };
        FpDomain { classes: self.classes | other.classes, bounds }
    }

    /// Bounds of the finite values, or `None` when there are none or they are unbounded.
    fn finite_bounds(&self, f: Format) -> Option<(BvVal, BvVal)> {
        let _ = f;
        if self.may(FINITE) { self.bounds.clone() } else { None }
    }

    /// Bounds of the finite values, the whole finite range when unbounded.
    fn finite_range(&self, f: Format) -> Option<(BvVal, BvVal)> {
        self.may(FINITE).then(|| self.bounds.clone().unwrap_or_else(|| (f.max_finite(true), f.max_finite(false))))
    }

    /// The least and greatest non-NaN value (infinities included).
    fn extent(&self, f: Format) -> Option<(BvVal, BvVal)> {
        let finite = self.finite_range(f);
        let low = if self.may(NEG_INF) {
            Some(f.inf(true))
        } else {
            finite.as_ref().map(|(lo, _)| lo.clone()).or_else(|| self.may(POS_INF).then(|| f.inf(false)))
        };
        let high = if self.may(POS_INF) {
            Some(f.inf(false))
        } else {
            finite.map(|(_, hi)| hi).or_else(|| self.may(NEG_INF).then(|| f.inf(true)))
        };
        Some((low?, high?))
    }
}

fn class_of(f: Format, bits: &BvVal) -> u16 {
    let negative = bits.bit(f.sign_bit());
    let pick = |pos: u16, neg: u16| if negative { neg } else { pos };
    match soft::classify(f, bits).1 {
        soft::Class::Nan => NAN,
        soft::Class::Inf => pick(POS_INF, NEG_INF),
        soft::Class::Zero => pick(POS_ZERO, NEG_ZERO),
        soft::Class::Finite { .. } if soft::is_subnormal(f, bits) => pick(POS_SUB, NEG_SUB),
        soft::Class::Finite { .. } => pick(POS_NORM, NEG_NORM),
    }
}

fn min(f: Format, a: BvVal, b: BvVal) -> BvVal {
    if soft::lt(f, &b, &a) { b } else { a }
}

fn max(f: Format, a: BvVal, b: BvVal) -> BvVal {
    if soft::lt(f, &a, &b) { b } else { a }
}

/// The least positive subnormal and normal magnitudes.
fn least(f: Format) -> (BvVal, BvVal) {
    let sub = BvVal::from_u64(1, f.width());
    let normal = f.pack(false, 1, &BvVal::zero(f.frac_bits()));
    (sub, normal)
}

/// The domain of finite values in `[lo, hi]` (both finite), plus `extra` classes.
fn from_bounds(f: Format, lo: BvVal, hi: BvVal, extra: u16) -> FpDomain {
    let (least_sub, least_normal) = least(f);
    let (neg_sub, neg_normal) = (soft::neg(f, &least_sub), soft::neg(f, &least_normal));
    let le = |a: &BvVal, b: &BvVal| soft::leq(f, a, b);
    let lt = |a: &BvVal, b: &BvVal| soft::lt(f, a, b);
    let zero = f.zero(false);
    let mut classes = extra & !FINITE;
    if le(&lo, &zero) && le(&zero, &hi) {
        classes |= ZERO;
    }
    if le(&least_sub, &hi) && lt(&lo, &least_normal) {
        classes |= POS_SUB;
    }
    if le(&least_normal, &hi) {
        classes |= POS_NORM;
    }
    if le(&lo, &neg_sub) && lt(&neg_normal, &hi) {
        classes |= NEG_SUB;
    }
    if le(&lo, &neg_normal) {
        classes |= NEG_NORM;
    }
    FpDomain { classes, bounds: Some((lo, hi)) }
}

/// Finite bounds `[lo, hi]` computed with outward rounding, where an infinite end is
/// an overflow: the classes gain that infinity and the bound stops at the largest
/// finite value.
fn rounded_bounds(f: Format, lo: BvVal, hi: BvVal, extra: u16) -> FpDomain {
    let mut extra = extra;
    let lo = if soft::is_inf(f, &lo) {
        extra |= NEG_INF;
        f.max_finite(true)
    } else {
        lo
    };
    let hi = if soft::is_inf(f, &hi) {
        extra |= POS_INF;
        f.max_finite(false)
    } else {
        hi
    };
    if soft::lt(f, &hi, &lo) {
        // Only overflowing values.
        return FpDomain { classes: extra & !FINITE, bounds: None };
    }
    from_bounds(f, lo, hi, extra)
}

const DOWN: RoundingMode = RoundingMode::Rtn;
const UP: RoundingMode = RoundingMode::Rtp;

fn op2(op: Rounded, f: Format, rm: RoundingMode, x: &BvVal, y: &BvVal) -> BvVal {
    soft::rounded(op, f, rm, &[x, y]).0
}

/// The domain of a new node of format `f`.
pub(crate) fn node(terms: &Terms, kind: Kind, f: Format, args: &[Term]) -> FpDomain {
    let d = |t: Term| terms.fp_domain(t).cloned().unwrap_or_else(|| FpDomain::top(f));
    match kind {
        Kind::Const(_) => terms.const_value_of(kind).map_or_else(|| FpDomain::top(f), |v| FpDomain::constant(f, v)),
        Kind::Ite => d(args[1]).join(&d(args[2]), f),
        Kind::Fp(op) => transfer(terms, op, f, args),
        Kind::Bool(_)
        | Kind::Var(_)
        | Kind::Not
        | Kind::And
        | Kind::Or
        | Kind::Xor
        | Kind::Eq
        | Kind::BvNot
        | Kind::BvNeg
        | Kind::BvAnd
        | Kind::BvOr
        | Kind::BvXor
        | Kind::BvAdd
        | Kind::BvSub
        | Kind::BvMul
        | Kind::BvUdiv
        | Kind::BvUrem
        | Kind::BvSdiv
        | Kind::BvSrem
        | Kind::BvSmod
        | Kind::BvShl
        | Kind::BvLshr
        | Kind::BvAshr
        | Kind::BvRol
        | Kind::BvRor
        | Kind::BvUlt
        | Kind::BvSlt
        | Kind::Extract { .. }
        | Kind::Concat
        | Kind::SignExt(_)
        | Kind::Select
        | Kind::Store
        | Kind::ConstArray
        | Kind::RomArray { .. }
        | Kind::Apply(_)
        | Kind::RomRead { .. } => FpDomain::top(f),
    }
}

/// The domain of `op(args)` with result format `f`, from the operands' domains.
fn transfer(terms: &Terms, op: FpOp, f: Format, args: &[Term]) -> FpDomain {
    let d = |t: Term| {
        let g = terms.fp_format(t).unwrap_or(f);
        terms.fp_domain(t).cloned().unwrap_or_else(|| FpDomain::top(g))
    };
    match op {
        FpOp::Abs => {
            let x = d(args[0]);
            let mut classes = x.classes & NAN;
            for (from, to) in [(INF, POS_INF), (ZERO, POS_ZERO), (SUB, POS_SUB), (NORM, POS_NORM)] {
                if x.may(from) {
                    classes |= to;
                }
            }
            let bounds = x.finite_bounds(f).map(|(lo, hi)| {
                let zero = f.zero(false);
                if soft::leq(f, &zero, &lo) {
                    (lo, hi)
                } else if soft::leq(f, &hi, &zero) {
                    (soft::neg(f, &hi), soft::neg(f, &lo))
                } else {
                    (zero, max(f, soft::neg(f, &lo), hi))
                }
            });
            FpDomain { classes, bounds }
        }
        FpOp::Neg => {
            let x = d(args[0]);
            let swapped = (x.classes & NAN) | (x.classes & POSITIVE) << 1 | (x.classes & NEGATIVE) >> 1;
            let bounds = x.finite_bounds(f).map(|(lo, hi)| (soft::neg(f, &hi), soft::neg(f, &lo)));
            FpDomain { classes: swapped, bounds }
        }
        FpOp::Canon => d(args[0]),
        FpOp::Add | FpOp::Sub => {
            let (x, mut y) = (d(args[1]), d(args[2]));
            if op == FpOp::Sub {
                y = negate(f, &y);
            }
            let mut extra = (x.classes | y.classes) & (NAN | INF);
            if (x.may(POS_INF) && y.may(NEG_INF)) || (x.may(NEG_INF) && y.may(POS_INF)) {
                extra |= NAN;
            }
            if !(x.may(FINITE) && y.may(FINITE)) {
                return FpDomain { classes: extra, bounds: None };
            }
            match (x.finite_bounds(f), y.finite_bounds(f)) {
                (Some((a, b)), Some((c, e))) => {
                    let lo = op2(Rounded::Add, f, DOWN, &a, &c);
                    let hi = op2(Rounded::Add, f, UP, &b, &e);
                    rounded_bounds(f, lo, hi, extra)
                }
                _ => FpDomain { classes: extra | FINITE | INF, bounds: None },
            }
        }
        FpOp::Mul => {
            let (x, y) = (d(args[1]), d(args[2]));
            let mut extra = (x.classes | y.classes) & NAN;
            if (x.may(INF) && y.may(ZERO)) || (x.may(ZERO) && y.may(INF)) {
                extra |= NAN;
            }
            if (x.may(INF) && y.may(FINITE | INF)) || (y.may(INF) && x.may(FINITE | INF)) {
                extra |= INF;
            }
            if !(x.may(FINITE) && y.may(FINITE)) {
                return FpDomain { classes: extra, bounds: None };
            }
            match (x.finite_bounds(f), y.finite_bounds(f)) {
                (Some((a, b)), Some((c, e))) => {
                    let corners = [(&a, &c), (&a, &e), (&b, &c), (&b, &e)];
                    let lows = corners.map(|(p, q)| op2(Rounded::Mul, f, DOWN, p, q));
                    let highs = corners.map(|(p, q)| op2(Rounded::Mul, f, UP, p, q));
                    let lo = lows.into_iter().reduce(|p, q| min(f, p, q)).expect("four corners");
                    let hi = highs.into_iter().reduce(|p, q| max(f, p, q)).expect("four corners");
                    // A product of a zero keeps the sign of the operands' product.
                    rounded_bounds(f, lo, hi, extra | ZERO)
                }
                _ => FpDomain { classes: extra | FINITE | INF, bounds: None },
            }
        }
        FpOp::Div => {
            let (x, y) = (d(args[1]), d(args[2]));
            let mut classes = ALL & !NAN | (x.classes | y.classes) & NAN;
            if (x.may(ZERO) && y.may(ZERO)) || (x.may(INF) && y.may(INF)) {
                classes |= NAN;
            }
            FpDomain { classes, bounds: None }
        }
        FpOp::Fma => {
            let (x, y, z) = (d(args[1]), d(args[2]), d(args[3]));
            let any = x.classes | y.classes | z.classes;
            let classes = if any & (NAN | INF) != 0 { ALL } else { ALL & !NAN };
            FpDomain { classes, bounds: None }
        }
        FpOp::Sqrt => {
            let x = d(args[1]);
            let mut extra = x.classes & (NAN | POS_INF | NEG_ZERO);
            if x.may(NEG_INF | NEG_SUB | NEG_NORM) {
                extra |= NAN;
            }
            let Some((lo, hi)) = x.finite_bounds(f) else {
                return FpDomain { classes: extra | (x.classes & ZERO) | POS_SUB | POS_NORM, bounds: None };
            };
            let zero = f.zero(false);
            if soft::lt(f, &hi, &zero) {
                return FpDomain { classes: extra & !NEG_ZERO, bounds: None };
            }
            let root = |rm, v: &BvVal| soft::rounded(Rounded::Sqrt, f, rm, &[v]).0;
            let lo = max(f, lo, zero);
            let mut out = rounded_bounds(f, root(DOWN, &lo), root(UP, &hi), extra);
            // Only a negative zero has a negative root.
            out.classes &= !(NEGATIVE & !NEG_ZERO) | extra;
            out.classes = out.classes & !NEG_ZERO | extra & NEG_ZERO;
            out
        }
        FpOp::RoundToIntegral => {
            let x = d(args[1]);
            let extra = x.classes & (NAN | INF);
            let Some((lo, hi)) = x.finite_bounds(f) else {
                // A finite value overflows when the largest finite value is no integer
                // (an exponent range narrower than the precision).
                let overflow = soft::is_inf(f, &soft::round_to_integral(f, UP, &f.max_finite(false)));
                let finite = if x.may(FINITE) { ZERO | NORM | if overflow { INF } else { 0 } } else { 0 };
                return FpDomain { classes: extra | finite, bounds: None };
            };
            // Monotone: the bounds round outward, an infinite end being an overflow.
            let (lo, hi) = (soft::round_to_integral(f, DOWN, &lo), soft::round_to_integral(f, UP, &hi));
            let mut out = rounded_bounds(f, lo, hi, extra);
            out.classes &= !SUB;
            out
        }
        FpOp::Min | FpOp::Max => {
            let (x, y) = (d(args[0]), d(args[1]));
            let mut joined = x.join(&y, f);
            if !(x.may(NAN) && y.may(NAN)) {
                joined.classes &= !NAN;
            }
            joined
        }
        FpOp::ToFp => {
            let from = terms.fp_format(args[1]).unwrap_or(f);
            let x = d(args[1]);
            let extra = x.classes & (NAN | INF);
            match x.finite_bounds(from) {
                Some((lo, hi)) => {
                    let convert = |rm, v: &BvVal| soft::rounded(Rounded::ToFp(f), from, rm, &[v]).0;
                    rounded_bounds(f, convert(DOWN, &lo), convert(UP, &hi), extra)
                }
                None if x.may(FINITE) => FpDomain { classes: extra | FINITE | INF, bounds: None },
                None => FpDomain { classes: extra, bounds: None },
            }
        }
        FpOp::FromSbv | FpOp::FromUbv => {
            let w = terms.width(args[1]);
            let signed = op == FpOp::FromSbv;
            let (lo, hi) = if signed {
                let lo = BvVal::from_u64(1, w).shl_const(w - 1);
                (lo.clone(), lo.not())
            } else {
                (BvVal::zero(w), BvVal::ones(w))
            };
            let of = if signed { Rounded::FromSbv(f) } else { Rounded::FromUbv(f) };
            let convert = |rm, v: &BvVal| soft::rounded(of, f, rm, &[v]).0;
            let mut out = rounded_bounds(f, convert(DOWN, &lo), convert(UP, &hi), 0);
            // A zero integer is +0.
            out.classes &= !NEG_ZERO;
            out
        }
        FpOp::FromIeee => FpDomain::top(f),
        FpOp::IsNormal
        | FpOp::IsSubnormal
        | FpOp::IsZero
        | FpOp::IsInfinite
        | FpOp::IsNaN
        | FpOp::IsNegative
        | FpOp::IsPositive
        | FpOp::Eq
        | FpOp::Lt
        | FpOp::Leq
        | FpOp::ToIeee
        | FpOp::ToUbv
        | FpOp::ToSbv
        | FpOp::Bits
        | FpOp::RmBits
        | FpOp::Flags { .. } => FpDomain::top(f),
    }
}

fn negate(f: Format, d: &FpDomain) -> FpDomain {
    FpDomain {
        classes: (d.classes & NAN) | (d.classes & POSITIVE) << 1 | (d.classes & NEGATIVE) >> 1,
        bounds: d.finite_bounds(f).map(|(lo, hi)| (soft::neg(f, &hi), soft::neg(f, &lo))),
    }
}

/// The value of a classification test or comparison of format `f` that the operands'
/// domains determine.
pub(crate) fn decide(f: Format, op: FpOp, d: &[FpDomain]) -> Option<bool> {
    let class_test = |classes: u16| {
        let x = &d[0];
        if !x.may(classes) {
            Some(false)
        } else if x.classes & !classes == 0 {
            Some(true)
        } else {
            None
        }
    };
    match op {
        FpOp::IsNaN => class_test(NAN),
        FpOp::IsInfinite => class_test(INF),
        FpOp::IsZero => class_test(ZERO),
        FpOp::IsSubnormal => class_test(SUB),
        FpOp::IsNormal => class_test(NORM),
        FpOp::IsNegative => class_test(NEGATIVE),
        FpOp::IsPositive => class_test(POSITIVE),
        FpOp::Eq | FpOp::Lt | FpOp::Leq => {
            let (x, y) = (&d[0], &d[1]);
            if x.classes == NAN || y.classes == NAN {
                return Some(false);
            }
            let ((xl, xh), (yl, yh)) = (x.extent(f)?, y.extent(f)?);
            let ordered = !x.may(NAN) && !y.may(NAN);
            match op {
                FpOp::Lt if soft::leq(f, &yh, &xl) => Some(false),
                FpOp::Lt if ordered && soft::lt(f, &xh, &yl) => Some(true),
                FpOp::Leq if soft::lt(f, &yh, &xl) => Some(false),
                FpOp::Leq if ordered && soft::leq(f, &xh, &yl) => Some(true),
                FpOp::Eq if soft::lt(f, &xh, &yl) || soft::lt(f, &yh, &xl) => Some(false),
                _ => None,
            }
        }
        FpOp::Abs
        | FpOp::Neg
        | FpOp::Add
        | FpOp::Sub
        | FpOp::Mul
        | FpOp::Div
        | FpOp::Fma
        | FpOp::Sqrt
        | FpOp::RoundToIntegral
        | FpOp::Min
        | FpOp::Max
        | FpOp::Canon
        | FpOp::FromIeee
        | FpOp::ToFp
        | FpOp::FromSbv
        | FpOp::FromUbv
        | FpOp::ToIeee
        | FpOp::ToUbv
        | FpOp::ToSbv
        | FpOp::Bits
        | FpOp::RmBits
        | FpOp::Flags { .. } => None,
    }
}
