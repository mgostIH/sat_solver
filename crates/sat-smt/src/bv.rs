//! Fixed-width bit-vector constants with SMT-LIB2 total semantics.
//!
//! `BvVal` is the reference arithmetic of the crate: the rewriter folds constants with it,
//! the model evaluator uses it, and the bit-blaster and the word evaluator are tested
//! against it. Division and shifts follow the SMT-LIB2 `FixedSizeBitVectors` theory:
//! `bvudiv(x, 0) = ~0`, `bvurem(x, 0) = x`, shift amounts at or above the width give
//! zero (or the sign fill for `bvashr`), never the amount modulo the width.

use std::cmp::Ordering;
use std::fmt;

/// Widest bit-vector the crate accepts (the width type of the IR it serves).
pub const MAX_WIDTH: u32 = 65_535;

/// A bit-vector value: `width` bits stored little-endian in 64-bit limbs.
/// Bits at and above `width` in the top limb are always zero.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct BvVal {
    width: u32,
    limbs: Vec<u64>,
}

fn limb_count(width: u32) -> usize {
    (width as usize).div_ceil(64)
}

fn top_mask(width: u32) -> u64 {
    match width % 64 {
        0 => u64::MAX,
        bits => (1u64 << bits) - 1,
    }
}

/// Low `width` bits set (`width <= 64`).
pub fn mask64(width: u32) -> u64 {
    if width >= 64 { u64::MAX } else { (1u64 << width) - 1 }
}

impl BvVal {
    fn from_limbs_unchecked(width: u32, mut limbs: Vec<u64>) -> BvVal {
        debug_assert!((1..=MAX_WIDTH).contains(&width));
        limbs.resize(limb_count(width), 0);
        if let Some(top) = limbs.last_mut() {
            *top &= top_mask(width);
        }
        BvVal { width, limbs }
    }

    /// `limbs` little-endian; bits above `width` are dropped.
    pub fn from_limbs(width: u32, limbs: &[u64]) -> BvVal {
        assert!((1..=MAX_WIDTH).contains(&width), "bit-vector width {width} out of range");
        let mut v = limbs.to_vec();
        v.truncate(limb_count(width));
        BvVal::from_limbs_unchecked(width, v)
    }

    pub fn zero(width: u32) -> BvVal {
        BvVal::from_limbs(width, &[])
    }

    pub fn ones(width: u32) -> BvVal {
        BvVal::from_limbs(width, &vec![u64::MAX; limb_count(width)])
    }

    pub fn from_u64(value: u64, width: u32) -> BvVal {
        BvVal::from_limbs(width, &[value])
    }

    pub fn from_u128(value: u128, width: u32) -> BvVal {
        BvVal::from_limbs(width, &[value as u64, (value >> 64) as u64])
    }

    pub fn from_bool(value: bool) -> BvVal {
        BvVal::from_u64(u64::from(value), 1)
    }

    /// Little-endian bytes; missing high bytes are zero, extra ones are dropped.
    pub fn from_le_bytes(bytes: &[u8], width: u32) -> BvVal {
        let mut limbs = vec![0u64; limb_count(width)];
        for (i, &b) in bytes.iter().enumerate().take(limbs.len() * 8) {
            limbs[i / 8] |= u64::from(b) << (8 * (i % 8));
        }
        BvVal::from_limbs(width, &limbs)
    }

    /// Parses an unsigned decimal numeral, reduced modulo `2^width`.
    pub fn from_decimal(text: &str, width: u32) -> Option<BvVal> {
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let ten = BvVal::from_u64(10, width.max(4));
        let mut acc = BvVal::zero(width.max(4));
        for b in text.bytes() {
            acc = acc.mul(&ten).add(&BvVal::from_u64(u64::from(b - b'0'), width.max(4)));
        }
        Some(acc.resize(width))
    }

    /// Parses `0`/`1` digits, most significant first; the width is the digit count.
    pub fn from_binary(digits: &str) -> Option<BvVal> {
        let width = u32::try_from(digits.len()).ok().filter(|w| (1..=MAX_WIDTH).contains(w))?;
        let mut limbs = vec![0u64; limb_count(width)];
        for (i, b) in digits.bytes().rev().enumerate() {
            match b {
                b'0' => {}
                b'1' => limbs[i / 64] |= 1 << (i % 64),
                _ => return None,
            }
        }
        Some(BvVal::from_limbs(width, &limbs))
    }

