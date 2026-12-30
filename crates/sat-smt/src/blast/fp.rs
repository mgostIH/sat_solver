//! Layer 3: floating-point operators as circuits over their encodings.
//!
//! Operands are unpacked into NaN/infinity/zero flags, a sign, a two's-complement
//! exponent of the leading significand bit and a normalized significand (subnormals
//! normalized with a leading-zero shifter), in the style of SymFPU. Arithmetic
//! computes an exact or sticky-bit-correct significand with the blaster's adders,
//! multiplier, divider and shifters, and one rounding circuit packs every result,
//! including gradual underflow, overflow per rounding mode, and the exception flags.
//! Special operands select fixed results last. NaN results are the canonical NaN.

use sat_types::Lit;

use super::{Blast, Blaster, Sink, bits_for};
use crate::bv::{BvVal, mask64};
use crate::fp::{Format, FpOp, Rounded};
use crate::term::{Sort, Term, Terms};

/// An unpacked operand.
struct Unpacked {
    nan: Lit,
    inf: Lit,
    zero: Lit,
    sign: Lit,
    /// Exponent of the leading significand bit (meaningful for finite nonzero values).
    exp: Vec<Lit>,
    /// `sb` bits with the leading bit set (for finite nonzero values).
    sig: Vec<Lit>,
}

/// Exception flags of one circuit.
#[derive(Clone, Copy)]
struct Flags {
    invalid: Lit,
    divzero: Lit,
    overflow: Lit,
    inexact: Lit,
    tiny_before: Lit,
    tiny_after: Lit,
}

/// One-hot rounding-mode tests.
#[derive(Clone, Copy)]
struct Mode {
    rne: Lit,
    rna: Lit,
    rtp: Lit,
    rtn: Lit,
}

/// Exponent words wide enough for every intermediate exponent of format `f`.
fn exp_width(f: Format) -> usize {
    f.eb as usize + 3 + bits_for(2 * f.sb as usize + 8)
}

impl<S: Sink> Blaster<S> {
    // ------------------------------------------------------------------
    // Words

    fn int_word(&self, v: i64, width: usize) -> Vec<Lit> {
        self.const_bits(&BvVal::from_u64(v as u64 & mask64(width as u32), width as u32))
    }

    fn zext_word(&self, v: &[Lit], width: usize) -> Vec<Lit> {
        let mut out = v.to_vec();
        out.resize(width, !self.t);
        out
    }

    fn sext_word(&self, v: &[Lit], width: usize) -> Vec<Lit> {
        let mut out = v.to_vec();
        let sign = v[v.len() - 1];
        out.resize(width, sign);
        out
    }

    fn mux_word(&mut self, c: Lit, a: &[Lit], b: &[Lit]) -> Blast<Vec<Lit>> {
        a.iter().zip(b).map(|(&x, &y)| self.ite(c, x, y)).collect()
    }

    fn any(&mut self, v: &[Lit]) -> Blast<Lit> {
        self.or_all(v)
    }

    fn all(&mut self, v: &[Lit]) -> Blast<Lit> {
        self.and_all(v)
    }

    /// `v` shifted left until its top bit is set (a nonzero `v`), and the shift.
    fn normalize(&mut self, v: &[Lit]) -> Blast<(Vec<Lit>, Vec<Lit>)> {
        let n = v.len();
        let stages = bits_for(n);
        let mut value = v.to_vec();
        let mut count = vec![!self.t; stages.max(1)];
        for j in (0..stages).rev() {
            let k = 1usize << j;
            if k >= n {
                continue;
            }
            let top_zero = self.is_zero(&value[n - k..])?;
            let shifted: Vec<Lit> = (0..n).map(|i| if i >= k { value[i - k] } else { !self.t }).collect();
            value = self.mux_word(top_zero, &shifted, &value)?;
            count[j] = top_zero;
        }
        Ok((value, count))
    }

    /// `v >> amount` and whether a set bit was shifted out.
    fn shr_sticky(&mut self, v: &[Lit], amount: &[Lit]) -> Blast<(Vec<Lit>, Lit)> {
        let ones = vec![self.t; v.len()];
        let kept_mask = self.shift(&ones, amount, true, !self.t)?;
        let dropped = v.iter().zip(&kept_mask).map(|(&b, &m)| self.and(b, !m)).collect::<Blast<Vec<_>>>()?;
        let lost = self.any(&dropped)?;
        Ok((self.shift(v, amount, false, !self.t)?, lost))
    }

    fn mode(&mut self, rm: &[Lit]) -> Blast<Mode> {
        Ok(Mode {
            rne: self.equal_const(rm, 0)?,
            rna: self.equal_const(rm, 1)?,
            rtp: self.equal_const(rm, 2)?,
            rtn: self.equal_const(rm, 3)?,
        })
    }

    fn increments(&mut self, m: Mode, sign: Lit, lsb: Lit, guard: Lit, rest: Lit) -> Blast<Lit> {
        let away = self.or(guard, rest)?;
        let tie_or_odd = self.or(rest, lsb)?;
        let even = self.and(guard, tie_or_odd)?;
        let rne = self.and(m.rne, even)?;
        let rna = self.and(m.rna, guard)?;
        let up = self.and(!sign, away)?;
        let rtp = self.and(m.rtp, up)?;
        let down = self.and(sign, away)?;
        let rtn = self.and(m.rtn, down)?;
        self.or_all(&[rne, rna, rtp, rtn])
    }

    // ------------------------------------------------------------------
    // Encodings

    fn unpack(&mut self, f: Format, bits: &[Lit], ew: usize) -> Blast<Unpacked> {
        let p = f.frac_bits() as usize;
        let frac = &bits[..p];
        let field = &bits[p..p + f.eb as usize];
        let sign = bits[bits.len() - 1];
        let field_zero = self.is_zero(field)?;
        let field_ones = self.all(field)?;
        let frac_zero = self.is_zero(frac)?;
        let nan = self.and(field_ones, !frac_zero)?;
        let inf = self.and(field_ones, frac_zero)?;
        let zero = self.and(field_zero, frac_zero)?;
        let mut sig0 = frac.to_vec();
        sig0.push(!field_zero);
        let (sig, lz) = self.normalize(&sig0)?;
        let biased = self.zext_word(field, ew);
        let bias = self.int_word(f.bias(), ew);
        let normal_exp = self.sub(&biased, &bias)?;
        let emin = self.int_word(f.emin(), ew);
        let base = self.mux_word(field_zero, &emin, &normal_exp)?;
        let lz = self.zext_word(&lz, ew);
        let exp = self.sub(&base, &lz)?;
        Ok(Unpacked { nan, inf, zero, sign, exp, sig })
    }

    fn nan_word(&self, f: Format) -> Vec<Lit> {
        self.const_bits(&f.nan())
    }

    fn special_word(&self, f: Format, sign: Lit, field_ones: bool) -> Vec<Lit> {
        let mut out = vec![!self.t; f.frac_bits() as usize];
        out.extend(std::iter::repeat_n(self.constant(field_ones), f.eb as usize));
        out.push(sign);
        out
    }

    fn inf_word(&self, f: Format, sign: Lit) -> Vec<Lit> {
        self.special_word(f, sign, true)
    }

    fn zero_word(&self, f: Format, sign: Lit) -> Vec<Lit> {
        self.special_word(f, sign, false)
    }

