//! Known-bits and unsigned-interval abstraction of terms up to 64 bits wide.
//!
//! A `Domain` over-approximates the values a term can take: every value `v` it can take
//! satisfies `v & zeros == 0`, `v & ones == ones` and `lo <= v <= hi`. Booleans are
//! one-bit values. Wider terms get the top domain of their width's low 64 bits, which
//! the rewriter never uses (it checks the width first).

use crate::bv::mask64;
#[cfg(test)]
use crate::bv::narrow;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Domain {
    pub zeros: u64,
    pub ones: u64,
    pub lo: u64,
    pub hi: u64,
}

impl Domain {
    pub fn top(width: u32) -> Domain {
        Domain { zeros: 0, ones: 0, lo: 0, hi: mask64(width) }
    }

    pub fn constant(value: u64) -> Domain {
        Domain { zeros: !value, ones: value, lo: value, hi: value }
    }

    /// The canonical domain with no members.
    pub fn empty() -> Domain {
        Domain { zeros: u64::MAX, ones: u64::MAX, lo: 1, hi: 0 }
    }

    pub fn boolean(value: Option<bool>) -> Domain {
        match value {
            Some(b) => Domain::constant(u64::from(b)).masked(1),
            None => Domain::top(1),
        }
    }

    /// Restricts the masks to `width` bits (bits above the width are known zero).
    fn masked(mut self, width: u32) -> Domain {
        let m = mask64(width);
        self.zeros = (self.zeros & m) | !m;
        self.ones &= m;
        self.hi = self.hi.min(m);
        self
    }

    /// No value satisfies the domain (only possible under contradictory assumptions).
    pub fn is_empty(&self) -> bool {
        self.lo > self.hi || self.zeros & self.ones != 0
    }

    /// The single value, when the domain has exactly one.
    pub fn value(&self) -> Option<u64> {
        if self.is_empty() {
            return None;
        }
        let v = if self.lo == self.hi {
            self.lo
        } else if self.zeros | self.ones == u64::MAX {
            self.ones
        } else {
            return None;
        };
        self.contains(v).then_some(v)
    }

    /// The smallest member, or `None` if no value satisfies both the bits and the interval.
    pub fn min_member(&self, width: u32) -> Option<u64> {
        let m = mask64(width);
        if self.is_empty() || self.lo > m || self.ones & !m != 0 {
            return None;
        }
        let free = !(self.zeros | self.ones) & m;
        let lo = self.lo;
        // Agree with `lo` on every free bit; fixed bits come from `ones`.
        let candidate = self.ones | (lo & free);
        let v = if candidate == lo {
            lo
        } else {
            // The highest bit where they differ is fixed.
            let i = 63 - (candidate ^ lo).leading_zeros();
            let below_i = (1u64 << i) - 1;
            if candidate >> i & 1 == 1 {
                // Already above `lo`: keep the prefix and clear the free bits below `i`.
                (candidate & !below_i) | (self.ones & below_i)
            } else {
                // Below `lo`: set the lowest free bit above `i` that `lo` has clear.
                let raise = free & !lo & !((2u64 << i).wrapping_sub(1));
                if raise == 0 {
                    return None;
                }
                let j = raise.trailing_zeros();
                let below_j = (1u64 << j) - 1;
                (lo & !below_j & !(1u64 << j)) | (1u64 << j) | (self.ones & below_j)
            }
        };
        self.contains(v).then_some(v)
    }

    /// The largest member, or `None` if no value satisfies both the bits and the interval.
    pub fn max_member(&self, width: u32) -> Option<u64> {
        let m = mask64(width);
        if self.is_empty() || self.lo > m || self.ones & !m != 0 {
            return None;
        }
        // `v` is a member exactly when `m - v` (its complement) is a member of the
        // flipped domain, so the flipped minimum is the complement of the maximum.
        let flipped =
            Domain { zeros: (self.ones & m) | !m, ones: self.zeros & m, lo: m - self.hi.min(m), hi: m - self.lo };
        flipped.min_member(width).map(|v| m - v)
    }

    pub fn contains(&self, v: u64) -> bool {
        v & self.zeros == 0 && v & self.ones == self.ones && self.lo <= v && v <= self.hi
    }