    /// Parses hexadecimal digits, most significant first; the width is four bits per digit.
    pub fn from_hex(digits: &str) -> Option<BvVal> {
        let width = u32::try_from(digits.len()).ok()?.checked_mul(4).filter(|w| (1..=MAX_WIDTH).contains(w))?;
        let mut limbs = vec![0u64; limb_count(width)];
        for (i, c) in digits.chars().rev().enumerate() {
            let nibble = u64::from(c.to_digit(16)?);
            limbs[i / 16] |= nibble << (4 * (i % 16));
        }
        Some(BvVal::from_limbs(width, &limbs))
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn limbs(&self) -> &[u64] {
        &self.limbs
    }

    /// The low 64 bits.
    pub fn low_u64(&self) -> u64 {
        self.limbs[0]
    }

    /// The value, if it fits in 64 bits.
    pub fn to_u64(&self) -> Option<u64> {
        self.limbs[1..].iter().all(|&l| l == 0).then_some(self.limbs[0])
    }

    /// Little-endian bytes, `ceil(width / 8)` of them.
    pub fn to_le_bytes(&self) -> Vec<u8> {
        let n = (self.width as usize).div_ceil(8);
        (0..n).map(|i| (self.limbs[i / 8] >> (8 * (i % 8))) as u8).collect()
    }

    pub fn bit(&self, index: u32) -> bool {
        debug_assert!(index < self.width);
        self.limbs[(index / 64) as usize] >> (index % 64) & 1 == 1
    }

    pub(crate) fn set_bit(&mut self, index: u32, value: bool) {
        debug_assert!(index < self.width);
        let limb = &mut self.limbs[(index / 64) as usize];
        let mask = 1u64 << (index % 64);
        if value { *limb |= mask } else { *limb &= !mask }
    }

    pub fn msb(&self) -> bool {
        self.bit(self.width - 1)
    }

    pub fn is_zero(&self) -> bool {
        self.limbs.iter().all(|&l| l == 0)
    }

    pub fn is_ones(&self) -> bool {
        *self == BvVal::ones(self.width)
    }

    pub fn is_one(&self) -> bool {
        self.limbs[0] == 1 && self.limbs[1..].iter().all(|&l| l == 0)
    }

    /// `Some(k)` when the value is `2^k`.
    pub fn power_of_two(&self) -> Option<u32> {
        let mut found = None;
        for (i, &l) in self.limbs.iter().enumerate() {
            if l != 0 {
                if found.is_some() || !l.is_power_of_two() {
                    return None;
                }
                found = Some(i as u32 * 64 + l.trailing_zeros());
            }
        }
        found
    }

    pub fn count_ones(&self) -> u32 {
        self.limbs.iter().map(|l| l.count_ones()).sum()
    }

    /// Leading zeros within the width.
    pub fn leading_zeros(&self) -> u32 {
        for i in (0..self.width).rev() {
            if self.bit(i) {
                return self.width - 1 - i;
            }
        }
        self.width
    }

    /// Zero-extends or truncates to `width`.
    pub fn resize(&self, width: u32) -> BvVal {
        BvVal::from_limbs(width, &self.limbs)
    }

    fn map2(&self, other: &BvVal, f: impl Fn(u64, u64) -> u64) -> BvVal {
        debug_assert_eq!(self.width, other.width);
        let limbs = self.limbs.iter().zip(&other.limbs).map(|(&a, &b)| f(a, b)).collect();
        BvVal::from_limbs_unchecked(self.width, limbs)
    }

    pub fn not(&self) -> BvVal {
        BvVal::from_limbs_unchecked(self.width, self.limbs.iter().map(|l| !l).collect())
    }

    pub fn and(&self, other: &BvVal) -> BvVal {
        self.map2(other, |a, b| a & b)
    }

    pub fn or(&self, other: &BvVal) -> BvVal {
        self.map2(other, |a, b| a | b)
    }

    pub fn xor(&self, other: &BvVal) -> BvVal {
        self.map2(other, |a, b| a ^ b)
    }

    pub fn add(&self, other: &BvVal) -> BvVal {
        debug_assert_eq!(self.width, other.width);
        let mut carry = false;
        let limbs = self
            .limbs
            .iter()
            .zip(&other.limbs)
            .map(|(&a, &b)| {
                let (s1, c1) = a.overflowing_add(b);
                let (s2, c2) = s1.overflowing_add(u64::from(carry));
                carry = c1 || c2;
                s2
            })
            .collect();
        BvVal::from_limbs_unchecked(self.width, limbs)
    }

    pub fn neg(&self) -> BvVal {
        self.not().add(&BvVal::from_u64(1, self.width))
    }

    pub fn sub(&self, other: &BvVal) -> BvVal {
        self.add(&other.neg())
    }

    pub fn mul(&self, other: &BvVal) -> BvVal {
        debug_assert_eq!(self.width, other.width);
        let n = self.limbs.len();
        // Zero limbs contribute nothing: the cost is that of the nonzero parts.
        let m = other.limbs.iter().rposition(|&l| l != 0).map_or(0, |p| p + 1);
        let mut out = vec![0u64; n];
        for i in 0..n {
            if self.limbs[i] == 0 {
                continue;
            }
            let mut carry = 0u128;
            let end = m.min(n - i);
            for j in 0..end {
                let cur = u128::from(out[i + j]) + u128::from(self.limbs[i]) * u128::from(other.limbs[j]) + carry;
                out[i + j] = cur as u64;
                carry = cur >> 64;
            }
            for limb in &mut out[i + end..] {
                if carry == 0 {
                    break;
                }
                let cur = u128::from(*limb) + carry;
                *limb = cur as u64;
                carry = cur >> 64;
            }
        }
        BvVal::from_limbs_unchecked(self.width, out)
    }

    pub fn ult(&self, other: &BvVal) -> bool {
        self.cmp_unsigned(other) == Ordering::Less
    }

    pub fn ule(&self, other: &BvVal) -> bool {
        self.cmp_unsigned(other) != Ordering::Greater
    }

    pub fn slt(&self, other: &BvVal) -> bool {
        match (self.msb(), other.msb()) {
            (true, false) => true,
            (false, true) => false,
            _ => self.ult(other),
        }
    }

    pub fn sle(&self, other: &BvVal) -> bool {
        !other.slt(self)
    }

    pub fn cmp_unsigned(&self, other: &BvVal) -> Ordering {
        for (a, b) in self.limbs.iter().rev().zip(other.limbs.iter().rev()) {
            match a.cmp(b) {
                Ordering::Equal => continue,
                unequal => return unequal,
            }
        }
        Ordering::Equal
    }

    /// Unsigned quotient and remainder; a zero divisor gives `(~0, self)`.
    pub fn udivrem(&self, divisor: &BvVal) -> (BvVal, BvVal) {
        debug_assert_eq!(self.width, divisor.width);
        if divisor.is_zero() {
            return (BvVal::ones(self.width), self.clone());
        }
        if let (Some(a), Some(b)) = (self.to_u64(), divisor.to_u64()) {
            return (BvVal::from_u64(a / b, self.width), BvVal::from_u64(a % b, self.width));
        }
        let mut quotient = BvVal::zero(self.width);
        let mut remainder = BvVal::zero(self.width);
        for i in (0..self.width).rev() {
            // remainder = remainder * 2 + bit; it stays below 2 * divisor, so one extra bit suffices.
            let carry = remainder.msb();
            remainder = remainder.shl_const(1);
            remainder.set_bit(0, self.bit(i));
            if carry || !remainder.ult(divisor) {
                remainder = remainder.sub(divisor);
                quotient.set_bit(i, true);
            }
        }
        (quotient, remainder)
    }

    pub fn udiv(&self, other: &BvVal) -> BvVal {
        self.udivrem(other).0
    }

    pub fn urem(&self, other: &BvVal) -> BvVal {
        self.udivrem(other).1
    }

    fn abs(&self) -> BvVal {
        if self.msb() { self.neg() } else { self.clone() }
    }

    /// SMT-LIB `bvsdiv`: truncating signed division; `x / 0` is `1` for negative `x`, else `~0`.
    pub fn sdiv(&self, other: &BvVal) -> BvVal {
        let q = self.abs().udiv(&other.abs());
        if self.msb() != other.msb() { q.neg() } else { q }
    }

    /// SMT-LIB `bvsrem`: the remainder takes the dividend's sign; `x rem 0 = x`.
    pub fn srem(&self, other: &BvVal) -> BvVal {
        let r = self.abs().urem(&other.abs());
        if self.msb() { r.neg() } else { r }
    }

    /// SMT-LIB `bvsmod`: the remainder takes the divisor's sign; `x mod 0 = x`.
    pub fn smod(&self, other: &BvVal) -> BvVal {
        let u = self.abs().urem(&other.abs());
        if u.is_zero() {
            return u;
        }
        match (self.msb(), other.msb()) {
            (false, false) => u,
            (true, false) => u.neg().add(other),
            (false, true) => u.add(other),
            (true, true) => u.neg(),
        }
    }

    /// The shift amount as a `u32`, or `None` when it is at least the width.
    fn shift_amount(&self, amount: &BvVal) -> Option<u32> {
        amount.to_u64().filter(|&a| a < u64::from(self.width)).map(|a| a as u32)
    }

    pub fn shl_const(&self, k: u32) -> BvVal {
        if k >= self.width {
            return BvVal::zero(self.width);
        }
        let (words, bits) = ((k / 64) as usize, k % 64);
        let n = self.limbs.len();
        let mut out = vec![0u64; n];
        for i in (words..n).rev() {
            let lo = self.limbs[i - words];
            out[i] = lo << bits;
            if bits != 0 && i > words {
                out[i] |= self.limbs[i - words - 1] >> (64 - bits);
            }
        }
        BvVal::from_limbs_unchecked(self.width, out)
    }

    pub fn lshr_const(&self, k: u32) -> BvVal {
        if k >= self.width {
            return BvVal::zero(self.width);
        }
        let (words, bits) = ((k / 64) as usize, k % 64);
        let n = self.limbs.len();
        let mut out = vec![0u64; n];
        for (i, slot) in out.iter_mut().enumerate().take(n - words) {
            let hi = self.limbs[i + words];
            *slot = hi >> bits;
            if bits != 0 && i + words + 1 < n {
                *slot |= self.limbs[i + words + 1] << (64 - bits);
            }
        }
        BvVal::from_limbs_unchecked(self.width, out)
    }

    pub fn ashr_const(&self, k: u32) -> BvVal {
        if !self.msb() {
            return self.lshr_const(k);
        }
        if k >= self.width {
            return BvVal::ones(self.width);
        }
        let shifted = self.lshr_const(k);
        let fill = BvVal::ones(self.width).shl_const(self.width - k);
        shifted.or(&fill)
    }

    pub fn shl(&self, amount: &BvVal) -> BvVal {
        match self.shift_amount(amount) {
            Some(k) => self.shl_const(k),
            None => BvVal::zero(self.width),
        }
    }

    pub fn lshr(&self, amount: &BvVal) -> BvVal {
        match self.shift_amount(amount) {
            Some(k) => self.lshr_const(k),
            None => BvVal::zero(self.width),
        }
    }

    pub fn ashr(&self, amount: &BvVal) -> BvVal {
        match self.shift_amount(amount) {
            Some(k) => self.ashr_const(k),
            None if self.msb() => BvVal::ones(self.width),
            None => BvVal::zero(self.width),
        }
    }

    pub fn rotate_left_const(&self, k: u32) -> BvVal {
        let k = k % self.width;
        if k == 0 {
            return self.clone();
        }
        self.shl_const(k).or(&self.lshr_const(self.width - k))
    }

    pub fn rotate_right_const(&self, k: u32) -> BvVal {
        let k = k % self.width;
        self.rotate_left_const((self.width - k) % self.width)
    }

    /// Rotation by `amount mod width` (the IR's variable rotate).
    pub fn rotate_left(&self, amount: &BvVal) -> BvVal {
        self.rotate_left_const(amount_mod(amount, self.width))
    }

    pub fn rotate_right(&self, amount: &BvVal) -> BvVal {
        self.rotate_right_const(amount_mod(amount, self.width))
    }

    /// Bits `hi..=lo`.
    pub fn extract(&self, hi: u32, lo: u32) -> BvVal {
        debug_assert!(lo <= hi && hi < self.width);
        self.lshr_const(lo).resize(hi - lo + 1)
    }

    /// `self` above `low`.
    pub fn concat(&self, low: &BvVal) -> BvVal {
        let width = self.width + low.width;
        let mut out = low.resize(width);
        let high = self.resize(width).shl_const(low.width);
        out = out.or(&high);
        out
    }

    pub fn zero_extend(&self, extra: u32) -> BvVal {
        self.resize(self.width + extra)
    }

    pub fn sign_extend(&self, extra: u32) -> BvVal {
        let wide = self.resize(self.width + extra);
        if extra == 0 || !self.msb() {
            return wide;
        }
        let fill = BvVal::ones(self.width + extra).shl_const(self.width);
        wide.or(&fill)
    }

    pub fn repeat(&self, count: u32) -> BvVal {
        let mut out = self.clone();
        for _ in 1..count {
            out = out.concat(self);
        }
        out
    }

    /// SMT-LIB2 literal: `#x...` when the width is a multiple of four, else `#b...`.
    pub fn smtlib(&self) -> String {
        let mut s = String::with_capacity(2 + self.width as usize);
        if self.width.is_multiple_of(4) {
            s.push_str("#x");
            for i in (0..self.width / 4).rev() {
                let nibble = (self.limbs[(i / 16) as usize] >> (4 * (i % 16))) & 0xf;
                s.push(char::from_digit(nibble as u32, 16).unwrap_or('?'));
            }
        } else {
            s.push_str("#b");
            for i in (0..self.width).rev() {
                s.push(if self.bit(i) { '1' } else { '0' });
            }
        }
        s
    }
}

/// `amount mod width`; the remainder is below the width, so it fits a `u32`.
fn amount_mod(amount: &BvVal, width: u32) -> u32 {
    let wide = amount.width().max(33);
    let r = amount.resize(wide).urem(&BvVal::from_u64(u64::from(width), wide));
    r.low_u64() as u32
}

/// Orders by width, then by unsigned value (a total order for map keys).
impl Ord for BvVal {
    fn cmp(&self, other: &BvVal) -> Ordering {
        self.width.cmp(&other.width).then_with(|| self.cmp_unsigned(other))
    }
}

impl PartialOrd for BvVal {
    fn partial_cmp(&self, other: &BvVal) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Debug for BvVal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:bv{}", self.smtlib(), self.width)
    }
}