    /// Rounds `(-1)^sign * (sig + sticky) * 2^(exp - (sig.len() - 1))` into `f`, where
    /// `sig` has its top bit set and at least `sb + 2` bits, and `exp` is an `ew`-bit
    /// signed exponent of that top bit.
    fn round(
        &mut self,
        f: Format,
        m: Mode,
        sign: Lit,
        exp: &[Lit],
        sig: &[Lit],
        sticky: Lit,
    ) -> Blast<(Vec<Lit>, Flags)> {
        let ew = exp.len();
        let n = sig.len();
        let sb = f.sb as usize;
        debug_assert!(n >= sb + 2);
        let emin = self.int_word(f.emin(), ew);
        let tiny = self.less(exp, &emin, true, false)?;
        // Gradual underflow: shift right to the least normal exponent.
        let gap = self.sub(&emin, exp)?;
        let zero = self.int_word(0, ew);
        let d = self.mux_word(tiny, &gap, &zero)?;
        let (shifted, lost) = self.shr_sticky(sig, &d)?;
        let sticky_all = self.or(sticky, lost)?;
        let kept = shifted[n - sb..].to_vec();
        let guard = shifted[n - sb - 1];
        let low = self.any(&shifted[..n - sb - 1])?;
        let rest = self.or(low, sticky_all)?;
        let inc = self.increments(m, sign, kept[0], guard, rest)?;
        let wide = self.zext_word(&kept, sb + 1);
        let mut one = vec![!self.t; sb + 1];
        one[0] = inc;
        let rounded = self.add(&wide, &one)?;
        let carry = rounded[sb];
        let sig_final = self.mux_word(carry, &rounded[1..=sb], &rounded[..sb])?;
        let base = self.mux_word(tiny, &emin, exp)?;
        let one_exp = self.int_word(1, ew);
        let bumped = self.add(&base, &one_exp)?;
        let e_final = self.mux_word(carry, &bumped, &base)?;
        let normal = sig_final[sb - 1];
        let emax = self.int_word(f.bias(), ew);
        let above = self.less(&emax, &e_final, true, false)?;
        let overflow = self.and(normal, above)?;
        let bias = self.int_word(f.bias(), ew);
        let biased = self.add(&e_final, &bias)?;
        let eb = f.eb as usize;
        let no_field = vec![!self.t; eb];
        let field = self.mux_word(normal, &biased[..eb], &no_field)?;
        let frac = sig_final[..sb - 1].to_vec();
        // Overflow to infinity or to the largest finite value.
        let up = self.and(m.rtp, !sign)?;
        let down = self.and(m.rtn, sign)?;
        let to_inf = self.or_all(&[m.rne, m.rna, up, down])?;
        let mut big_field = vec![self.t; eb];
        big_field[0] = to_inf;
        let big_frac = vec![!to_inf; sb - 1];
        let field = self.mux_word(overflow, &big_field, &field)?;
        let frac = self.mux_word(overflow, &big_frac, &frac)?;
        let mut bits = frac;
        bits.extend(field);
        bits.push(sign);
        let inexact = self.or_all(&[guard, rest, overflow])?;
        // Tininess after rounding: just below the least normal, rounding to the target
        // precision with an unbounded exponent may still reach it.
        let kept_u = &sig[n - sb..];
        let guard_u = sig[n - sb - 1];
        let low_u = self.any(&sig[..n - sb - 1])?;
        let rest_u = self.or(low_u, sticky)?;
        let inc_u = self.increments(m, sign, kept_u[0], guard_u, rest_u)?;
        let full = self.all(kept_u)?;
        let carry_u = self.and(inc_u, full)?;
        let below = self.int_word(f.emin() - 1, ew);
        let just_below = self.equal(exp, &below)?;
        let reaches = self.and(just_below, carry_u)?;
        let tiny_after = self.and(tiny, !reaches)?;
        let flags = Flags { invalid: !self.t, divzero: !self.t, overflow, inexact, tiny_before: tiny, tiny_after };
        Ok((bits, flags))
    }

    /// `flags` where `live` holds, none elsewhere, plus `invalid` and `divzero`.
    fn mask_flags(&mut self, flags: Flags, live: Lit, invalid: Lit, divzero: Lit) -> Blast<Flags> {
        Ok(Flags {
            invalid,
            divzero,
            overflow: self.and(live, flags.overflow)?,
            inexact: self.and(live, flags.inexact)?,
            tiny_before: self.and(live, flags.tiny_before)?,
            tiny_after: self.and(live, flags.tiny_after)?,
        })
    }

    // ------------------------------------------------------------------
    // Arithmetic

    /// The exact sum of two finite nonzero terms with `q`-bit normalized significands,
    /// as a sign, the exponent of the top bit of a `q + 4`-bit normalized significand
    /// (shifted-out bits folded into its last bit), and whether it cancelled to zero.
    fn add_core(
        &mut self,
        a: (Lit, &[Lit], &[Lit]),
        b: (Lit, &[Lit], &[Lit]),
    ) -> Blast<(Lit, Vec<Lit>, Vec<Lit>, Lit)> {
        let ((sa, ea, ma), (sb_, eb_, mb)) = (a, b);
        let q = ma.len();
        let exp_greater = self.less(eb_, ea, true, false)?;
        let exp_equal = self.equal(ea, eb_)?;
        let sig_ge = self.less(mb, ma, false, true)?;
        let tie_ge = self.and(exp_equal, sig_ge)?;
        let a_big = self.or(exp_greater, tie_ge)?;
        let (s_big, s_small) = (self.ite(a_big, sa, sb_)?, self.ite(a_big, sb_, sa)?);
        let e_big = self.mux_word(a_big, ea, eb_)?;
        let e_small = self.mux_word(a_big, eb_, ea)?;
        let m_big = self.mux_word(a_big, ma, mb)?;
        let m_small = self.mux_word(a_big, mb, ma)?;
        let d = self.sub(&e_big, &e_small)?;
        // Three guard bits below the significands, one carry bit above.
        let pad = |v: &[Lit], t: Lit| -> Vec<Lit> {
            let mut out = vec![!t; 3];
            out.extend_from_slice(v);
            out.push(!t);
            out
        };
        let big = pad(&m_big, self.t);
        let small = pad(&m_small, self.t);
        let (mut shifted, lost) = self.shr_sticky(&small, &d)?;
        shifted[0] = self.or(shifted[0], lost)?;
        let same = self.xnor(s_big, s_small)?;
        let total = self.add(&big, &shifted)?;
        let diff = self.sub(&big, &shifted)?;
        let r = self.mux_word(same, &total, &diff)?;
        let cancel = self.is_zero(&r)?;
        let (rn, lz) = self.normalize(&r)?;
        let ew = e_big.len();
        let one = self.int_word(1, ew);
        let top = self.add(&e_big, &one)?;
        let lz = self.zext_word(&lz, ew);
        let exp = self.sub(&top, &lz)?;
        debug_assert_eq!(rn.len(), q + 4);
        Ok((s_big, exp, rn, cancel))
    }