    /// Intersects two sound abstractions of the same term.
    pub fn meet(self, other: Domain, width: u32) -> Domain {
        Domain {
            zeros: self.zeros | other.zeros,
            ones: self.ones | other.ones,
            lo: self.lo.max(other.lo),
            hi: self.hi.min(other.hi),
        }
        .normalize(width)
    }

    /// Exchanges information between the bit and interval views: the interval ends
    /// become the extreme members, and the bits above their highest difference become
    /// known. A domain without members becomes [`Domain::empty`], so `is_empty` is exact
    /// on every normalized domain.
    pub fn normalize(mut self, width: u32) -> Domain {
        self = self.masked(width);
        let (Some(lo), Some(hi)) = (self.min_member(width), self.max_member(width)) else {
            return Domain::empty();
        };
        let m = mask64(width);
        self.lo = lo;
        self.hi = hi;
        // Both ends are members, so they agree with every bit fixed here.
        let differ = lo ^ hi;
        let fixed = if differ == 0 { u64::MAX } else { !(u64::MAX >> differ.leading_zeros()) };
        self.ones |= lo & fixed & m;
        self.zeros |= !lo & fixed;
        self.zeros |= !m;
        self
    }

    /// Number of members.
    pub fn count(&self, width: u32) -> u128 {
        if self.is_empty() {
            return 0;
        }
        let below_lo = self.lo.checked_sub(1).map_or(0, |x| self.fitting_up_to(x, width));
        self.fitting_up_to(self.hi, width).saturating_sub(below_lo)
    }

    /// Number of `width`-bit values `v <= x` that agree with the known bits.
    fn fitting_up_to(&self, x: u64, width: u32) -> u128 {
        let m = mask64(width);
        if self.ones & !m != 0 {
            return 0;
        }
        let free = !(self.zeros | self.ones) & m;
        let x = x.min(m);
        let mut n = 0u128;
        // Walk `x` from the top bit, counting the values that first drop below it at
        // each set bit of `x`; stop once no value can follow `x`'s prefix.
        for i in (0..width.min(u64::BITS)).rev() {
            let bit = 1u64 << i;
            if x & bit != 0 {
                if self.ones & bit == 0 {
                    n += 1u128 << (free & (bit - 1)).count_ones();
                }
                if self.zeros & bit != 0 {
                    return n;
                }
            } else if self.ones & bit != 0 {
                return n;
            }
        }
        n + 1
    }

    /// Every value of the domain in increasing order, if there are at most `limit`.
    pub fn values(&self, width: u32, limit: u64) -> Option<Vec<u64>> {
        let count = self.count(width);
        if count > u128::from(limit) {
            return None;
        }
        self.collect_values(width, count as u64, || false)
    }

    /// The exhaustive solver already counted the members. Avoid reserving
    /// the entire domain (32 GiB for BV32) before cancellation can be polled.
    pub(crate) fn collect_values(
        &self,
        width: u32,
        count: u64,
        mut cancelled: impl FnMut() -> bool,
    ) -> Option<Vec<u64>> {
        let mut out = Vec::with_capacity(count.min(65_536) as usize);
        let mut next = self.min_member(width);
        while let Some(v) = next {
            if out.len().is_multiple_of(1024) && cancelled() {
                return None;
            }
            out.push(v);
            next = match v.checked_add(1) {
                Some(lo) if v < self.hi => Domain { lo, ..*self }.min_member(width),
                _ => None,
            };
        }
        Some(out)
    }
}

fn known(d: &Domain, width: u32) -> u64 {
    (d.zeros | d.ones) & mask64(width)
}

/// Known bits of `a + b + carry` (LLVM's `KnownBits::computeForAddCarry`).
fn add_known(a: &Domain, b: &Domain, carry_zero: bool, carry_one: bool, width: u32) -> (u64, u64) {
    let m = mask64(width);
    let possible_sum_zero = (!a.zeros & m).wrapping_add(!b.zeros & m).wrapping_add(u64::from(!carry_zero)) & m;
    let possible_sum_one = a.ones.wrapping_add(b.ones).wrapping_add(u64::from(carry_one)) & m;
    let carry_known_zero = !(possible_sum_zero ^ a.zeros ^ b.zeros) & m;
    let carry_known_one = (possible_sum_one ^ a.ones ^ b.ones) & m;
    let known_all = known(a, width) & known(b, width) & (carry_known_zero | carry_known_one);
    (!possible_sum_one & known_all, possible_sum_one & known_all)
}

