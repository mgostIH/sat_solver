//! Floating-point constructors: sort checks, constant folding through [`soft`], the
//! abstract domain of [`crate::fp::domain`], and the hidden symbols SMT-LIB2's
//! unspecified results range over.

use super::{FunId, Kind, Sort, Term, Terms};
use crate::bv::BvVal;
use crate::fp::domain::FpDomain;
use crate::fp::{Format, FpOp, Rounded, RoundingMode, soft};

/// Hidden functions of the unspecified results, by what they stand for.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Hidden {
    /// `fp.min`/`fp.max` of zeros of opposite signs: one bit of the two encodings.
    Tie { max: bool, format: Format },
    /// `fp.to_ubv`/`fp.to_sbv` out of range: a `width`-bit value of the rounding mode's
    /// code and the canonical encoding.
    ToInt { signed: bool, format: Format, width: u32 },
}

impl Terms {
    // ------------------------------------------------------------------
    // Inspection

    /// The format of a floating-point term.
    pub fn fp_format(&self, t: Term) -> Option<Format> {
        match self.sort(t) {
            Sort::Fp(f) => Some(f),
            Sort::Bool | Sort::BitVec(_) | Sort::Array { .. } | Sort::RoundingMode => None,
        }
    }

    /// The encoding of a floating-point constant.
    pub fn fp_value(&self, t: Term) -> Option<&BvVal> {
        self.fp_format(t).and_then(|_| self.const_value(t))
    }

    pub fn rm_value(&self, t: Term) -> Option<RoundingMode> {
        if self.sort(t) != Sort::RoundingMode {
            return None;
        }
        self.const_value(t).and_then(|v| RoundingMode::from_code(v.low_u64()))
    }

    /// The abstraction of a floating-point term's values.
    pub fn fp_domain(&self, t: Term) -> Option<&FpDomain> {
        self.fp_domains.get(&t)
    }

    fn expect_fp(&self, t: Term) -> Format {
        self.fp_format(t).unwrap_or_else(|| panic!("expected a floating-point term, got {:?}", self.sort(t)))
    }

    fn expect_same_fp(&self, args: &[Term]) -> Format {
        let f = self.expect_fp(args[0]);
        for &a in &args[1..] {
            assert_eq!(self.expect_fp(a), f, "floating-point formats differ");
        }
        f
    }

    fn expect_rm(&self, t: Term) {
        assert_eq!(self.sort(t), Sort::RoundingMode, "expected a rounding mode");
    }

    // ------------------------------------------------------------------
    // Leaves

    pub fn rm(&mut self, mode: RoundingMode) -> Term {
        self.const_of(BvVal::from_u64(mode.code(), 3), Sort::RoundingMode)
    }

    /// The floating-point constant an encoding denotes (any NaN is the NaN).
    pub fn fp_const(&mut self, f: Format, bits: &BvVal) -> Term {
        assert_eq!(bits.width(), f.width(), "encoding width of {f:?}");
        let canonical = soft::canon(f, bits);
        self.const_of(canonical, Sort::Fp(f))
    }

    pub fn fp_nan(&mut self, f: Format) -> Term {
        self.fp_const(f, &f.nan())
    }

    pub fn fp_inf(&mut self, f: Format, negative: bool) -> Term {
        self.fp_const(f, &f.inf(negative))
    }

    pub fn fp_zero(&mut self, f: Format, negative: bool) -> Term {
        self.fp_const(f, &f.zero(negative))
    }

    // ------------------------------------------------------------------
    // Operations

    pub fn fp_abs(&mut self, x: Term) -> Term {
        let f = self.expect_fp(x);
        self.fp_make(FpOp::Abs, Sort::Fp(f), &[x])
    }

    pub fn fp_neg(&mut self, x: Term) -> Term {
        let f = self.expect_fp(x);
        self.fp_make(FpOp::Neg, Sort::Fp(f), &[x])
    }

    fn fp_rounded2(&mut self, op: FpOp, rm: Term, x: Term, y: Term) -> Term {
        self.expect_rm(rm);
        let f = self.expect_same_fp(&[x, y]);
        self.fp_make(op, Sort::Fp(f), &[rm, x, y])
    }