    fn fp_add(&mut self, f: Format, rm: &[Lit], x: &[Lit], y: &[Lit], negate: bool) -> Blast<(Vec<Lit>, Flags)> {
        let ew = exp_width(f);
        let m = self.mode(rm)?;
        let ux = self.unpack(f, x, ew)?;
        let uy = self.unpack(f, y, ew)?;
        let sy = if negate { !uy.sign } else { uy.sign };
        let mut y_signed = y.to_vec();
        let last = y_signed.len() - 1;
        y_signed[last] = sy;
        let opposite = self.xor(ux.sign, sy)?;
        let both_inf = self.and(ux.inf, uy.inf)?;
        let invalid = self.and(both_inf, opposite)?;
        let nan = self.or_all(&[ux.nan, uy.nan, invalid])?;
        let any_inf = self.or(ux.inf, uy.inf)?;
        let inf_sign = self.ite(ux.inf, ux.sign, sy)?;
        let both_zero = self.and(ux.zero, uy.zero)?;
        let zero_sign = self.ite(opposite, m.rtn, ux.sign)?;
        let (sign, exp, sig, cancel) = self.add_core((ux.sign, &ux.exp, &ux.sig), (sy, &uy.exp, &uy.sig))?;
        let (rounded, flags) = self.round(f, m, sign, &exp, &sig, !self.t)?;
        let cancelled = self.zero_word(f, m.rtn);
        let mut out = self.mux_word(cancel, &cancelled, &rounded)?;
        out = self.mux_word(uy.zero, x, &out)?;
        out = self.mux_word(ux.zero, &y_signed, &out)?;
        let zeros = self.zero_word(f, zero_sign);
        out = self.mux_word(both_zero, &zeros, &out)?;
        let infs = self.inf_word(f, inf_sign);
        out = self.mux_word(any_inf, &infs, &out)?;
        let nans = self.nan_word(f);
        out = self.mux_word(nan, &nans, &out)?;
        let special = self.or_all(&[nan, any_inf, ux.zero, uy.zero, cancel])?;
        let flags = self.mask_flags(flags, !special, invalid, !self.t)?;
        Ok((out, flags))
    }

    fn fp_mul(&mut self, f: Format, rm: &[Lit], x: &[Lit], y: &[Lit]) -> Blast<(Vec<Lit>, Flags)> {
        let ew = exp_width(f);
        let m = self.mode(rm)?;
        let ux = self.unpack(f, x, ew)?;
        let uy = self.unpack(f, y, ew)?;
        let sign = self.xor(ux.sign, uy.sign)?;
        let inf_zero = self.and(ux.inf, uy.zero)?;
        let zero_inf = self.and(ux.zero, uy.inf)?;
        let invalid = self.or(inf_zero, zero_inf)?;
        let nan = self.or_all(&[ux.nan, uy.nan, invalid])?;
        let any_inf = self.or(ux.inf, uy.inf)?;
        let any_zero = self.or(ux.zero, uy.zero)?;
        let sb = f.sb as usize;
        let (wx, wy) = (self.zext_word(&ux.sig, 2 * sb), self.zext_word(&uy.sig, 2 * sb));
        let product = self.mul(&wx, &wy)?;
        let top = product[2 * sb - 1];
        let mut low_shift = vec![!self.t];
        low_shift.extend_from_slice(&product[..2 * sb - 1]);
        let sig = self.mux_word(top, &product, &low_shift)?;
        let sum = self.add(&ux.exp, &uy.exp)?;
        let mut bump = vec![!self.t; ew];
        bump[0] = top;
        let exp = self.add(&sum, &bump)?;
        let (rounded, flags) = self.round(f, m, sign, &exp, &sig, !self.t)?;
        let zeros = self.zero_word(f, sign);
        let mut out = self.mux_word(any_zero, &zeros, &rounded)?;
        let infs = self.inf_word(f, sign);
        out = self.mux_word(any_inf, &infs, &out)?;
        let nans = self.nan_word(f);
        out = self.mux_word(nan, &nans, &out)?;
        let special = self.or_all(&[nan, any_inf, any_zero])?;
        let flags = self.mask_flags(flags, !special, invalid, !self.t)?;
        Ok((out, flags))
    }

    fn fp_div(&mut self, f: Format, rm: &[Lit], x: &[Lit], y: &[Lit]) -> Blast<(Vec<Lit>, Flags)> {
        let ew = exp_width(f);
        let m = self.mode(rm)?;
        let ux = self.unpack(f, x, ew)?;
        let uy = self.unpack(f, y, ew)?;
        let sign = self.xor(ux.sign, uy.sign)?;
        let zeros_ = self.and(ux.zero, uy.zero)?;
        let infs_ = self.and(ux.inf, uy.inf)?;
        let invalid = self.or(zeros_, infs_)?;
        let nan = self.or_all(&[ux.nan, uy.nan, invalid])?;
        let x_finite = self.or_all(&[ux.nan, ux.inf, ux.zero])?;
        let divzero = self.and(!x_finite, uy.zero)?;
        let inf = self.or(ux.inf, divzero)?;
        let zero = self.or(ux.zero, uy.inf)?;
        let sb = f.sb as usize;
        let width = 2 * sb + 3;
        let mut dividend = vec![!self.t; sb + 3];
        dividend.extend_from_slice(&ux.sig);
        let divisor = self.zext_word(&uy.sig, width);
        let (q, r) = self.udivrem(&dividend, &divisor)?;
        // The quotient lies in (2^(sb+2), 2^(sb+4)).
        let quotient = q[..sb + 4].to_vec();
        let top = quotient[sb + 3];
        let mut low_shift = vec![!self.t];
        low_shift.extend_from_slice(&quotient[..sb + 3]);
        let sig = self.mux_word(top, &quotient, &low_shift)?;
        let difference = self.sub(&ux.exp, &uy.exp)?;
        let one = self.int_word(1, ew);
        let lower = self.sub(&difference, &one)?;
        let exp = self.mux_word(top, &difference, &lower)?;
        let sticky = self.any(&r)?;
        let (rounded, flags) = self.round(f, m, sign, &exp, &sig, sticky)?;
        let zeros = self.zero_word(f, sign);
        let mut out = self.mux_word(zero, &zeros, &rounded)?;
        let infs = self.inf_word(f, sign);
        out = self.mux_word(inf, &infs, &out)?;
        let nans = self.nan_word(f);
        out = self.mux_word(nan, &nans, &out)?;
        let special = self.or_all(&[nan, inf, zero])?;
        let flags = self.mask_flags(flags, !special, invalid, divzero)?;
        Ok((out, flags))
    }

    fn fp_sqrt(&mut self, f: Format, rm: &[Lit], x: &[Lit]) -> Blast<(Vec<Lit>, Flags)> {
        let ew = exp_width(f);
        let m = self.mode(rm)?;
        let ux = self.unpack(f, x, ew)?;
        let negative = self.and(ux.sign, !ux.zero)?;
        let invalid = self.and(negative, !ux.nan)?;
        let nan = self.or(ux.nan, invalid)?;
        let sb = f.sb as usize;
        let n = sb + 2;
        // value = sig * 2^(exp - sb + 1); radicand with an even exponent and 2n bits.
        let odd = ux.exp[0];
        let mut radicand = vec![!self.t; 2 * n];
        for (i, &bit) in ux.sig.iter().enumerate() {
            radicand[2 * n - sb - 1 + i] = bit;
        }
        let mut doubled = vec![!self.t; 2 * n];
        for (i, &bit) in ux.sig.iter().enumerate() {
            doubled[2 * n - sb + i] = bit;
        }
        let radicand = self.mux_word(odd, &doubled, &radicand)?;
        let (root, inexact) = self.isqrt_word(&radicand)?;
        // floor(exp / 2).
        let mut exp = ux.exp[1..].to_vec();
        exp.push(ux.exp[ew - 1]);
        let (rounded, flags) = self.round(f, m, !self.t, &exp, &root, inexact)?;
        let mut out = self.mux_word(ux.inf, x, &rounded)?;
        out = self.mux_word(ux.zero, x, &out)?;
        let nans = self.nan_word(f);
        out = self.mux_word(nan, &nans, &out)?;
        let special = self.or_all(&[nan, ux.inf, ux.zero])?;
        let flags = self.mask_flags(flags, !special, invalid, !self.t)?;
        Ok((out, flags))
    }

