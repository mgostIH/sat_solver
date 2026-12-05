//! IEEE-754 binary floating point as SMT-LIB2 `QF_FP` defines it: formats, rounding
//! modes and the operators of [`crate::Kind::Fp`].
//!
//! A floating-point term's bits are its IEEE interchange encoding (sign, biased
//! exponent, trailing significand). SMT-LIB2 has a single NaN, so every operator and the
//! structural `=` treat all NaN encodings alike; results and constants use one canonical
//! NaN ([`Format::nan`]). Three layers implement the theory: [`soft`] evaluates every
//! operator exactly with integer arithmetic (constant folding, model evaluation and
//! validation), [`domain`] abstracts the special values a term may take, and the
//! bit-blaster encodes the operators as circuits (`blast_fp`).

pub mod domain;
pub mod soft;

use crate::bv::BvVal;

/// A binary format: `eb` exponent bits and `sb` significand bits including the hidden
/// bit (`Float32` is `(8, 24)`). Formats come from [`Format::new`] or the constants, so
/// every format satisfies its bounds:
///
/// ```compile_fail
/// let wide = sat_smt::Format { eb: 2, sb: 32768 };
/// ```
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Format {
    pub(crate) eb: u32,
    pub(crate) sb: u32,
}

impl Format {
    pub const F16: Format = Format { eb: 5, sb: 11 };
    pub const F32: Format = Format { eb: 8, sb: 24 };
    pub const F64: Format = Format { eb: 11, sb: 53 };
    pub const F128: Format = Format { eb: 15, sb: 113 };

    /// Most exponent bits a format may have: exponents stay far inside `i64`.
    pub const MAX_EB: u32 = 30;

    /// Most significand bits a format may have: the widest exact intermediate of
    /// [`soft`] (the aligned sum of a fused multiply-add, under `4 * sb + 8` bits) fits
    /// a bit-vector.
    pub const MAX_SB: u32 = (crate::bv::MAX_WIDTH - 8) / 4;

    /// The format `(eb, sb)` when `2 <= eb <= MAX_EB` and `2 <= sb <= MAX_SB`.
    pub fn new(eb: u32, sb: u32) -> Option<Format> {
        ((2..=Self::MAX_EB).contains(&eb) && (2..=Self::MAX_SB).contains(&sb)).then_some(Format { eb, sb })
    }

    /// Exponent bits.
    pub fn eb(self) -> u32 {
        self.eb
    }

    /// Significand bits, the hidden bit included.
    pub fn sb(self) -> u32 {
        self.sb
    }

    /// Bits of the interchange encoding.
    pub fn width(self) -> u32 {
        self.eb + self.sb
    }

    /// The exponent bias, which is also the largest exponent of a finite value.
    pub fn bias(self) -> i64 {
        (1i64 << (self.eb - 1)) - 1
    }

    /// The exponent of the least normal value.
    pub fn emin(self) -> i64 {
        1 - self.bias()
    }

    pub(crate) fn frac_bits(self) -> u32 {
        self.sb - 1
    }

    pub(crate) fn sign_bit(self) -> u32 {
        self.eb + self.sb - 1
    }

    /// The encoding of `sign | field | frac`.
    pub(crate) fn pack(self, sign: bool, field: u64, frac: &BvVal) -> BvVal {
        let head = BvVal::from_u64(u64::from(sign), 1).concat(&BvVal::from_u64(field, self.eb));
        head.concat(&frac.resize(self.frac_bits()))
    }

    /// The canonical NaN: positive, quiet, with only the quiet bit of the fraction set.
    pub fn nan(self) -> BvVal {
        let frac = BvVal::from_u64(1, self.frac_bits()).shl_const(self.frac_bits() - 1);
        self.pack(false, self.max_field(), &frac)
    }

    pub fn inf(self, sign: bool) -> BvVal {
        self.pack(sign, self.max_field(), &BvVal::zero(self.frac_bits()))
    }

    pub fn zero(self, sign: bool) -> BvVal {
        self.pack(sign, 0, &BvVal::zero(self.frac_bits()))
    }

    /// The finite value of greatest magnitude.
    pub fn max_finite(self, sign: bool) -> BvVal {
        self.pack(sign, self.max_field() - 1, &BvVal::ones(self.frac_bits()))
    }

    /// The all-ones exponent field of infinities and NaNs.
    pub(crate) fn max_field(self) -> u64 {
        (1u64 << self.eb) - 1
    }
}