    pub fn fp_add(&mut self, rm: Term, x: Term, y: Term) -> Term {
        self.fp_rounded2(FpOp::Add, rm, x, y)
    }

    pub fn fp_sub(&mut self, rm: Term, x: Term, y: Term) -> Term {
        self.fp_rounded2(FpOp::Sub, rm, x, y)
    }

    pub fn fp_mul(&mut self, rm: Term, x: Term, y: Term) -> Term {
        self.fp_rounded2(FpOp::Mul, rm, x, y)
    }

    pub fn fp_div(&mut self, rm: Term, x: Term, y: Term) -> Term {
        self.fp_rounded2(FpOp::Div, rm, x, y)
    }

    /// `x * y + z` rounded once.
    pub fn fp_fma(&mut self, rm: Term, x: Term, y: Term, z: Term) -> Term {
        self.expect_rm(rm);
        let f = self.expect_same_fp(&[x, y, z]);
        self.fp_make(FpOp::Fma, Sort::Fp(f), &[rm, x, y, z])
    }

    pub fn fp_sqrt(&mut self, rm: Term, x: Term) -> Term {
        self.expect_rm(rm);
        let f = self.expect_fp(x);
        self.fp_make(FpOp::Sqrt, Sort::Fp(f), &[rm, x])
    }

    pub fn fp_round_to_integral(&mut self, rm: Term, x: Term) -> Term {
        self.expect_rm(rm);
        let f = self.expect_fp(x);
        self.fp_make(FpOp::RoundToIntegral, Sort::Fp(f), &[rm, x])
    }

    fn fp_min_max(&mut self, max: bool, x: Term, y: Term) -> Term {
        let f = self.expect_same_fp(&[x, y]);
        let fun = self.hidden(Hidden::Tie { max, format: f });
        let (bx, by) = (self.fp_bits(x), self.fp_bits(y));
        let tie = self.apply(fun, &[bx, by]);
        self.fp_make(if max { FpOp::Max } else { FpOp::Min }, Sort::Fp(f), &[x, y, tie])
    }

    pub fn fp_min(&mut self, x: Term, y: Term) -> Term {
        self.fp_min_max(false, x, y)
    }

    pub fn fp_max(&mut self, x: Term, y: Term) -> Term {
        self.fp_min_max(true, x, y)
    }

    /// `x` with a NaN made the canonical NaN (a no-op on the value).
    pub fn fp_canon(&mut self, x: Term) -> Term {
        let f = self.expect_fp(x);
        self.fp_make(FpOp::Canon, Sort::Fp(f), &[x])
    }

    /// The value an IEEE encoding denotes.
    pub fn fp_from_ieee(&mut self, f: Format, bv: Term) -> Term {
        assert_eq!(self.sort(bv), Sort::BitVec(f.width()), "encoding width of {f:?}");
        self.fp_make(FpOp::FromIeee, Sort::Fp(f), &[bv])
    }

    /// `(fp sign exponent significand)`: one sign bit, `eb` exponent bits and `sb - 1`
    /// trailing significand bits.
    pub fn fp_from_parts(&mut self, sign: Term, exponent: Term, significand: Term) -> Term {
        assert_eq!(self.sort(sign), Sort::BitVec(1), "fp sign is one bit");
        let (eb, frac) = (self.expect_bv(exponent), self.expect_bv(significand));
        let f = Format::new(eb, frac + 1).expect("a floating-point format");
        let head = self.concat(sign, exponent);
        let bits = self.concat(head, significand);
        self.fp_from_ieee(f, bits)
    }

    /// `fp.to_ieee_bv`: the encoding of `x`; for NaN one hidden NaN encoding per format.
    pub fn fp_to_ieee(&mut self, x: Term) -> Term {
        let f = self.expect_fp(x);
        let nan = match self.fp_nans.get(&f) {
            Some(&v) => v,
            None => {
                let v = self.auxiliary(Sort::BitVec(f.width()));
                self.fp_nans.insert(f, v);
                v
            }
        };
        self.fp_make(FpOp::ToIeee, Sort::BitVec(f.width()), &[x, nan])
    }

