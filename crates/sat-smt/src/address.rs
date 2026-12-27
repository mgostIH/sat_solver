//! Same-width modular address normalization and predicate sharing.
//!
//! Normalizes address equalities `lhs == rhs` modulo `2^w` strictly within a single
//! bit-width `w`, peeling only wrapping `BvAdd`, `BvSub`, `BvNeg` and `Const` nodes.
//! Extension and slicing nodes (`Concat` / zero-extension, `SignExt`, `Extract`) are
//! treated as opaque atoms by the linear peeler and are never distributed across
//! wrapping arithmetic.

use crate::bv::BvVal;
use crate::domain;
use crate::term::{Kind, Sort, Term, Terms};
use std::collections::BTreeMap;

/// Maximum wrapping-arithmetic nodes peeled from one side of an address pair.
const MAX_PEEL_NODES: usize = 64;

/// Static aliasing relation between two bit-vector address terms of equal width.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AddressRelation {
    /// Equal under every assignment.
    Same,
    /// Unequal under every assignment.
    Different,
    /// May be equal or unequal depending on the assignment (or outside the exact normalizer).
    MayAlias,
}

/// Deterministic counters for address-pair classifications.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AliasStats {
    pub same: u64,
    pub different: u64,
    pub may_alias: u64,
}

impl AliasStats {
    pub fn record(&mut self, rel: AddressRelation) {
        match rel {
            AddressRelation::Same => self.same = self.same.saturating_add(1),
            AddressRelation::Different => self.different = self.different.saturating_add(1),
            AddressRelation::MayAlias => self.may_alias = self.may_alias.saturating_add(1),
        }
    }

    pub fn accumulate(&mut self, other: &AliasStats) {
        self.same = self.same.saturating_add(other.same);
        self.different = self.different.saturating_add(other.different);
        self.may_alias = self.may_alias.saturating_add(other.may_alias);
    }
}

/// Canonical key for `sum(coeff_i * atom_i) == rhs (mod 2^width)`.
///
/// Two equalities over the same width whose normalized differences match share the
/// same key (for example `p + 0 == q + 1`, `p + 3 == q + 4`, and `q + 2 == p + 1`
/// all normalize to `p - q == 1`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CanonicalEqKey {
    width: u32,
    coeffs: Vec<(Term, BvVal)>,
    rhs: BvVal,
}

impl CanonicalEqKey {
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn rhs(&self) -> &BvVal {
        &self.rhs
    }

    pub fn coeffs(&self) -> &[(Term, BvVal)] {
        &self.coeffs
    }
}

/// Outcome of normalizing `lhs == rhs` modulo `2^w`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CanonicalEqResult {
    Same,
    Different,
    Key(CanonicalEqKey),
}

/// Peels same-width wrapping `BvAdd`, `BvSub`, `BvNeg`, and `Const` nodes into
/// `coeffs` and `const_acc`, returning `false` if the node budget is exhausted.
///
/// Never descends through `Concat` (zero-extend), `SignExt`, `Extract`, or any
/// non-linear operator.
fn peel_linear(
    terms: &Terms,
    root: Term,
    width: u32,
    sign_positive: bool,
    coeffs: &mut BTreeMap<Term, BvVal>,
    const_acc: &mut BvVal,
    budget: &mut usize,
) -> bool {
    let mut stack = vec![(root, sign_positive)];
    while let Some((t, pos)) = stack.pop() {
        let Some(next) = budget.checked_sub(1) else {
            return false;
        };
        *budget = next;
        debug_assert_eq!(terms.width(t), width);
        if let Some(c) = terms.bv_value(t) {
            *const_acc = if pos { const_acc.add(c) } else { const_acc.sub(c) };
            continue;
        }
        match terms.kind(t) {
            Kind::BvAdd => {
                let (a, b) = (terms.arg(t, 0), terms.arg(t, 1));
                stack.push((b, pos));
                stack.push((a, pos));
            }
            Kind::BvSub => {
                let (a, b) = (terms.arg(t, 0), terms.arg(t, 1));
                stack.push((b, !pos));
                stack.push((a, pos));
            }
            Kind::BvNeg => {
                let a = terms.arg(t, 0);
                stack.push((a, !pos));
            }
            _ => {
                let delta = if pos { BvVal::from_u64(1, width) } else { BvVal::ones(width) };
                coeffs.entry(t).and_modify(|v| *v = v.add(&delta)).or_insert(delta);
            }
        }
    }
    true
}