    /// The `len / 2`-bit integer square root of `v` (`len` even) and whether it is
    /// inexact, digit by digit.
    fn isqrt_word(&mut self, v: &[Lit]) -> Blast<(Vec<Lit>, Lit)> {
        let n = v.len() / 2;
        let w = n + 2;
        let mut rem = vec![!self.t; w];
        let mut root: Vec<Lit> = Vec::with_capacity(n);
        for i in (0..n).rev() {
            let mut next = vec![v[2 * i], v[2 * i + 1]];
            next.extend_from_slice(&rem[..w - 2]);
            rem = next;
            // trial = root * 4 + 1, root holding the digits so far (most significant last).
            let mut trial = vec![self.t, !self.t];
            trial.extend(root.iter().rev().copied());
            trial.resize(w, !self.t);
            let ge = self.less(&trial, &rem, false, true)?;
            let reduced = self.sub(&rem, &trial)?;
            rem = self.mux_word(ge, &reduced, &rem)?;
            root.push(ge);
        }
        root.reverse();
        let inexact = self.any(&rem)?;
        Ok((root, inexact))
    }

    fn fp_fma(&mut self, f: Format, rm: &[Lit], x: &[Lit], y: &[Lit], z: &[Lit]) -> Blast<(Vec<Lit>, Flags)> {
        let ew = exp_width(f);
        let m = self.mode(rm)?;
        let ux = self.unpack(f, x, ew)?;
        let uy = self.unpack(f, y, ew)?;
        let uz = self.unpack(f, z, ew)?;
        let sp = self.xor(ux.sign, uy.sign)?;
        let inf_zero = self.and(ux.inf, uy.zero)?;
        let zero_inf = self.and(ux.zero, uy.inf)?;
        let bad_product = self.or(inf_zero, zero_inf)?;
        // An infinite product of non-NaN operands (a NaN operand gives NaN, not invalid).
        let product_inf = self.or(ux.inf, uy.inf)?;
        let product_inf = self.and_all(&[product_inf, !bad_product, !ux.nan, !uy.nan])?;
        let opposite = self.xor(sp, uz.sign)?;
        let inf_cancel = self.and_all(&[product_inf, uz.inf, opposite])?;
        let invalid = self.or(bad_product, inf_cancel)?;
        let nan = self.or_all(&[ux.nan, uy.nan, uz.nan, invalid])?;
        let any_inf = self.or(product_inf, uz.inf)?;
        let inf_sign = self.ite(product_inf, sp, uz.sign)?;
        let product_zero = self.or(ux.zero, uy.zero)?;
        let both_zero = self.and(product_zero, uz.zero)?;
        let zero_sign = self.ite(opposite, m.rtn, sp)?;
        let sb = f.sb as usize;
        let q = 2 * sb;
        let (wx, wy) = (self.zext_word(&ux.sig, q), self.zext_word(&uy.sig, q));
        let product = self.mul(&wx, &wy)?;
        let top = product[q - 1];
        let mut low_shift = vec![!self.t];
        low_shift.extend_from_slice(&product[..q - 1]);
        let mp = self.mux_word(top, &product, &low_shift)?;
        let sum = self.add(&ux.exp, &uy.exp)?;
        let mut bump = vec![!self.t; ew];
        bump[0] = top;
        let ep = self.add(&sum, &bump)?;
        let mut mz = vec![!self.t; sb];
        mz.extend_from_slice(&uz.sig);
        // Product exponents reach twice the format's: widen by one bit.
        let (ep, ez) = (self.sext_word(&ep, ew + 1), self.sext_word(&uz.exp, ew + 1));
        let (sign, exp, sig, cancel) = self.add_core((sp, &ep, &mp), (uz.sign, &ez, &mz))?;
        let (sum_rounded, sum_flags) = self.round(f, m, sign, &exp, &sig, !self.t)?;
        let (product_rounded, product_flags) = self.round(f, m, sp, &ep, &mp, !self.t)?;
        let cancelled = self.zero_word(f, m.rtn);
        let mut out = self.mux_word(cancel, &cancelled, &sum_rounded)?;
        out = self.mux_word(uz.zero, &product_rounded, &out)?;
        out = self.mux_word(product_zero, z, &out)?;
        let zeros = self.zero_word(f, zero_sign);
        out = self.mux_word(both_zero, &zeros, &out)?;
        let infs = self.inf_word(f, inf_sign);
        out = self.mux_word(any_inf, &infs, &out)?;
        let nans = self.nan_word(f);
        out = self.mux_word(nan, &nans, &out)?;
        let special = self.or_all(&[nan, any_inf, product_zero])?;
        let live = self.and(!special, !cancel)?;
        let only_product = self.and(live, uz.zero)?;
        let summed = self.and(live, !uz.zero)?;
        let product_flags = self.mask_flags(product_flags, only_product, invalid, !self.t)?;
        let sum_flags = self.mask_flags(sum_flags, summed, invalid, !self.t)?;
        let flags = Flags {
            invalid,
            divzero: !self.t,
            overflow: self.or(product_flags.overflow, sum_flags.overflow)?,
            inexact: self.or(product_flags.inexact, sum_flags.inexact)?,
            tiny_before: self.or(product_flags.tiny_before, sum_flags.tiny_before)?,
            tiny_after: self.or(product_flags.tiny_after, sum_flags.tiny_after)?,
        };
        Ok((out, flags))
    }

    /// `x` (format `from`) rounded into format `to`.
    fn fp_convert(&mut self, from: Format, to: Format, rm: &[Lit], x: &[Lit]) -> Blast<(Vec<Lit>, Flags)> {
        let ew = exp_width(from).max(exp_width(to));
        let m = self.mode(rm)?;
        let ux = self.unpack(from, x, ew)?;
        let n = (from.sb as usize).max(to.sb as usize + 2);
        let mut sig = vec![!self.t; n - from.sb as usize];
        sig.extend_from_slice(&ux.sig);
        let (rounded, flags) = self.round(to, m, ux.sign, &ux.exp, &sig, !self.t)?;
        let zeros = self.zero_word(to, ux.sign);
        let mut out = self.mux_word(ux.zero, &zeros, &rounded)?;
        let infs = self.inf_word(to, ux.sign);
        out = self.mux_word(ux.inf, &infs, &out)?;
        let nans = self.nan_word(to);
        out = self.mux_word(ux.nan, &nans, &out)?;
        let special = self.or_all(&[ux.nan, ux.inf, ux.zero])?;
        let flags = self.mask_flags(flags, !special, !self.t, !self.t)?;
        Ok((out, flags))
    }

    /// A signed or unsigned integer rounded into `to`.
    fn fp_from_int(&mut self, to: Format, rm: &[Lit], v: &[Lit], signed: bool) -> Blast<(Vec<Lit>, Flags)> {
        let w = v.len();
        let ew = exp_width(to).max(bits_for(w) + 3);
        let m = self.mode(rm)?;
        let sign = if signed { v[w - 1] } else { !self.t };
        let magnitude = self.negate_if(v, sign)?;
        let zero = self.is_zero(v)?;
        let (mn, lz) = self.normalize(&magnitude)?;
        let n = w.max(to.sb as usize + 2);
        let mut sig = vec![!self.t; n - w];
        sig.extend_from_slice(&mn);
        let top = self.int_word(w as i64 - 1, ew);
        let lz = self.zext_word(&lz, ew);
        let exp = self.sub(&top, &lz)?;
        let (rounded, flags) = self.round(to, m, sign, &exp, &sig, !self.t)?;
        let zeros = self.zero_word(to, !self.t);
        let out = self.mux_word(zero, &zeros, &rounded)?;
        let flags = self.mask_flags(flags, !zero, !self.t, !self.t)?;
        Ok((out, flags))
    }