    pub(crate) fn nan_encodings(&self) -> impl Iterator<Item = Term> + '_ {
        self.fp_nans.values().copied()
    }

    /// `x` rounded into format `to`.
    pub fn fp_to_fp(&mut self, rm: Term, x: Term, to: Format) -> Term {
        self.expect_rm(rm);
        self.expect_fp(x);
        self.fp_make(FpOp::ToFp, Sort::Fp(to), &[rm, x])
    }

    /// A signed (two's complement) or unsigned bit-vector rounded into format `to`.
    pub fn fp_from_int(&mut self, rm: Term, bv: Term, to: Format, signed: bool) -> Term {
        self.expect_rm(rm);
        self.expect_bv(bv);
        self.fp_make(if signed { FpOp::FromSbv } else { FpOp::FromUbv }, Sort::Fp(to), &[rm, bv])
    }

    /// `fp.to_ubv`/`fp.to_sbv`: `x` rounded to a `width`-bit integer; NaN, infinities and
    /// out-of-range values give a hidden function of `(rm, x)`.
    pub fn fp_to_int(&mut self, rm: Term, x: Term, width: u32, signed: bool) -> Term {
        self.expect_rm(rm);
        let f = self.expect_fp(x);
        let fun = self.hidden(Hidden::ToInt { signed, format: f, width });
        let (code, bits) = (self.rm_bits(rm), self.fp_bits(x));
        let other = self.apply(fun, &[code, bits]);
        self.fp_make(if signed { FpOp::ToSbv } else { FpOp::ToUbv }, Sort::BitVec(width), &[rm, x, other])
    }

    /// The encoding of `x` with the canonical NaN.
    pub fn fp_bits(&mut self, x: Term) -> Term {
        let f = self.expect_fp(x);
        self.fp_make(FpOp::Bits, Sort::BitVec(f.width()), &[x])
    }

    /// The 3-bit code of a rounding mode ([`RoundingMode::code`]).
    pub fn rm_bits(&mut self, rm: Term) -> Term {
        self.expect_rm(rm);
        self.fp_make(FpOp::RmBits, Sort::BitVec(3), &[rm])
    }

    fn fp_predicate(&mut self, op: FpOp, args: &[Term]) -> Term {
        self.expect_same_fp(args);
        self.fp_make(op, Sort::Bool, args)
    }

    pub fn fp_is_normal(&mut self, x: Term) -> Term {
        self.fp_predicate(FpOp::IsNormal, &[x])
    }

    pub fn fp_is_subnormal(&mut self, x: Term) -> Term {
        self.fp_predicate(FpOp::IsSubnormal, &[x])
    }

    pub fn fp_is_zero(&mut self, x: Term) -> Term {
        self.fp_predicate(FpOp::IsZero, &[x])
    }

    pub fn fp_is_infinite(&mut self, x: Term) -> Term {
        self.fp_predicate(FpOp::IsInfinite, &[x])
    }

    pub fn fp_is_nan(&mut self, x: Term) -> Term {
        self.fp_predicate(FpOp::IsNaN, &[x])
    }

    pub fn fp_is_negative(&mut self, x: Term) -> Term {
        self.fp_predicate(FpOp::IsNegative, &[x])
    }

    pub fn fp_is_positive(&mut self, x: Term) -> Term {
        self.fp_predicate(FpOp::IsPositive, &[x])
    }

    /// IEEE equality (`fp.eq`): NaN equals nothing, `-0` equals `+0`.
    pub fn fp_eq(&mut self, x: Term, y: Term) -> Term {
        self.fp_predicate(FpOp::Eq, &[x, y])
    }

    pub fn fp_lt(&mut self, x: Term, y: Term) -> Term {
        self.fp_predicate(FpOp::Lt, &[x, y])
    }

    pub fn fp_leq(&mut self, x: Term, y: Term) -> Term {
        self.fp_predicate(FpOp::Leq, &[x, y])
    }

    pub fn fp_gt(&mut self, x: Term, y: Term) -> Term {
        self.fp_lt(y, x)
    }

    pub fn fp_geq(&mut self, x: Term, y: Term) -> Term {
        self.fp_leq(y, x)
    }

    /// The IEEE exception flags of the rounded operation `of` on `args` (its own
    /// arguments, rounding mode first): see [`FpOp::Flags`].
    pub fn fp_flags(&mut self, of: Rounded, after: bool, args: &[Term]) -> Term {
        self.expect_rm(args[0]);
        let arity = match of {
            Rounded::Add | Rounded::Sub | Rounded::Mul | Rounded::Div => 3,
            Rounded::Fma => 4,
            Rounded::Sqrt | Rounded::ToFp(_) | Rounded::FromSbv(_) | Rounded::FromUbv(_) => 2,
        };
        assert_eq!(args.len(), arity, "arguments of {of:?}");
        match of {
            Rounded::FromSbv(_) | Rounded::FromUbv(_) => {
                self.expect_bv(args[1]);
            }
            Rounded::Add
            | Rounded::Sub
            | Rounded::Mul
            | Rounded::Div
            | Rounded::Fma
            | Rounded::Sqrt
            | Rounded::ToFp(_) => {
                self.expect_same_fp(&args[1..]);
            }
        }
        self.fp_make(FpOp::Flags { of, after }, Sort::BitVec(5), args)
    }

    // ------------------------------------------------------------------
    // Hidden symbols

    fn hidden(&mut self, key: Hidden) -> FunId {
        if let Some(&f) = self.fp_hidden.get(&key) {
            return f;
        }
        let (name, domain, range) = match key {
            Hidden::Tie { max, format } => (
                format!("fp.{}!tie!{}!{}", if max { "max" } else { "min" }, format.eb, format.sb),
                vec![Sort::BitVec(format.width()); 2],
                Sort::BitVec(1),
            ),
            Hidden::ToInt { signed, format, width } => (
                format!("fp.to_{}bv!{}!{}!{width}", if signed { "s" } else { "u" }, format.eb, format.sb),
                vec![Sort::BitVec(3), Sort::BitVec(format.width())],
                Sort::BitVec(width),
            ),
        };
        let f = self.declare_fun(&name, &domain, range);
        self.fp_hidden.insert(key, f);
        f
    }

    // ------------------------------------------------------------------
    // Interning

    /// `op(args)` of `sort`, folded when its value is determined.
    pub(crate) fn fp_make(&mut self, op: FpOp, sort: Sort, args: &[Term]) -> Term {
        if let Some(t) = self.fp_fold(op, sort, args) {
            return t;
        }
        let first = args[0];
        match (op, self.kind(first)) {
            // Each negation makes a NaN canonical.
            (FpOp::Neg, Kind::Fp(FpOp::Neg)) => {
                let inner = self.arg(first, 0);
                return self.fp_canon(inner);
            }
            (FpOp::Abs, Kind::Fp(FpOp::Abs | FpOp::Neg)) => {
                let inner = self.arg(first, 0);
                return self.fp_abs(inner);
            }
            (FpOp::Canon | FpOp::Bits, Kind::Fp(FpOp::Canon)) => {
                let inner = self.arg(first, 0);
                return self.fp_make(op, sort, &[inner]);
            }
            (FpOp::Canon, Kind::Fp(inner)) if canonical(inner) => return first,
            _ => {}
        }
        if let Some(t) = self.fp_decide(op, sort, args) {
            return t;
        }
        self.intern(Kind::Fp(op), sort, args)
    }

    /// Constant folding, including results that SMT-LIB2 leaves unspecified once the
    /// specified operands are constant.
    fn fp_fold(&mut self, op: FpOp, sort: Sort, args: &[Term]) -> Option<Term> {
        match op {
            FpOp::ToUbv | FpOp::ToSbv => {
                let (rm, x) = (self.rm_value(args[0])?, self.fp_value(args[1])?.clone());
                let f = self.expect_fp(args[1]);
                return Some(match soft::to_int(f, rm, &x, sort.width(), op == FpOp::ToSbv) {
                    Some(v) => self.bv(v),
                    None => args[2],
                });
            }
            FpOp::ToIeee => {
                let f = self.expect_fp(args[0]);
                let x = self.fp_value(args[0])?.clone();
                if !soft::is_nan(f, &x) {
                    return Some(self.bv(x));
                }
                let nan = args[1];
                let is_nan = self.bv_is_nan(f, nan);
                let canonical = self.bv(f.nan());
                return Some(self.ite(is_nan, nan, canonical));
            }
            FpOp::Min | FpOp::Max => {
                let f = self.expect_fp(args[0]);
                let (x, y) = (self.fp_value(args[0])?.clone(), self.fp_value(args[1])?.clone());
                return Some(match soft::min_max(f, &x, &y, op == FpOp::Max) {
                    Some(v) => self.fp_const(f, &v),
                    None => {
                        let one = self.bv_u64(1, 1);
                        let pick_x = self.eq(args[2], one);
                        self.ite(pick_x, args[0], args[1])
                    }
                });
            }
            _ => {}
        }
        let values: Vec<BvVal> = args.iter().map(|&a| self.const_value(a).cloned()).collect::<Option<_>>()?;
        let arg_sorts: Vec<Sort> = args.iter().map(|&a| self.sort(a)).collect();
        let v = evaluate(op, sort, &arg_sorts, &values.iter().collect::<Vec<_>>());
        Some(match sort {
            Sort::Bool => self.bool_val(v.is_one()),
            Sort::Fp(f) => self.fp_const(f, &v),
            Sort::BitVec(_) => self.bv(v),
            Sort::RoundingMode | Sort::Array { .. } => unreachable!("no operator returns {sort:?}"),
        })
    }

    /// Whether a bit-vector encodes a NaN of format `f`.
    pub(crate) fn bv_is_nan(&mut self, f: Format, bv: Term) -> Term {
        let field = self.extract(bv, f.sign_bit() - 1, f.frac_bits());
        let ones = self.bv_ones(f.eb);
        let special = self.eq(field, ones);
        let frac = self.extract(bv, f.frac_bits() - 1, 0);
        let zero = self.bv_zero(f.frac_bits());
        let empty = self.eq(frac, zero);
        let payload = self.not(empty);
        self.and2(special, payload)
    }

    /// Predicates and comparisons the operands' domains decide.
    fn fp_decide(&mut self, op: FpOp, sort: Sort, args: &[Term]) -> Option<Term> {
        if sort != Sort::Bool {
            return None;
        }
        let f = self.fp_format(args[0])?;
        let d = |t: Term| self.fp_domains.get(&t).cloned().unwrap_or_else(|| FpDomain::top(f));
        let decided = crate::fp::domain::decide(f, op, &args.iter().map(|&a| d(a)).collect::<Vec<_>>())?;
        Some(self.bool_val(decided))
    }
}