/// Operations on a domain without members (an unreachable context) give no members.
fn any_empty(ds: &[&Domain]) -> bool {
    ds.iter().any(|d| d.is_empty())
}

fn from_bits(zeros: u64, ones: u64, width: u32) -> Domain {
    Domain { zeros, ones, lo: 0, hi: mask64(width) }.normalize(width)
}

fn interval(lo: u64, hi: u64, width: u32) -> Domain {
    Domain { zeros: 0, ones: 0, lo, hi }.normalize(width)
}

pub fn not(a: &Domain, width: u32) -> Domain {
    if any_empty(&[a]) {
        return Domain::empty();
    }
    let m = mask64(width);
    Domain { zeros: a.ones, ones: a.zeros & m, lo: m - a.hi, hi: m - a.lo }.normalize(width)
}

pub fn and(a: &Domain, b: &Domain, width: u32) -> Domain {
    if any_empty(&[a, b]) {
        return Domain::empty();
    }
    from_bits(a.zeros | b.zeros, a.ones & b.ones, width).meet(interval(0, a.hi.min(b.hi), width), width)
}

pub fn or(a: &Domain, b: &Domain, width: u32) -> Domain {
    if any_empty(&[a, b]) {
        return Domain::empty();
    }
    from_bits(a.zeros & b.zeros, a.ones | b.ones, width).meet(interval(a.lo.max(b.lo), mask64(width), width), width)
}

pub fn xor(a: &Domain, b: &Domain, width: u32) -> Domain {
    if any_empty(&[a, b]) {
        return Domain::empty();
    }
    let zeros = (a.zeros & b.zeros) | (a.ones & b.ones);
    let ones = (a.ones & b.zeros) | (a.zeros & b.ones);
    from_bits(zeros, ones, width)
}

pub fn add(a: &Domain, b: &Domain, width: u32) -> Domain {
    if any_empty(&[a, b]) {
        return Domain::empty();
    }
    let (zeros, ones) = add_known(a, b, true, false, width);
    let mut d = from_bits(zeros, ones, width);
    let (lo, hi) = (u128::from(a.lo) + u128::from(b.lo), u128::from(a.hi) + u128::from(b.hi));
    if hi <= u128::from(mask64(width)) {
        d = d.meet(interval(lo as u64, hi as u64, width), width);
    }
    d
}

pub fn sub(a: &Domain, b: &Domain, width: u32) -> Domain {
    if any_empty(&[a, b]) {
        return Domain::empty();
    }
    let nb = not(b, width);
    let (zeros, ones) = add_known(a, &nb, false, true, width);
    let mut d = from_bits(zeros, ones, width);
    if a.lo >= b.hi {
        d = d.meet(interval(a.lo - b.hi, a.hi - b.lo, width), width);
    }
    d
}

pub fn neg(a: &Domain, width: u32) -> Domain {
    sub(&Domain::constant(0).normalize(width), a, width)
}

pub fn mul(a: &Domain, b: &Domain, width: u32) -> Domain {
    if any_empty(&[a, b]) {
        return Domain::empty();
    }
    let tz = |d: &Domain| (d.zeros | !mask64(width)).trailing_ones().min(width);
    let low_zeros = (tz(a) + tz(b)).min(64);
    let zeros = if low_zeros >= 64 { u64::MAX } else { (1u64 << low_zeros) - 1 };
    let mut d = from_bits(zeros, 0, width);
    let hi = u128::from(a.hi) * u128::from(b.hi);
    if hi <= u128::from(mask64(width)) {
        d = d.meet(interval(a.lo.wrapping_mul(b.lo), hi as u64, width), width);
    }
    d
}

pub fn udiv(a: &Domain, b: &Domain, width: u32) -> Domain {
    if any_empty(&[a, b]) {
        return Domain::empty();
    }
    match a.hi.checked_div(b.lo) {
        // A nonzero divisor: the quotient lies between the extreme ratios.
        Some(hi) => interval(a.lo / b.hi, hi, width),
        // The divisor may be zero, which yields all ones.
        None => interval(a.lo.checked_div(b.hi).unwrap_or(mask64(width)), mask64(width), width),
    }
}