/// Normalizes `lhs == rhs` into `CanonicalEqResult` strictly within their shared width.
pub fn canonical_eq_key(terms: &Terms, lhs: Term, rhs: Term) -> CanonicalEqResult {
    let Sort::BitVec(width) = terms.sort(lhs) else {
        panic!("expected bit-vector address sort, got {:?}", terms.sort(lhs));
    };
    assert_eq!(terms.sort(rhs), Sort::BitVec(width), "address widths differ");
    if lhs == rhs {
        return CanonicalEqResult::Same;
    }
    if let (Some(a), Some(b)) = (terms.bv_value(lhs), terms.bv_value(rhs)) {
        return if a == b { CanonicalEqResult::Same } else { CanonicalEqResult::Different };
    }
    let mut coeffs: BTreeMap<Term, BvVal> = BTreeMap::new();
    let mut const_lhs = BvVal::zero(width);
    let mut budget = MAX_PEEL_NODES * 2;
    let peeled = peel_linear(terms, lhs, width, true, &mut coeffs, &mut const_lhs, &mut budget)
        && peel_linear(terms, rhs, width, false, &mut coeffs, &mut const_lhs, &mut budget);
    if !peeled {
        let mut fallback_coeffs = BTreeMap::new();
        let one = BvVal::from_u64(1, width);
        let neg_one = BvVal::ones(width);
        fallback_coeffs.insert(lhs, one);
        fallback_coeffs.entry(rhs).and_modify(|v| *v = v.add(&neg_one)).or_insert(neg_one);
        fallback_coeffs.retain(|_, v| !v.is_zero());
        return CanonicalEqResult::Key(normalize_sign(width, fallback_coeffs, BvVal::zero(width)));
    }
    coeffs.retain(|_, v| !v.is_zero());
    let rhs_const = const_lhs.neg();
    if coeffs.is_empty() {
        return if rhs_const.is_zero() { CanonicalEqResult::Same } else { CanonicalEqResult::Different };
    }
    CanonicalEqResult::Key(normalize_sign(width, coeffs, rhs_const))
}

/// Normalizes equation sign deterministically so `p + i == q + j` and `q + j == p + i`
/// produce the exact same key.
fn normalize_sign(width: u32, coeffs: BTreeMap<Term, BvVal>, mut rhs: BvVal) -> CanonicalEqKey {
    let mut flip = false;
    let mut found_asymmetric = false;
    for c in coeffs.values() {
        if *c != c.neg() {
            flip = c.msb();
            found_asymmetric = true;
            break;
        }
    }
    if !found_asymmetric && rhs.msb() {
        flip = true;
    }
    let mut out: Vec<(Term, BvVal)> = coeffs.into_iter().collect();
    if flip {
        for (_, c) in &mut out {
            *c = c.neg();
        }
        rhs = rhs.neg();
    }
    CanonicalEqKey { width, coeffs: out, rhs }
}

/// Classifies the static relation between two bit-vector address terms of equal width.
pub fn classify_address_pair(terms: &Terms, lhs: Term, rhs: Term) -> AddressRelation {
    let Sort::BitVec(width) = terms.sort(lhs) else {
        panic!("expected bit-vector address sort, got {:?}", terms.sort(lhs));
    };
    assert_eq!(terms.sort(rhs), Sort::BitVec(width), "address widths differ");
    if lhs == rhs {
        return AddressRelation::Same;
    }
    if let (Some(a), Some(b)) = (terms.bv_value(lhs), terms.bv_value(rhs)) {
        return if a == b { AddressRelation::Same } else { AddressRelation::Different };
    }
    match canonical_eq_key(terms, lhs, rhs) {
        CanonicalEqResult::Same => return AddressRelation::Same,
        CanonicalEqResult::Different => return AddressRelation::Different,
        CanonicalEqResult::Key(_) => {}
    }
    if width <= 64
        && let Some(eq) = domain::eq(&terms.raw_domain(lhs), &terms.raw_domain(rhs))
    {
        return if eq { AddressRelation::Same } else { AddressRelation::Different };
    }
    if let (Kind::SignExt(k1), Kind::SignExt(k2)) = (terms.kind(lhs), terms.kind(rhs))
        && k1 == k2
    {
        return classify_address_pair(terms, terms.arg(lhs, 0), terms.arg(rhs, 0));
    }
    if terms.indices_differ(lhs, rhs) {
        return AddressRelation::Different;
    }
    AddressRelation::MayAlias
}