    fn fp_round_to_integral(&mut self, f: Format, rm: &[Lit], x: &[Lit]) -> Blast<Vec<Lit>> {
        let ew = exp_width(f);
        let m = self.mode(rm)?;
        let ux = self.unpack(f, x, ew)?;
        let sb = f.sb as usize;
        // Integral already when the leading bit's exponent is at least sb - 1.
        let last = self.int_word(sb as i64 - 1, ew);
        let integral = self.less(&last, &ux.exp, true, true)?;
        // Fraction bits: s = sb - 1 - exp >= 1; the significand gets a guard bit below.
        let s = self.sub(&last, &ux.exp)?;
        let mut ext = vec![!self.t];
        ext.extend_from_slice(&ux.sig);
        let (shifted, rest) = self.shr_sticky(&ext, &s)?;
        let guard = shifted[0];
        let kept = shifted[1..].to_vec();
        let inc = self.increments(m, ux.sign, kept[0], guard, rest)?;
        let wide = self.zext_word(&kept, sb + 1);
        let mut one = vec![!self.t; sb + 1];
        one[0] = inc;
        let n = self.add(&wide, &one)?;
        let n_zero = self.is_zero(&n)?;
        let (nn, lz) = self.normalize(&n)?;
        let mut sig = vec![!self.t; 2];
        sig.extend_from_slice(&nn);
        let top = self.int_word(sb as i64, ew);
        let lz = self.zext_word(&lz, ew);
        let exp = self.sub(&top, &lz)?;
        let (packed, _) = self.round(f, m, ux.sign, &exp, &sig, !self.t)?;
        let zeros = self.zero_word(f, ux.sign);
        let mut out = self.mux_word(n_zero, &zeros, &packed)?;
        let unchanged = self.or_all(&[integral, ux.inf, ux.zero])?;
        out = self.mux_word(unchanged, x, &out)?;
        let nans = self.nan_word(f);
        self.mux_word(ux.nan, &nans, &out)
    }

    /// `x` rounded to a `w`-bit integer when in range, else `other`.
    fn fp_to_int(&mut self, f: Format, rm: &[Lit], x: &[Lit], other: &[Lit], signed: bool) -> Blast<Vec<Lit>> {
        let w = other.len();
        let ew = exp_width(f).max(bits_for(w) + 3);
        let m = self.mode(rm)?;
        let ux = self.unpack(f, x, ew)?;
        let sb = f.sb as usize;
        let wide = sb.max(w + 2) + 1;
        // Too large whatever the rounding.
        let limit = self.int_word(w as i64, ew);
        let huge = self.less(&limit, &ux.exp, true, false)?;
        let last = self.int_word(sb as i64 - 1, ew);
        let integral = self.less(&last, &ux.exp, true, true)?;
        let left = self.sub(&ux.exp, &last)?;
        let base = self.zext_word(&ux.sig, wide);
        let exact = self.shift(&base, &left, true, !self.t)?;
        let s = self.sub(&last, &ux.exp)?;
        let mut ext = vec![!self.t];
        ext.extend_from_slice(&ux.sig);
        let (shifted, rest) = self.shr_sticky(&ext, &s)?;
        let guard = shifted[0];
        let kept = self.zext_word(&shifted[1..], wide);
        let inc = self.increments(m, ux.sign, kept[0], guard, rest)?;
        let mut one = vec![!self.t; wide];
        one[0] = inc;
        let rounded = self.add(&kept, &one)?;
        let n = self.mux_word(integral, &exact, &rounded)?;
        let n_zero = self.is_zero(&n)?;
        let fits = if signed {
            let below = self.is_zero(&n[w - 1..])?;
            let high_clear = self.is_zero(&n[w..])?;
            let low_clear = self.is_zero(&n[..w - 1])?;
            let least = self.and_all(&[high_clear, n[w - 1], low_clear])?;
            let negative_least = self.and(ux.sign, least)?;
            self.or(below, negative_least)?
        } else {
            let small = self.is_zero(&n[w..])?;
            let nonnegative = self.or(!ux.sign, n_zero)?;
            self.and(small, nonnegative)?
        };
        let value = self.negate_if(&n[..w], ux.sign)?;
        let finite = self.or(ux.nan, ux.inf)?;
        let in_range = self.and_all(&[!finite, !huge, fits])?;
        let zero = vec![!self.t; w];
        let value = self.mux_word(ux.zero, &zero, &value)?;
        let in_range = self.or(in_range, ux.zero)?;
        self.mux_word(in_range, &value, other)
    }

    fn fp_min_max(&mut self, f: Format, x: &[Lit], y: &[Lit], tie: Lit, max: bool) -> Blast<Vec<Lit>> {
        let ew = exp_width(f);
        let ux = self.unpack(f, x, ew)?;
        let uy = self.unpack(f, y, ew)?;
        let pick_y = if max { self.fp_less(f, x, y, &ux, &uy)? } else { self.fp_less(f, y, x, &uy, &ux)? };
        let both_zero = self.and(ux.zero, uy.zero)?;
        let signs = self.xor(ux.sign, uy.sign)?;
        let unspecified = self.and(both_zero, signs)?;
        let ordered = self.mux_word(pick_y, y, x)?;
        let chosen = self.mux_word(tie, x, y)?;
        let mut out = self.mux_word(unspecified, &chosen, &ordered)?;
        out = self.mux_word(uy.nan, x, &out)?;
        self.mux_word(ux.nan, y, &out)
    }

    /// `x < y` for unpacked operands (false when either is NaN).
    fn fp_less(&mut self, f: Format, x: &[Lit], y: &[Lit], ux: &Unpacked, uy: &Unpacked) -> Blast<Lit> {
        let w = f.width() as usize;
        let (mx, my) = (&x[..w - 1], &y[..w - 1]);
        let mag_lt = self.less(mx, my, false, false)?;
        let mag_gt = self.less(my, mx, false, false)?;
        let pos = self.and(!ux.sign, !uy.sign)?;
        let neg = self.and(ux.sign, uy.sign)?;
        let a = self.and(pos, mag_lt)?;
        let b = self.and(neg, mag_gt)?;
        let c = self.and(ux.sign, !uy.sign)?;
        let ordered = self.or_all(&[a, b, c])?;
        let both_zero = self.and(ux.zero, uy.zero)?;
        self.and_all(&[ordered, !both_zero, !ux.nan, !uy.nan])
    }

    fn fp_equal(&mut self, x: &[Lit], y: &[Lit], ux: &Unpacked, uy: &Unpacked) -> Blast<Lit> {
        let same = self.equal(x, y)?;
        let both_zero = self.and(ux.zero, uy.zero)?;
        let equal = self.or(same, both_zero)?;
        self.and_all(&[equal, !ux.nan, !uy.nan])
    }

    /// The canonical encoding of `x`.
    pub(super) fn fp_canonical(&mut self, f: Format, x: &[Lit]) -> Blast<Vec<Lit>> {
        let ew = exp_width(f);
        let ux = self.unpack(f, x, ew)?;
        let nans = self.nan_word(f);
        self.mux_word(ux.nan, &nans, x)
    }

    // ------------------------------------------------------------------
    // Terms

    fn flag_bits(&mut self, flags: Flags, after: bool) -> Blast<Vec<Lit>> {
        let tiny = if after { flags.tiny_after } else { flags.tiny_before };
        let underflow = self.and(tiny, flags.inexact)?;
        Ok(vec![flags.inexact, underflow, flags.overflow, flags.divzero, flags.invalid])
    }