pub fn urem(a: &Domain, b: &Domain, width: u32) -> Domain {
    if any_empty(&[a, b]) {
        return Domain::empty();
    }
    let hi = if b.lo > 0 { a.hi.min(b.hi - 1) } else { a.hi };
    interval(0, hi, width)
}

pub fn lshr(a: &Domain, b: &Domain, width: u32) -> Domain {
    if any_empty(&[a, b]) {
        return Domain::empty();
    }
    let w = u64::from(width);
    let lo = if b.hi >= w { 0 } else { a.lo >> b.hi };
    let hi = if b.lo >= w { 0 } else { a.hi >> b.lo };
    interval(lo, hi, width)
}

pub fn ite(c: &Domain, t: &Domain, e: &Domain, width: u32) -> Domain {
    if c.is_empty() {
        return Domain::empty();
    }
    match c.value() {
        Some(1) => *t,
        Some(_) => *e,
        None if t.is_empty() => *e,
        None if e.is_empty() => *t,
        None => Domain { zeros: t.zeros & e.zeros, ones: t.ones & e.ones, lo: t.lo.min(e.lo), hi: t.hi.max(e.hi) }
            .normalize(width),
    }
}

pub fn extract(a: &Domain, hi: u32, lo: u32) -> Domain {
    if a.is_empty() {
        return Domain::empty();
    }
    let width = hi - lo + 1;
    let d = from_bits(a.zeros >> lo, a.ones >> lo, width);
    if lo == 0 && a.hi <= mask64(width) { d.meet(interval(a.lo, a.hi, width), width) } else { d }
}

pub fn concat(high: &Domain, low: &Domain, low_width: u32, width: u32) -> Domain {
    if any_empty(&[high, low]) {
        return Domain::empty();
    }
    let zeros = (high.zeros << low_width) | (low.zeros & mask64(low_width));
    let ones = (high.ones << low_width) | low.ones;
    let d = from_bits(zeros, ones, width);
    let lo = high.lo << low_width;
    let hi = (high.hi << low_width) | mask64(low_width);
    d.meet(interval(lo, hi, width), width)
}

pub fn sign_extend(a: &Domain, from: u32, to: u32) -> Domain {
    if a.is_empty() {
        return Domain::empty();
    }
    let sign = 1u64 << (from - 1);
    let ext = mask64(to) & !mask64(from);
    let (mut zeros, mut ones) = (a.zeros & mask64(from), a.ones & mask64(from));
    if a.zeros & sign != 0 {
        zeros |= ext;
    } else if a.ones & sign != 0 {
        ones |= ext;
    }
    let mut d = from_bits(zeros, ones, to);
    if a.hi < sign {
        d = d.meet(interval(a.lo, a.hi, to), to);
    }
    d
}

/// Decides `a <u b` when the domains allow it.
pub fn ult(a: &Domain, b: &Domain) -> Option<bool> {
    if any_empty(&[a, b]) {
        None
    } else if a.hi < b.lo {
        Some(true)
    } else if a.lo >= b.hi {
        Some(false)
    } else {
        None
    }
}

/// Decides `a <s b` for `width`-bit values when the domains allow it.
pub fn slt(a: &Domain, b: &Domain, width: u32) -> Option<bool> {
    if any_empty(&[a, b]) {
        return None;
    }
    // Flipping the sign bit maps the signed order onto the unsigned one. An interval
    // stays contiguous under the flip only when it lies within one sign half.
    let sign = 1u64 << (width - 1);
    let flip = |d: &Domain| (d.hi < sign || d.lo >= sign).then_some((d.lo ^ sign, d.hi ^ sign));
    let ((alo, ahi), (blo, bhi)) = (flip(a)?, flip(b)?);
    if ahi < blo {
        Some(true)
    } else if alo >= bhi {
        Some(false)
    } else {
        None
    }
}