/// Builds or reuses a canonical Boolean predicate equivalent to `lhs == rhs` modulo `2^w`.
///
/// Updates `stats` and increments `reused` when an existing cached predicate is returned.
/// Respects `terms.over_limit()`: past the limit, avoids introducing new subtraction nodes
/// and falls back directly to `terms.eq(lhs, rhs)`.
pub fn canonical_eq_with_cache(
    terms: &mut Terms,
    lhs: Term,
    rhs: Term,
    cache: &mut BTreeMap<CanonicalEqKey, Term>,
    stats: &mut AliasStats,
    reused: &mut u64,
) -> Term {
    let rel = classify_address_pair(terms, lhs, rhs);
    stats.record(rel);
    match rel {
        AddressRelation::Same => return terms.tt(),
        AddressRelation::Different => return terms.ff(),
        AddressRelation::MayAlias => {}
    }
    let CanonicalEqResult::Key(key) = canonical_eq_key(terms, lhs, rhs) else {
        unreachable!("MayAlias cannot yield Same/Different canonical key");
    };
    if let Some(&pred) = cache.get(&key) {
        *reused = reused.saturating_add(1);
        return pred;
    }
    let pred = if terms.over_limit() { terms.eq(lhs, rhs) } else { materialize_key(terms, &key, lhs, rhs) };
    cache.insert(key, pred);
    pred
}