/// Operators whose NaN results are always the canonical NaN.
fn canonical(op: FpOp) -> bool {
    match op {
        FpOp::Abs
        | FpOp::Neg
        | FpOp::Add
        | FpOp::Sub
        | FpOp::Mul
        | FpOp::Div
        | FpOp::Fma
        | FpOp::Sqrt
        | FpOp::RoundToIntegral
        | FpOp::Canon
        | FpOp::ToFp
        | FpOp::FromSbv
        | FpOp::FromUbv => true,
        // A NaN operand passes through min and max unchanged.
        FpOp::Min
        | FpOp::Max
        | FpOp::FromIeee
        | FpOp::IsNormal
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
        | FpOp::Flags { .. } => false,
    }
}

/// The value of `op` of result sort `sort` on concrete arguments (Booleans as one bit,
/// rounding modes as their code). Every argument is a value, including the hidden ones.
pub(crate) fn evaluate(op: FpOp, sort: Sort, arg_sorts: &[Sort], a: &[&BvVal]) -> BvVal {
    let format_of = |s: Sort| match s {
        Sort::Fp(f) => f,
        Sort::Bool | Sort::BitVec(_) | Sort::Array { .. } | Sort::RoundingMode => {
            panic!("expected a floating-point sort")
        }
    };
    let mode = |v: &BvVal| RoundingMode::from_code(v.low_u64()).unwrap_or(RoundingMode::Rne);
    let bool = |b: bool| BvVal::from_bool(b);
    let x_format = || format_of(arg_sorts[usize::from(arg_sorts[0] == Sort::RoundingMode)]);
    match op {
        FpOp::Abs => soft::abs(x_format(), a[0]),
        FpOp::Neg => soft::neg(x_format(), a[0]),
        FpOp::Add => soft::rounded(Rounded::Add, x_format(), mode(a[0]), &a[1..]).0,
        FpOp::Sub => soft::rounded(Rounded::Sub, x_format(), mode(a[0]), &a[1..]).0,
        FpOp::Mul => soft::rounded(Rounded::Mul, x_format(), mode(a[0]), &a[1..]).0,
        FpOp::Div => soft::rounded(Rounded::Div, x_format(), mode(a[0]), &a[1..]).0,
        FpOp::Fma => soft::rounded(Rounded::Fma, x_format(), mode(a[0]), &a[1..]).0,
        FpOp::Sqrt => soft::rounded(Rounded::Sqrt, x_format(), mode(a[0]), &a[1..]).0,
        FpOp::RoundToIntegral => soft::round_to_integral(x_format(), mode(a[0]), a[1]),
        FpOp::Min | FpOp::Max => {
            let f = x_format();
            soft::min_max(f, a[0], a[1], op == FpOp::Max)
                .unwrap_or_else(|| if a[2].is_one() { a[0] } else { a[1] }.clone())
        }
        FpOp::Canon => soft::canon(x_format(), a[0]),
        FpOp::FromIeee => a[0].clone(),
        FpOp::ToFp => {
            let to = format_of(sort);
            soft::rounded(Rounded::ToFp(to), x_format(), mode(a[0]), &a[1..]).0
        }
        FpOp::FromSbv | FpOp::FromUbv => {
            let to = format_of(sort);
            let of = if op == FpOp::FromSbv { Rounded::FromSbv(to) } else { Rounded::FromUbv(to) };
            soft::rounded(of, to, mode(a[0]), &a[1..]).0
        }
        FpOp::IsNormal => bool(soft::is_normal(x_format(), a[0])),
        FpOp::IsSubnormal => bool(soft::is_subnormal(x_format(), a[0])),
        FpOp::IsZero => bool(soft::is_zero(x_format(), a[0])),
        FpOp::IsInfinite => bool(soft::is_inf(x_format(), a[0])),
        FpOp::IsNaN => bool(soft::is_nan(x_format(), a[0])),
        FpOp::IsNegative => bool(soft::is_negative(x_format(), a[0])),
        FpOp::IsPositive => bool(soft::is_positive(x_format(), a[0])),
        FpOp::Eq => bool(soft::eq(x_format(), a[0], a[1])),
        FpOp::Lt => bool(soft::lt(x_format(), a[0], a[1])),
        FpOp::Leq => bool(soft::leq(x_format(), a[0], a[1])),
        FpOp::ToIeee => soft::to_ieee(x_format(), a[0], a[1]),
        FpOp::ToUbv | FpOp::ToSbv => {
            soft::to_int(x_format(), mode(a[0]), a[1], sort.width(), op == FpOp::ToSbv).unwrap_or_else(|| a[2].clone())
        }
        FpOp::Bits => soft::canon(x_format(), a[0]),
        FpOp::RmBits => a[0].clone(),
        FpOp::Flags { of, after } => {
            let f = match of {
                Rounded::FromSbv(to) | Rounded::FromUbv(to) => to,
                Rounded::Add
                | Rounded::Sub
                | Rounded::Mul
                | Rounded::Div
                | Rounded::Fma
                | Rounded::Sqrt
                | Rounded::ToFp(_) => format_of(arg_sorts[1]),
            };
            BvVal::from_u64(soft::rounded(of, f, mode(a[0]), &a[1..]).1.bits(after), 5)
        }
    }
}