impl fmt::Display for BvVal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.smtlib())
    }
}

/// Native 64-bit reference arithmetic with the same total semantics, used by the word
/// evaluator's fast path. Every value is reduced to `width <= 64` bits.
pub mod narrow {
    use super::mask64;

    pub fn sext(x: u64, w: u32) -> i64 {
        let shift = 64 - w;
        ((x << shift) as i64) >> shift
    }

    pub fn udiv(a: u64, b: u64, w: u32) -> u64 {
        a.checked_div(b).unwrap_or(mask64(w))
    }

    pub fn urem(a: u64, b: u64) -> u64 {
        if b == 0 { a } else { a % b }
    }

    fn abs(x: u64, w: u32) -> u64 {
        if sext(x, w) < 0 { x.wrapping_neg() & mask64(w) } else { x }
    }

    pub fn sdiv(a: u64, b: u64, w: u32) -> u64 {
        let negative = (sext(a, w) < 0) != (sext(b, w) < 0);
        let q = udiv(abs(a, w), abs(b, w), w);
        if negative { q.wrapping_neg() & mask64(w) } else { q }
    }

    pub fn srem(a: u64, b: u64, w: u32) -> u64 {
        let r = urem(abs(a, w), abs(b, w));
        if sext(a, w) < 0 { r.wrapping_neg() & mask64(w) } else { r }
    }