    fn rounded_circuit(&mut self, of: Rounded, f: Format, a: &[Vec<Lit>]) -> Blast<(Vec<Lit>, Flags)> {
        Ok(match of {
            Rounded::Add => self.fp_add(f, &a[0], &a[1], &a[2], false)?,
            Rounded::Sub => self.fp_add(f, &a[0], &a[1], &a[2], true)?,
            Rounded::Mul => self.fp_mul(f, &a[0], &a[1], &a[2])?,
            Rounded::Div => self.fp_div(f, &a[0], &a[1], &a[2])?,
            Rounded::Fma => self.fp_fma(f, &a[0], &a[1], &a[2], &a[3])?,
            Rounded::Sqrt => self.fp_sqrt(f, &a[0], &a[1])?,
            Rounded::ToFp(to) => self.fp_convert(f, to, &a[0], &a[1])?,
            Rounded::FromSbv(to) => self.fp_from_int(to, &a[0], &a[1], true)?,
            Rounded::FromUbv(to) => self.fp_from_int(to, &a[0], &a[1], false)?,
        })
    }

    /// The circuit of a floating-point operator node.
    pub(super) fn encode_fp(&mut self, terms: &Terms, t: Term, op: FpOp) -> Blast<Vec<Lit>> {
        let args = terms.eval_args(t);
        let a: Vec<Vec<Lit>> = args.iter().map(|&x| self.word(x)).collect();
        let format = |s: Sort| match s {
            Sort::Fp(f) => f,
            Sort::Bool | Sort::BitVec(_) | Sort::Array { .. } | Sort::RoundingMode => {
                unreachable!("floating-point operand of sort {s:?}")
            }
        };
        let operand = || format(terms.sort(args[usize::from(terms.sort(args[0]) == Sort::RoundingMode)]));
        Ok(match op {
            FpOp::Abs | FpOp::Neg => {
                let f = operand();
                let ew = exp_width(f);
                let ux = self.unpack(f, &a[0], ew)?;
                let mut out = a[0].clone();
                let last = out.len() - 1;
                out[last] = if op == FpOp::Abs { !self.t } else { !out[last] };
                let nans = self.nan_word(f);
                self.mux_word(ux.nan, &nans, &out)?
            }
            FpOp::Canon | FpOp::Bits => self.fp_canonical(operand(), &a[0])?,
            FpOp::FromIeee | FpOp::RmBits => a[0].clone(),
            FpOp::Add => self.fp_add(operand(), &a[0], &a[1], &a[2], false)?.0,
            FpOp::Sub => self.fp_add(operand(), &a[0], &a[1], &a[2], true)?.0,
            FpOp::Mul => self.fp_mul(operand(), &a[0], &a[1], &a[2])?.0,
            FpOp::Div => self.fp_div(operand(), &a[0], &a[1], &a[2])?.0,
            FpOp::Fma => self.fp_fma(operand(), &a[0], &a[1], &a[2], &a[3])?.0,
            FpOp::Sqrt => self.fp_sqrt(operand(), &a[0], &a[1])?.0,
            FpOp::RoundToIntegral => self.fp_round_to_integral(operand(), &a[0], &a[1])?,
            FpOp::Min | FpOp::Max => self.fp_min_max(operand(), &a[0], &a[1], a[2][0], op == FpOp::Max)?,
            FpOp::ToFp => self.fp_convert(operand(), format(terms.sort(t)), &a[0], &a[1])?.0,
            FpOp::FromSbv => self.fp_from_int(format(terms.sort(t)), &a[0], &a[1], true)?.0,
            FpOp::FromUbv => self.fp_from_int(format(terms.sort(t)), &a[0], &a[1], false)?.0,
            FpOp::IsNormal
            | FpOp::IsSubnormal
            | FpOp::IsZero
            | FpOp::IsInfinite
            | FpOp::IsNaN
            | FpOp::IsNegative
            | FpOp::IsPositive => {
                let f = operand();
                let p = f.frac_bits() as usize;
                let x = &a[0];
                let field = &x[p..p + f.eb as usize];
                let field_zero = self.is_zero(field)?;
                let field_ones = self.all(field)?;
                let frac_zero = self.is_zero(&x[..p])?;
                let nan = self.and(field_ones, !frac_zero)?;
                let sign = x[x.len() - 1];
                vec![match op {
                    FpOp::IsNormal => self.and(!field_zero, !field_ones)?,
                    FpOp::IsSubnormal => self.and(field_zero, !frac_zero)?,
                    FpOp::IsZero => self.and(field_zero, frac_zero)?,
                    FpOp::IsInfinite => self.and(field_ones, frac_zero)?,
                    FpOp::IsNaN => nan,
                    FpOp::IsNegative => self.and(sign, !nan)?,
                    _ => self.and(!sign, !nan)?,
                }]
            }
            FpOp::Eq | FpOp::Lt | FpOp::Leq => {
                let f = operand();
                let ew = exp_width(f);
                let ux = self.unpack(f, &a[0], ew)?;
                let uy = self.unpack(f, &a[1], ew)?;
                let lt = self.fp_less(f, &a[0], &a[1], &ux, &uy)?;
                let eq = self.fp_equal(&a[0], &a[1], &ux, &uy)?;
                vec![match op {
                    FpOp::Eq => eq,
                    FpOp::Lt => lt,
                    _ => self.or(lt, eq)?,
                }]
            }
            FpOp::ToIeee => {
                let f = operand();
                let ew = exp_width(f);
                let ux = self.unpack(f, &a[0], ew)?;
                let p = f.frac_bits() as usize;
                let v = &a[1];
                let field_ones = self.all(&v[p..p + f.eb as usize])?;
                let frac_zero = self.is_zero(&v[..p])?;
                let v_nan = self.and(field_ones, !frac_zero)?;
                let nans = self.nan_word(f);
                let nan = self.mux_word(v_nan, v, &nans)?;
                self.mux_word(ux.nan, &nan, &a[0])?
            }
            FpOp::ToUbv | FpOp::ToSbv => self.fp_to_int(operand(), &a[0], &a[1], &a[2], op == FpOp::ToSbv)?,
            FpOp::Flags { of, after } => {
                let f = match of {
                    Rounded::FromSbv(to) | Rounded::FromUbv(to) => to,
                    Rounded::Add
                    | Rounded::Sub
                    | Rounded::Mul
                    | Rounded::Div
                    | Rounded::Fma
                    | Rounded::Sqrt
                    | Rounded::ToFp(_) => operand(),
                };
                let (_, flags) = self.rounded_circuit(of, f, &a)?;
                self.flag_bits(flags, after)?
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Blaster, CnfSink, Gate};
    use crate::bv::BvVal;
    use crate::fp::{Format, Rounded, RoundingMode, soft};
    use crate::term::{Sort, Term, Terms};
    use sat_types::Lit;

    /// A blasted circuit evaluated gate by gate (gates are created after their inputs).
    struct Circuit {
        blaster: Blaster<CnfSink>,
        order: Vec<(Gate, Lit)>,
    }

    impl Circuit {
        fn new(terms: &Terms, roots: &[Term]) -> Circuit {
            let mut blaster = Blaster::new(CnfSink::default(), u64::MAX, 0);
            for &r in roots {
                blaster.blast(terms, r).expect("no gate limit");
            }
            let mut order: Vec<(Gate, Lit)> = blaster.gates.iter().map(|(&g, &z)| (g, z)).collect();
            order.sort_by_key(|&(_, z)| z.var().index());
            Circuit { blaster, order }
        }

        fn run(&self, inputs: &[(Term, &BvVal)], outputs: &[Term]) -> Vec<BvVal> {
            let mut value = vec![false; self.blaster.sink.cnf.num_vars() as usize];
            let set = |value: &mut Vec<bool>, l: Lit, b: bool| value[l.var().index()] = b != l.is_negative();
            set(&mut value, self.blaster.t, true);
            for &(t, v) in inputs {
                for (i, &l) in self.blaster.bits(t).iter().enumerate() {
                    set(&mut value, l, v.bit(i as u32));
                }
            }
            let get = |value: &[bool], l: Lit| value[l.var().index()] != l.is_negative();
            for &(g, z) in &self.order {
                let b = match g {
                    Gate::And(a, b) => get(&value, a) && get(&value, b),
                    Gate::Xor(a, b) => get(&value, a) != get(&value, b),
                    Gate::Ite(c, a, b) => {
                        if get(&value, c) {
                            get(&value, a)
                        } else {
                            get(&value, b)
                        }
                    }
                };
                set(&mut value, z, b);
            }
            outputs
                .iter()
                .map(|&o| {
                    let bits = self.blaster.bits(o);
                    let limbs: Vec<u64> = bits
                        .chunks(64)
                        .map(|c| c.iter().enumerate().fold(0, |acc, (i, &l)| acc | u64::from(get(&value, l)) << i))
                        .collect();
                    BvVal::from_limbs(bits.len() as u32, &limbs)
                })
                .collect()
        }
    }

    fn bv(v: u64, w: u32) -> BvVal {
        BvVal::from_u64(v, w)
    }

    fn rm_code(rm: RoundingMode) -> BvVal {
        bv(rm.code(), 3)
    }

    /// Every value, rounding mode and tininess of the binary rounded operations of a
    /// 6-bit format: results and flags agree with the reference evaluator.
    #[test]
    fn small_format_binary_circuits_match_the_reference_everywhere() {
        let f = Format { eb: 3, sb: 3 };
        let mut terms = Terms::new();
        let (xb, yb) = (terms.declare_bv("x", 6), terms.declare_bv("y", 6));
        let rm = terms.declare("rm", Sort::RoundingMode);
        let (x, y) = (terms.fp_from_ieee(f, xb), terms.fp_from_ieee(f, yb));
        let ops = [Rounded::Add, Rounded::Sub, Rounded::Mul, Rounded::Div];
        let mut outputs = Vec::new();
        for op in ops {
            let value = match op {
                Rounded::Add => terms.fp_add(rm, x, y),
                Rounded::Sub => terms.fp_sub(rm, x, y),
                Rounded::Mul => terms.fp_mul(rm, x, y),
                _ => terms.fp_div(rm, x, y),
            };
            let bits = terms.fp_bits(value);
            let before = terms.fp_flags(op, false, &[rm, x, y]);
            let after = terms.fp_flags(op, true, &[rm, x, y]);
            outputs.extend([bits, before, after]);
        }
        let (lt, leq, eq) = (terms.fp_lt(x, y), terms.fp_leq(x, y), terms.fp_eq(x, y));
        let same = terms.eq(x, y);
        let (min, max) = (terms.fp_min(x, y), terms.fp_max(x, y));
        let (min_tie, max_tie) = (terms.arg(min, 2), terms.arg(max, 2));
        let (min_bits, max_bits) = (terms.fp_bits(min), terms.fp_bits(max));
        outputs.extend([lt, leq, eq, same, min_bits, max_bits]);
        let circuit = Circuit::new(&terms, &outputs);
        for mode in RoundingMode::ALL {
            for a in 0..64 {
                for b in 0..64 {
                    let (va, vb) = (bv(a, 6), bv(b, 6));
                    for tie in [0, 1] {
                        let tie = bv(tie, 1);
                        let code = rm_code(mode);
                        let inputs = [(xb, &va), (yb, &vb), (rm, &code), (min_tie, &tie), (max_tie, &tie)];
                        let got = circuit.run(&inputs, &outputs);
                        for (i, op) in ops.iter().enumerate() {
                            let (want, flags) = soft::rounded(*op, f, mode, &[&va, &vb]);
                            let context = format!("{op:?} {mode:?} {a:#x} {b:#x}");
                            assert_eq!(got[3 * i], soft::canon(f, &want), "{context}");
                            assert_eq!(got[3 * i + 1].low_u64(), flags.bits(false), "{context} flags before");
                            assert_eq!(got[3 * i + 2].low_u64(), flags.bits(true), "{context} flags after");
                        }
                        let n = 3 * ops.len();
                        let pick = |max: bool| {
                            let v = soft::min_max(f, &va, &vb, max)
                                .unwrap_or_else(|| if tie.is_one() { va.clone() } else { vb.clone() });
                            soft::canon(f, &v)
                        };
                        let want = [
                            soft::lt(f, &va, &vb),
                            soft::leq(f, &va, &vb),
                            soft::eq(f, &va, &vb),
                            soft::same(f, &va, &vb),
                        ];
                        for (k, w) in want.into_iter().enumerate() {
                            assert_eq!(got[n + k].is_one(), w, "comparison {k} {a:#x} {b:#x}");
                        }
                        assert_eq!(got[n + 4], pick(false), "min {a:#x} {b:#x}");
                        assert_eq!(got[n + 5], pick(true), "max {a:#x} {b:#x}");
                    }
                }
            }
        }
    }

    #[test]
    fn small_format_unary_and_conversion_circuits_match_the_reference_everywhere() {
        let f = Format { eb: 3, sb: 3 };
        let (narrow, wide) = (Format { eb: 2, sb: 3 }, Format { eb: 4, sb: 5 });
        let mut terms = Terms::new();
        let xb = terms.declare_bv("x", 6);
        let rm = terms.declare("rm", Sort::RoundingMode);
        let x = terms.fp_from_ieee(f, xb);
        let sqrt = terms.fp_sqrt(rm, x);
        let rti = terms.fp_round_to_integral(rm, x);
        let to_narrow = terms.fp_to_fp(rm, x, narrow);
        let to_wide = terms.fp_to_fp(rm, x, wide);
        let from_s = terms.fp_from_int(rm, xb, f, true);
        let from_u = terms.fp_from_int(rm, xb, f, false);
        let to_u = terms.fp_to_int(rm, x, 3, false);
        let to_s = terms.fp_to_int(rm, x, 3, true);
        let ieee = terms.fp_to_ieee(x);
        let ieee_nan = terms.eval_args(ieee)[1];
        let mut outputs: Vec<Term> =
            [sqrt, rti, to_narrow, to_wide, from_s, from_u].into_iter().map(|t| terms.fp_bits(t)).collect();
        let flags: Vec<(Rounded, Format)> = vec![
            (Rounded::Sqrt, f),
            (Rounded::ToFp(narrow), f),
            (Rounded::ToFp(wide), f),
            (Rounded::FromSbv(f), f),
            (Rounded::FromUbv(f), f),
        ];
        for &(of, _) in &flags {
            let arg = if matches!(of, Rounded::FromSbv(_) | Rounded::FromUbv(_)) { xb } else { x };
            let before = terms.fp_flags(of, false, &[rm, arg]);
            let after = terms.fp_flags(of, true, &[rm, arg]);
            outputs.extend([before, after]);
        }
        let predicates = [
            terms.fp_is_normal(x),
            terms.fp_is_subnormal(x),
            terms.fp_is_zero(x),
            terms.fp_is_infinite(x),
            terms.fp_is_nan(x),
            terms.fp_is_negative(x),
            terms.fp_is_positive(x),
        ];
        let (abs, neg) = (terms.fp_abs(x), terms.fp_neg(x));
        let (abs, neg) = (terms.fp_bits(abs), terms.fp_bits(neg));
        outputs.extend(predicates);
        outputs.extend([to_u, to_s, ieee, abs, neg]);
        let circuit = Circuit::new(&terms, &outputs);
        let nan_choices = [bv(0b011101, 6), bv(0b000001, 6)];
        for mode in RoundingMode::ALL {
            for a in 0..64 {
                let va = bv(a, 6);
                for nan_value in &nan_choices {
                    let code = rm_code(mode);
                    let got = circuit.run(&[(xb, &va), (rm, &code), (ieee_nan, nan_value)], &outputs);
                    let context = format!("{mode:?} {a:#x}");
                    let want = [
                        soft::rounded(Rounded::Sqrt, f, mode, &[&va]).0,
                        soft::round_to_integral(f, mode, &va),
                        soft::rounded(Rounded::ToFp(narrow), f, mode, &[&va]).0,
                        soft::rounded(Rounded::ToFp(wide), f, mode, &[&va]).0,
                        soft::rounded(Rounded::FromSbv(f), f, mode, &[&va]).0,
                        soft::rounded(Rounded::FromUbv(f), f, mode, &[&va]).0,
                    ];
                    let formats = [f, f, narrow, wide, f, f];
                    for (k, (w, g)) in want.iter().zip(&formats).enumerate() {
                        assert_eq!(got[k], soft::canon(*g, w), "value {k} {context}");
                    }
                    let mut i = want.len();
                    for &(of, operand) in &flags {
                        let flags = soft::rounded(of, operand, mode, &[&va]).1;
                        assert_eq!(got[i].low_u64(), flags.bits(false), "{of:?} before {context}");
                        assert_eq!(got[i + 1].low_u64(), flags.bits(true), "{of:?} after {context}");
                        i += 2;
                    }
                    let tests = [
                        soft::is_normal(f, &va),
                        soft::is_subnormal(f, &va),
                        soft::is_zero(f, &va),
                        soft::is_inf(f, &va),
                        soft::is_nan(f, &va),
                        soft::is_negative(f, &va),
                        soft::is_positive(f, &va),
                    ];
                    for (k, t) in tests.into_iter().enumerate() {
                        assert_eq!(got[i + k].is_one(), t, "predicate {k} {context}");
                    }
                    i += tests.len();
                    for (k, signed) in [false, true].into_iter().enumerate() {
                        if let Some(v) = soft::to_int(f, mode, &va, 3, signed) {
                            assert_eq!(got[i + k], v, "to_int signed={signed} {context}");
                        }
                    }
                    assert_eq!(got[i + 2], soft::to_ieee(f, &va, nan_value), "to_ieee {context}");
                    assert_eq!(got[i + 3], soft::canon(f, &soft::abs(f, &va)), "abs {context}");
                    assert_eq!(got[i + 4], soft::canon(f, &soft::neg(f, &va)), "neg {context}");
                }
            }
        }
    }

    #[test]
    fn small_format_fma_circuit_matches_the_reference_everywhere() {
        let f = Format { eb: 2, sb: 3 };
        let mut terms = Terms::new();
        let (xb, yb, zb) = (terms.declare_bv("x", 5), terms.declare_bv("y", 5), terms.declare_bv("z", 5));
        let rm = terms.declare("rm", Sort::RoundingMode);
        let (x, y, z) = (terms.fp_from_ieee(f, xb), terms.fp_from_ieee(f, yb), terms.fp_from_ieee(f, zb));
        let fma = terms.fp_fma(rm, x, y, z);
        let bits = terms.fp_bits(fma);
        let before = terms.fp_flags(Rounded::Fma, false, &[rm, x, y, z]);
        let after = terms.fp_flags(Rounded::Fma, true, &[rm, x, y, z]);
        let outputs = [bits, before, after];
        let circuit = Circuit::new(&terms, &outputs);
        for mode in RoundingMode::ALL {
            let code = rm_code(mode);
            for a in 0..32 {
                for b in 0..32 {
                    for c in 0..32 {
                        let (va, vb, vc) = (bv(a, 5), bv(b, 5), bv(c, 5));
                        let got = circuit.run(&[(xb, &va), (yb, &vb), (zb, &vc), (rm, &code)], &outputs);
                        let (want, flags) = soft::rounded(Rounded::Fma, f, mode, &[&va, &vb, &vc]);
                        let context = format!("{mode:?} {a:#x} {b:#x} {c:#x}");
                        assert_eq!(got[0], soft::canon(f, &want), "{context}");
                        assert_eq!(got[1].low_u64(), flags.bits(false), "{context} before");
                        assert_eq!(got[2].low_u64(), flags.bits(true), "{context} after");
                    }
                }
            }
        }
    }

    /// Random operands of the standard formats, biased to special encodings.
    #[test]
    fn standard_format_circuits_match_the_reference_on_samples() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for (f, samples) in [(Format::F16, 3000), (Format::F32, 1500), (Format::F64, 300)] {
            let w = f.width();
            let mut terms = Terms::new();
            let (xb, yb, zb) = (terms.declare_bv("x", w), terms.declare_bv("y", w), terms.declare_bv("z", w));
            let rm = terms.declare("rm", Sort::RoundingMode);
            let (x, y, z) = (terms.fp_from_ieee(f, xb), terms.fp_from_ieee(f, yb), terms.fp_from_ieee(f, zb));
            let ops = [Rounded::Add, Rounded::Sub, Rounded::Mul, Rounded::Div, Rounded::Fma, Rounded::Sqrt];
            let mut outputs = Vec::new();
            for op in ops {
                let value = match op {
                    Rounded::Add => terms.fp_add(rm, x, y),
                    Rounded::Sub => terms.fp_sub(rm, x, y),
                    Rounded::Mul => terms.fp_mul(rm, x, y),
                    Rounded::Div => terms.fp_div(rm, x, y),
                    Rounded::Fma => terms.fp_fma(rm, x, y, z),
                    _ => terms.fp_sqrt(rm, x),
                };
                let args: &[Term] = match op {
                    Rounded::Fma => &[rm, x, y, z],
                    Rounded::Sqrt => &[rm, x],
                    _ => &[rm, x, y],
                };
                let bits = terms.fp_bits(value);
                let flags = terms.fp_flags(op, true, args);
                outputs.extend([bits, flags]);
            }
            let circuit = Circuit::new(&terms, &outputs);
            let special = |r: u64| -> BvVal {
                let picks =
                    [f.zero(false), f.zero(true), f.inf(false), f.inf(true), f.nan(), f.max_finite(false), bv(1, w)];
                picks[(r >> 8) as usize % picks.len()].clone()
            };
            let operand = |r: u64, s: u64| -> BvVal {
                match r % 6 {
                    0 => special(r),
                    // Exponents near the bias make cancellation, ties and rounding carries likely.
                    1 | 2 => {
                        let one = f.pack(false, f.bias() as u64, &BvVal::zero(f.frac_bits()));
                        let low = BvVal::from_limbs(w, &[s, r]).and(&BvVal::ones(f.frac_bits() + 2).resize(w));
                        one.xor(&low)
                    }
                    // Tiny values.
                    3 => BvVal::from_limbs(w, &[s, r]).and(&BvVal::ones(f.frac_bits() + 2).resize(w)),
                    _ => BvVal::from_limbs(w, &[s, r ^ s.rotate_left(17)]),
                }
            };
            for _ in 0..samples {
                let (va, vb, vc) = (operand(next(), next()), operand(next(), next()), operand(next(), next()));
                let mode = RoundingMode::ALL[(next() % 5) as usize];
                let code = rm_code(mode);
                let got = circuit.run(&[(xb, &va), (yb, &vb), (zb, &vc), (rm, &code)], &outputs);
                for (i, op) in ops.iter().enumerate() {
                    let args: Vec<&BvVal> = match op {
                        Rounded::Fma => vec![&va, &vb, &vc],
                        Rounded::Sqrt => vec![&va],
                        _ => vec![&va, &vb],
                    };
                    let (want, flags) = soft::rounded(*op, f, mode, &args);
                    let context = format!("{f:?} {op:?} {mode:?} {va:?} {vb:?} {vc:?}");
                    assert_eq!(got[2 * i], soft::canon(f, &want), "{context}");
                    assert_eq!(got[2 * i + 1].low_u64(), flags.bits(true), "{context} flags");
                }
            }
        }
    }
}