/// The five SMT-LIB2 rounding modes, numbered as the bit-blaster encodes them.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum RoundingMode {
    /// Nearest, ties to even (`RNE`, `roundNearestTiesToEven`).
    Rne,
    /// Nearest, ties away from zero (`RNA`, `roundNearestTiesToAway`).
    Rna,
    /// Toward positive infinity (`RTP`, `roundTowardPositive`).
    Rtp,
    /// Toward negative infinity (`RTN`, `roundTowardNegative`).
    Rtn,
    /// Toward zero (`RTZ`, `roundTowardZero`).
    Rtz,
}

impl RoundingMode {
    pub const ALL: [RoundingMode; 5] =
        [RoundingMode::Rne, RoundingMode::Rna, RoundingMode::Rtp, RoundingMode::Rtn, RoundingMode::Rtz];

    /// The 3-bit code of the mode (0..=4).
    pub fn code(self) -> u64 {
        match self {
            RoundingMode::Rne => 0,
            RoundingMode::Rna => 1,
            RoundingMode::Rtp => 2,
            RoundingMode::Rtn => 3,
            RoundingMode::Rtz => 4,
        }
    }

    pub fn from_code(code: u64) -> Option<RoundingMode> {
        RoundingMode::ALL.get(usize::try_from(code).ok()?).copied()
    }

    /// The short SMT-LIB2 name.
    pub fn smtlib(self) -> &'static str {
        match self {
            RoundingMode::Rne => "RNE",
            RoundingMode::Rna => "RNA",
            RoundingMode::Rtp => "RTP",
            RoundingMode::Rtn => "RTN",
            RoundingMode::Rtz => "RTZ",
        }
    }
}

/// The rounded operations whose IEEE exception flags [`FpOp::Flags`] reports, with the
/// result format of the conversions.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Rounded {
    /// `(rm, x, y)`.
    Add,
    Sub,
    Mul,
    Div,
    /// `(rm, x, y, z)`: `x * y + z` rounded once.
    Fma,
    /// `(rm, x)`.
    Sqrt,
    /// `(rm, x)` into another format.
    ToFp(Format),
    /// `(rm, bv)`: a signed or an unsigned integer.
    FromSbv(Format),
    FromUbv(Format),
}

/// Floating-point operators. Arguments are listed as `(rm, x, ...)`: `rm` a
/// rounding-mode term, `x`, `y`, `z` floating-point terms of one format.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum FpOp {
    /// `(x)`.
    Abs,
    Neg,
    /// `(rm, x, y)`.
    Add,
    Sub,
    Mul,
    Div,
    /// `(rm, x, y, z)`.
    Fma,
    /// `(rm, x)`.
    Sqrt,
    RoundToIntegral,
    /// `(x, y, tie)`: `tie` is a one-bit term choosing `x` (1) or `y` (0) when they are
    /// zeros of opposite signs, which SMT-LIB2 leaves unspecified.
    Min,
    Max,
    /// `(x)`: `x` with a NaN made the canonical NaN.
    Canon,
    /// `(bv)`: the value a bit-vector encodes (the node's sort gives the format).
    FromIeee,
    /// `(rm, x)`: `x` rounded into the node's format.
    ToFp,
    /// `(rm, bv)`: a signed (two's complement) or unsigned integer rounded into the
    /// node's format.
    FromSbv,
    FromUbv,
    /// Classification `(x)`.
    IsNormal,
    IsSubnormal,
    IsZero,
    IsInfinite,
    IsNaN,
    IsNegative,
    IsPositive,
    /// IEEE comparisons `(x, y)`: false when either is NaN, and `-0 == +0`.
    Eq,
    Lt,
    Leq,
    /// `(x, nan)`: the encoding of `x`; for NaN, `nan` if it encodes a NaN, else the
    /// canonical NaN (SMT-LIB2 leaves the NaN encoding unspecified).
    ToIeee,
    /// `(rm, x, other)`: `x` rounded to an integer of the node's width when it is in
    /// range, else `other` (SMT-LIB2 leaves those results unspecified).
    ToUbv,
    ToSbv,
    /// `(x)`: the encoding of `x` with the canonical NaN.
    Bits,
    /// `(rm)`: the 3-bit code of a rounding mode.
    RmBits,
    /// The IEEE exception flags of `of` on the same arguments, as a 5-bit vector
    /// `invalid divide-by-zero overflow underflow inexact` (bit 4 to bit 0). Underflow
    /// detects tininess after rounding when `after`, else before. Invalid covers invalid
    /// operations (`inf - inf`, `0 * inf`, `0 / 0`, `inf / inf`, the square root of a
    /// negative number), not NaN operands, which have no signaling kind here.
    Flags {
        of: Rounded,
        after: bool,
    },
}