    pub fn smod(a: u64, b: u64, w: u32) -> u64 {
        let m = mask64(w);
        let u = urem(abs(a, w), abs(b, w));
        if u == 0 {
            return 0;
        }
        match (sext(a, w) < 0, sext(b, w) < 0) {
            (false, false) => u,
            (true, false) => u.wrapping_neg().wrapping_add(b) & m,
            (false, true) => u.wrapping_add(b) & m,
            (true, true) => u.wrapping_neg() & m,
        }
    }

    pub fn shl(a: u64, b: u64, w: u32) -> u64 {
        if b >= u64::from(w) { 0 } else { (a << b) & mask64(w) }
    }

    pub fn lshr(a: u64, b: u64, w: u32) -> u64 {
        if b >= u64::from(w) { 0 } else { a >> b }
    }

    pub fn ashr(a: u64, b: u64, w: u32) -> u64 {
        let s = sext(a, w);
        let k = b.min(u64::from(w) - 1);
        ((s >> k) as u64) & mask64(w)
    }

    pub fn rotl(a: u64, b: u64, w: u32) -> u64 {
        let k = (b % u64::from(w)) as u32;
        if k == 0 { a } else { ((a << k) | (a >> (w - k))) & mask64(w) }
    }

    pub fn rotr(a: u64, b: u64, w: u32) -> u64 {
        let k = (b % u64::from(w)) as u32;
        if k == 0 { a } else { ((a >> k) | (a << (w - k))) & mask64(w) }
    }