/// Decides `a = b` when the domains allow it.
pub fn eq(a: &Domain, b: &Domain) -> Option<bool> {
    if any_empty(&[a, b]) {
        return None;
    }
    if let (Some(x), Some(y)) = (a.value(), b.value()) {
        return Some(x == y);
    }
    if (a.zeros & b.ones) != 0 || (a.ones & b.zeros) != 0 || a.hi < b.lo || b.hi < a.lo {
        return Some(false);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domains(width: u32) -> Vec<(Domain, Vec<u64>)> {
        // Small explicit sets abstracted exactly, so transfer soundness can be checked by brute force.
        let m = mask64(width);
        let sets: Vec<Vec<u64>> = vec![
            vec![0],
            vec![1, 3],
            vec![2, 6, 7],
            vec![m, m - 1],
            vec![0, m],
            (0..=m.min(15)).collect(),
            vec![5, 9, 12],
        ];
        sets.into_iter()
            .map(|set| {
                let set: Vec<u64> = set.into_iter().map(|v| v & m).collect();
                let ones = set.iter().fold(m, |acc, v| acc & v);
                let zeros = set.iter().fold(m, |acc, v| acc & !v) | !m;
                let lo = *set.iter().min().unwrap_or(&0);
                let hi = *set.iter().max().unwrap_or(&0);
                (Domain { zeros, ones, lo, hi }.normalize(width), set)
            })
            .collect()
    }

    #[test]
    fn transfer_functions_are_sound_on_small_sets() {
        for width in [1, 3, 4, 8] {
            let m = mask64(width);
            let ds = domains(width);
            for (da, sa) in &ds {
                for &x in sa {
                    assert!(da.contains(x), "abstraction of {sa:?} misses {x}");
                    assert!(not(da, width).contains(!x & m));
                    assert!(neg(da, width).contains(x.wrapping_neg() & m));
                    assert!(extract(da, width - 1, 0).contains(x));
                    assert!(
                        sign_extend(da, width, width + 3).contains((narrow::sext(x, width) as u64) & mask64(width + 3))
                    );
                }
                for (db, sb) in &ds {
                    for &x in sa {
                        for &y in sb {
                            let checks = [
                                (and(da, db, width), x & y),
                                (or(da, db, width), x | y),
                                (xor(da, db, width), x ^ y),
                                (add(da, db, width), x.wrapping_add(y) & m),
                                (sub(da, db, width), x.wrapping_sub(y) & m),
                                (mul(da, db, width), x.wrapping_mul(y) & m),
                                (udiv(da, db, width), narrow::udiv(x, y, width)),
                                (urem(da, db, width), narrow::urem(x, y)),
                                (lshr(da, db, width), narrow::lshr(x, y, width)),
                            ];
                            for (i, (d, v)) in checks.iter().enumerate() {
                                assert!(d.contains(*v), "op {i} width {width}: {x} {y} -> {v} not in {d:?}");
                            }
                            let cat = concat(da, db, width, 2 * width);
                            assert!(cat.contains((x << width) | y));
                            if let Some(r) = ult(da, db) {
                                assert_eq!(r, x < y);
                            }
                            if let Some(r) = slt(da, db, width) {
                                assert_eq!(r, narrow::slt(x, y, width));
                            }
                            if let Some(r) = eq(da, db) {
                                assert_eq!(r, x == y);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn cancelled_bv32_enumeration_does_not_publish_a_partial_domain() {
        let d = Domain::top(32);
        let mut started = false;
        let values = d.collect_values(32, 1 << 32, || std::mem::replace(&mut started, true));
        assert!(values.is_none());
    }

    #[test]
    fn values_enumerate_exactly_the_members() {
        let d = Domain { zeros: 0b1000_0011, ones: 0b0100_0000, lo: 70, hi: 120 }.normalize(8);
        let vals = d.values(8, 1000).unwrap();
        let brute: Vec<u64> = (0..256).filter(|&v| d.contains(v)).collect();
        assert_eq!(vals, brute);
        assert_eq!(d.count(8), vals.len() as u128);
        // Wider terms are abstracted by their low 64 bits.
        assert_eq!(Domain::top(65).count(65), 1u128 << 64);
        assert_eq!(Domain::constant(7).values(65, 1), Some(vec![7]));
    }

    /// Every domain of `width` bits, normalized and deduplicated (including inconsistent
    /// inputs, which normalize to [`Domain::empty`]).
    fn all_normalized(width: u32) -> Vec<Domain> {
        let m = mask64(width);
        let mut out = Vec::new();
        for zeros in 0..=m {
            for ones in 0..=m {
                for lo in 0..=m {
                    for hi in 0..=m {
                        let d = Domain { zeros, ones, lo, hi }.normalize(width);
                        if !out.contains(&d) {
                            out.push(d);
                        }
                    }
                }
            }
        }
        out
    }

    #[test]
    fn normalize_keeps_exactly_the_members_and_exposes_emptiness() {
        for width in [1u32, 2, 3] {
            let m = mask64(width);
            for zeros in 0..=m {
                for ones in 0..=m {
                    for lo in 0..=m {
                        for hi in 0..=m {
                            let d = Domain { zeros: zeros | !m, ones, lo, hi };
                            let n = d.normalize(width);
                            let members: Vec<u64> = (0..=m).filter(|&v| d.contains(v)).collect();
                            assert_eq!((0..=m).filter(|&v| n.contains(v)).collect::<Vec<_>>(), members, "{d:?}");
                            assert_eq!(n.is_empty(), members.is_empty(), "{d:?} -> {n:?}");
                            if let (Some(&first), Some(&last)) = (members.first(), members.last()) {
                                assert_eq!((n.lo, n.hi), (first, last), "{d:?}");
                            }
                            assert_eq!(n.values(width, 64), Some(members), "{d:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn operations_over_any_domain_contain_every_result_and_keep_emptiness() {
        let width = 2;
        let m = mask64(width);
        let ds = all_normalized(width);
        let members = |d: &Domain| (0..=m).filter(|&v| d.contains(v)).collect::<Vec<u64>>();
        let empty = Domain::empty();
        for a in &ds {
            for x in members(a) {
                assert!(not(a, width).contains(!x & m));
                assert!(extract(a, 0, 0).contains(x & 1));
            }
            for b in &ds {
                for x in members(a) {
                    for y in members(b) {
                        let checks = [
                            (and(a, b, width), x & y),
                            (or(a, b, width), x | y),
                            (xor(a, b, width), x ^ y),
                            (add(a, b, width), x.wrapping_add(y) & m),
                            (sub(a, b, width), x.wrapping_sub(y) & m),
                            (mul(a, b, width), x.wrapping_mul(y) & m),
                            (udiv(a, b, width), narrow::udiv(x, y, width)),
                            (urem(a, b, width), narrow::urem(x, y)),
                            (lshr(a, b, width), narrow::lshr(x, y, width)),
                        ];
                        for (i, (d, v)) in checks.iter().enumerate() {
                            assert!(d.contains(*v), "op {i}: {x} {y} -> {v} not in {d:?} ({a:?}, {b:?})");
                        }
                    }
                }
                for op in [and, or, xor, add, sub, mul, udiv, urem, lshr] {
                    assert!(op(a, &empty, width).is_empty() && op(&empty, b, width).is_empty());
                }
                assert_eq!((ult(a, &empty), slt(&empty, b, width), eq(a, &empty)), (None, None, None));
            }
        }
    }

    #[test]
    fn membership_queries_agree_with_the_members() {
        for width in [1u32, 2, 3, 4] {
            let m = mask64(width);
            // Masks and bounds may also reach one bit beyond the width.
            let wide = 2 * m + 1;
            for zeros in 0..=wide {
                for ones in 0..=wide {
                    for lo in 0..=wide {
                        for hi in 0..=wide {
                            let d = Domain { zeros: zeros | !wide, ones, lo, hi };
                            let members: Vec<u64> = (0..=m).filter(|&v| d.contains(v)).collect();
                            assert_eq!(d.min_member(width), members.first().copied(), "{d:?}");
                            assert_eq!(d.max_member(width), members.last().copied(), "{d:?}");
                            assert_eq!(d.count(width), members.len() as u128, "{d:?}");
                            assert_eq!(d.values(width, members.len() as u64).as_ref(), Some(&members), "{d:?}");
                            if let Some(fewer) = (members.len() as u64).checked_sub(1) {
                                assert_eq!(d.values(width, fewer), None, "{d:?}");
                            }
                            if let Some(v) = d.value().filter(|_| d.hi <= m) {
                                assert_eq!(members, [v], "{d:?}");
                            }
                        }
                    }
                }
            }
        }
    }
}