fn materialize_key(terms: &mut Terms, key: &CanonicalEqKey, lhs: Term, rhs: Term) -> Term {
    match key.coeffs.as_slice() {
        [(a, c)] if c.is_one() => {
            let k = terms.bv(key.rhs.clone());
            terms.eq(*a, k)
        }
        [(a, c1), (b, c2)] if c1.is_one() && *c2 == c1.neg() => {
            if key.rhs.is_zero() {
                terms.eq(*a, *b)
            } else {
                let diff = terms.bvsub(*a, *b);
                let k = terms.bv(key.rhs.clone());
                terms.eq(diff, k)
            }
        }
        _ => terms.eq(lhs, rhs),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_width_modular_wraparound_and_offsets() {
        let mut t = Terms::new();
        let x = t.declare_bv("x", 64);
        let y = t.declare_bv("y", 64);
        let max = t.bv_u64(u64::MAX, 64);
        let one = t.bv_u64(1, 64);
        let two = t.bv_u64(2, 64);

        let x_max = t.bvadd(x, max);
        let wrapped = t.bvadd(x_max, one);
        assert_eq!(classify_address_pair(&t, x, wrapped), AddressRelation::Same);

        let minus_one = t.bvsub(x, one);
        let plus_max = t.bvadd(x, max);
        assert_eq!(classify_address_pair(&t, minus_one, plus_max), AddressRelation::Same);

        let x1 = t.bvadd(x, one);
        let x2 = t.bvadd(x, two);
        let y1 = t.bvadd(y, one);
        assert_eq!(classify_address_pair(&t, x1, x2), AddressRelation::Different);
        assert_eq!(classify_address_pair(&t, x, x1), AddressRelation::Different);
        assert_eq!(classify_address_pair(&t, x1, y1), AddressRelation::MayAlias);

        let y2 = t.bvadd(y, two);
        let xy1 = t.bvadd(x, y1);
        let yx1 = t.bvadd(y1, x);
        let yx2 = t.bvadd(y2, x);
        assert_eq!(classify_address_pair(&t, xy1, yx1), AddressRelation::Same);
        assert_eq!(classify_address_pair(&t, xy1, yx2), AddressRelation::Different);
    }

    #[test]
    fn never_distributes_zext_or_sext_through_wrapping_arithmetic() {
        let mut t = Terms::new();
        let x = t.declare_bv("x", 8);
        let one8 = t.bv_u64(1, 8);
        let two8 = t.bv_u64(2, 8);
        let one64 = t.bv_u64(1, 64);

        let x_plus_1 = t.bvadd(x, one8);
        let x_plus_2 = t.bvadd(x, two8);
        let zext_sum = t.zext(x_plus_1, 56);
        let zext_x = t.zext(x, 56);
        let sum_zext = t.bvadd(zext_x, one64);
        assert_eq!(classify_address_pair(&t, zext_sum, sum_zext), AddressRelation::MayAlias);

        let zext_sum2 = t.zext(x_plus_2, 56);
        assert_eq!(classify_address_pair(&t, zext_sum, zext_sum2), AddressRelation::Different);

        let sext_sum = t.sext(x_plus_1, 56);
        let sext_x = t.sext(x, 56);
        let sum_sext = t.bvadd(sext_x, one64);
        let sext_sum2 = t.sext(x_plus_2, 56);
        assert_eq!(classify_address_pair(&t, sext_sum, sum_sext), AddressRelation::MayAlias);
        assert_eq!(classify_address_pair(&t, sext_sum, sext_sum2), AddressRelation::Different);

        let ff8 = t.bv_u64(0xff, 8);
        let x_ff = t.bvadd(x, ff8);
        let zext_x_ff = t.zext(x_ff, 56);
        let zext_wrap = t.bvadd(zext_x_ff, one64);
        assert_eq!(classify_address_pair(&t, zext_wrap, zext_x), AddressRelation::MayAlias);
    }

    #[test]
    fn shares_canonical_predicates_across_offset_neighbors() {
        let mut t = Terms::new();
        let p = t.declare_bv("p", 64);
        let q = t.declare_bv("q", 64);
        let one = t.bv_u64(1, 64);
        let two = t.bv_u64(2, 64);
        let mut cache = BTreeMap::new();
        let mut stats = AliasStats::default();
        let mut reused = 0u64;

        let p0 = p;
        let p1 = t.bvadd(p, one);
        let q0 = q;
        let q1 = t.bvadd(q, one);
        let q2 = t.bvadd(q, two);

        let e0 = canonical_eq_with_cache(&mut t, p0, q1, &mut cache, &mut stats, &mut reused);
        let e1 = canonical_eq_with_cache(&mut t, p1, q2, &mut cache, &mut stats, &mut reused);
        let e2 = canonical_eq_with_cache(&mut t, q2, p1, &mut cache, &mut stats, &mut reused);
        assert_eq!(e0, e1);
        assert_eq!(e0, e2);
        assert_eq!(reused, 2);
        assert_eq!(cache.len(), 1);

        let eq00 = canonical_eq_with_cache(&mut t, p0, q0, &mut cache, &mut stats, &mut reused);
        let eq11 = canonical_eq_with_cache(&mut t, p1, q1, &mut cache, &mut stats, &mut reused);
        assert_eq!(eq00, eq11);
        assert_eq!(reused, 3);
        assert_eq!(cache.len(), 2);
        assert_eq!(stats.may_alias, 5);
    }

    #[test]
    fn supports_width_one_and_wide_addresses() {
        let mut t = Terms::new();
        let b = t.declare_bv("b", 1);
        let one1 = t.bv_u64(1, 1);
        let b1 = t.bvadd(b, one1);
        let neg_b = t.bvneg(b);
        assert_eq!(classify_address_pair(&t, b, b1), AddressRelation::Different);
        assert_eq!(classify_address_pair(&t, b, neg_b), AddressRelation::Same);

        let w256_a = t.declare_bv("w256_a", 256);
        let w256_b = t.declare_bv("w256_b", 256);
        let one256 = t.bv_u64(1, 256);
        let ones256 = t.bv_ones(256);
        let a_ones = t.bvadd(w256_a, ones256);
        let wrapped = t.bvadd(a_ones, one256);
        let a_plus_1 = t.bvadd(w256_a, one256);
        assert_eq!(classify_address_pair(&t, w256_a, wrapped), AddressRelation::Same);
        assert_eq!(classify_address_pair(&t, w256_a, a_plus_1), AddressRelation::Different);
        assert_eq!(classify_address_pair(&t, w256_a, w256_b), AddressRelation::MayAlias);
    }

    #[test]
    fn peels_nested_sums_within_budget_and_fails_closed() {
        let mut t = Terms::new();
        t.set_limit(Some(0));
        let x = t.declare_bv("x", 64);
        let one = t.bv_u64(1, 64);
        let two = t.bv_u64(2, 64);
        let three = t.bv_u64(3, 64);
        let x1 = t.bvadd(x, one);
        let nested = t.bvadd(x1, two);
        let direct = t.bvadd(x, three);
        assert_eq!(classify_address_pair(&t, nested, direct), AddressRelation::Same);

        // Deep uncollapsed sum chain exceeds MAX_PEEL_NODES and fails closed to MayAlias.
        let mut deep = x;
        for i in 0..80 {
            let yi = t.declare_bv(&format!("y{i}"), 64);
            deep = t.bvadd(deep, yi);
        }
        assert_eq!(classify_address_pair(&t, deep, x), AddressRelation::MayAlias);
    }
}