    pub fn slt(a: u64, b: u64, w: u32) -> bool {
        sext(a, w) < sext(b, w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn total_division_and_shift_corners() {
        let w = 8;
        let v = |x: u64| BvVal::from_u64(x, w);
        assert_eq!(v(7).udiv(&v(0)), v(255));
        assert_eq!(v(7).urem(&v(0)), v(7));
        assert_eq!(v(0x80).sdiv(&v(0)), v(1));
        assert_eq!(v(5).sdiv(&v(0)), v(255));
        assert_eq!(v(0x80).srem(&v(0)), v(0x80));
        assert_eq!(v(0x80).sdiv(&v(0xff)), v(0x80));
        assert_eq!(v(0x80).srem(&v(0xff)), v(0));
        assert_eq!(v(0x81).shl(&v(8)), v(0));
        assert_eq!(v(0x81).lshr(&v(200)), v(0));
        assert_eq!(v(0x81).ashr(&v(9)), v(0xff));
        assert_eq!(v(0x41).ashr(&v(9)), v(0));
        assert_eq!(v(0x81).rotate_left(&v(9)), v(0x03));
        // 242 / 38 and friends, as in the IR's arithmetic-boundary fixture.
        assert_eq!(v(242).sdiv(&v(38)), v(0));
        assert_eq!(v(242).srem(&v(38)), v(242));
        assert_eq!(v(242).rotate_left(&v(38)), v(188));
        assert_eq!(v(242).rotate_right(&v(38)), v(203));
    }

    #[test]
    fn wide_values_agree_with_u128() {
        let mut x = 0x1234_5678_9abc_def0_0fed_cba9_8765_4321u128;
        for _ in 0..200 {
            x = x.wrapping_mul(0x9e37_79b9_7f4a_7c15_0123_4567_89ab_cdef).wrapping_add(17);
            let y = x.rotate_left(37) | 1;
            let a = BvVal::from_u128(x, 128);
            let b = BvVal::from_u128(y, 128);
            let as_u128 = |v: &BvVal| u128::from(v.limbs()[0]) | (u128::from(v.limbs()[1]) << 64);
            assert_eq!(as_u128(&a.add(&b)), x.wrapping_add(y));
            assert_eq!(as_u128(&a.sub(&b)), x.wrapping_sub(y));
            assert_eq!(as_u128(&a.mul(&b)), x.wrapping_mul(y));
            assert_eq!(as_u128(&a.udiv(&b)), x / y);
            assert_eq!(as_u128(&a.urem(&b)), x % y);
            assert_eq!(as_u128(&a.sdiv(&b)), (x as i128).wrapping_div(y as i128) as u128);
            assert_eq!(as_u128(&a.srem(&b)), (x as i128).wrapping_rem(y as i128) as u128);
            let k = (y % 140) as u32;
            assert_eq!(as_u128(&a.shl_const(k)), if k >= 128 { 0 } else { x << k });
            assert_eq!(as_u128(&a.lshr_const(k)), if k >= 128 { 0 } else { x >> k });
            let ashr = if k >= 128 { ((x as i128) >> 127) as u128 } else { ((x as i128) >> k) as u128 };
            assert_eq!(as_u128(&a.ashr_const(k)), ashr);
            assert_eq!(a.ult(&b), x < y);
            assert_eq!(a.slt(&b), (x as i128) < (y as i128));
        }
    }

    #[test]
    fn literals_round_trip() {
        let v = BvVal::from_hex("00ff").unwrap();
        assert_eq!(v.width(), 16);
        assert_eq!(v.smtlib(), "#x00ff");
        assert_eq!(BvVal::from_binary("101").unwrap().smtlib(), "#b101");
        assert_eq!(BvVal::from_decimal("300", 8).unwrap(), BvVal::from_u64(44, 8));
        let big = BvVal::from_decimal("18446744073709551616", 65).unwrap();
        assert!(big.bit(64) && big.count_ones() == 1);
        assert_eq!(BvVal::from_u64(0x81, 8).concat(&BvVal::from_u64(1, 1)).low_u64(), 0x103);
        assert_eq!(BvVal::from_u64(0x81, 8).sign_extend(8).low_u64(), 0xff81);
    }
}
