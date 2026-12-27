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

/// Shared budget of wrapping-arithmetic nodes peeled across both sides (`MAX_PEEL_NODES * 2`).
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

/// Arena-bound cache of canonical modular equality predicates.
///
/// Every lookup and insertion asserts that `terms.arena_id()` matches the arena this
/// cache was created for, failing closed if term IDs from another store are passed.
#[derive(Clone, Debug)]
pub struct AliasCache {
    arena_id: u64,
    entries: BTreeMap<CanonicalEqKey, Term>,
}

impl AliasCache {
    /// Creates an empty cache bound to `terms`'s arena.
    pub fn new(terms: &Terms) -> AliasCache {
        AliasCache { arena_id: terms.arena_id(), entries: BTreeMap::new() }
    }

    pub fn arena_id(&self) -> u64 {
        self.arena_id
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn get(&self, terms: &Terms, key: &CanonicalEqKey) -> Option<Term> {
        assert_eq!(self.arena_id, terms.arena_id(), "AliasCache used across distinct Terms arenas");
        self.entries.get(key).copied()
    }

    fn insert(&mut self, terms: &Terms, key: CanonicalEqKey, pred: Term) {
        assert_eq!(self.arena_id, terms.arena_id(), "AliasCache used across distinct Terms arenas");
        self.entries.insert(key, pred);
    }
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

/// Classifies `(lhs, rhs)` while computing `canonical_eq_key` at most once.
pub(crate) fn classify_and_key(terms: &Terms, lhs: Term, rhs: Term) -> (AddressRelation, Option<CanonicalEqKey>) {
    let Sort::BitVec(width) = terms.sort(lhs) else {
        panic!("expected bit-vector address sort, got {:?}", terms.sort(lhs));
    };
    assert_eq!(terms.sort(rhs), Sort::BitVec(width), "address widths differ");
    if lhs == rhs {
        return (AddressRelation::Same, None);
    }
    if let (Some(a), Some(b)) = (terms.bv_value(lhs), terms.bv_value(rhs)) {
        let rel = if a == b { AddressRelation::Same } else { AddressRelation::Different };
        return (rel, None);
    }
    let outer_key = match canonical_eq_key(terms, lhs, rhs) {
        CanonicalEqResult::Same => return (AddressRelation::Same, None),
        CanonicalEqResult::Different => return (AddressRelation::Different, None),
        CanonicalEqResult::Key(key) => key,
    };
    if width <= 64
        && let Some(eq) = domain::eq(&terms.raw_domain(lhs), &terms.raw_domain(rhs))
    {
        let rel = if eq { AddressRelation::Same } else { AddressRelation::Different };
        return (rel, None);
    }
    // Iteratively peel matching SignExt wrappers without returning an inner key for the outer pair.
    let (mut cur_l, mut cur_r) = (lhs, rhs);
    let mut peeled_any = false;
    for _ in 0..MAX_PEEL_NODES {
        let (Kind::SignExt(k1), Kind::SignExt(k2)) = (terms.kind(cur_l), terms.kind(cur_r)) else {
            break;
        };
        if k1 != k2 {
            break;
        }
        peeled_any = true;
        cur_l = terms.arg(cur_l, 0);
        cur_r = terms.arg(cur_r, 0);
        if cur_l == cur_r {
            return (AddressRelation::Same, None);
        }
        if let (Some(a), Some(b)) = (terms.bv_value(cur_l), terms.bv_value(cur_r)) {
            let rel = if a == b { AddressRelation::Same } else { AddressRelation::Different };
            return (rel, None);
        }
        match canonical_eq_key(terms, cur_l, cur_r) {
            CanonicalEqResult::Same => return (AddressRelation::Same, None),
            CanonicalEqResult::Different => return (AddressRelation::Different, None),
            CanonicalEqResult::Key(_) => {}
        }
        if terms.width(cur_l) <= 64
            && let Some(eq) = domain::eq(&terms.raw_domain(cur_l), &terms.raw_domain(cur_r))
        {
            let rel = if eq { AddressRelation::Same } else { AddressRelation::Different };
            return (rel, None);
        }
        if terms.indices_differ(cur_l, cur_r) {
            return (AddressRelation::Different, None);
        }
    }
    if (!peeled_any || cur_l != lhs || cur_r != rhs) && terms.indices_differ(lhs, rhs) {
        return (AddressRelation::Different, None);
    }
    (AddressRelation::MayAlias, Some(outer_key))
}

/// Classifies the static relation between two bit-vector address terms of equal width.
pub fn classify_address_pair(terms: &Terms, lhs: Term, rhs: Term) -> AddressRelation {
    classify_and_key(terms, lhs, rhs).0
}

/// Builds or reuses a canonical predicate for an already-classified `MayAlias` pair.
pub(crate) fn canonical_eq_from_key(
    terms: &mut Terms,
    lhs: Term,
    rhs: Term,
    key: CanonicalEqKey,
    cache: &mut AliasCache,
    stats: &mut AliasStats,
    reused: &mut u64,
) -> Term {
    assert_eq!(cache.arena_id(), terms.arena_id(), "AliasCache used across distinct Terms arenas");
    stats.record(AddressRelation::MayAlias);
    if let Some(pred) = cache.get(terms, &key) {
        *reused = reused.saturating_add(1);
        return pred;
    }
    let pred = if terms.over_limit() { terms.eq(lhs, rhs) } else { materialize_key(terms, &key, lhs, rhs) };
    cache.insert(terms, key, pred);
    pred
}

/// Builds or reuses a canonical Boolean predicate equivalent to `lhs == rhs` modulo `2^w`.
///
/// Updates `stats` and increments `reused` when an existing cached predicate is returned.
/// Asserts that `cache` belongs to `terms`'s arena, and respects `terms.over_limit()`:
/// past the limit, avoids introducing new subtraction nodes and falls back to `terms.eq(lhs, rhs)`.
pub fn canonical_eq_with_cache(
    terms: &mut Terms,
    lhs: Term,
    rhs: Term,
    cache: &mut AliasCache,
    stats: &mut AliasStats,
    reused: &mut u64,
) -> Term {
    assert_eq!(cache.arena_id(), terms.arena_id(), "AliasCache used across distinct Terms arenas");
    let (rel, key) = classify_and_key(terms, lhs, rhs);
    match rel {
        AddressRelation::Same => {
            stats.record(rel);
            terms.tt()
        }
        AddressRelation::Different => {
            stats.record(rel);
            terms.ff()
        }
        AddressRelation::MayAlias => {
            let key = key.expect("MayAlias yields a canonical key");
            canonical_eq_from_key(terms, lhs, rhs, key, cache, stats, reused)
        }
    }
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
        let mut cache = AliasCache::new(&t);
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

    #[test]
    fn neg_sub_self_sub_self_negating_coeffs_and_over_limit_cache() {
        let mut t = Terms::new();
        let a = t.declare_bv("a", 8);
        let b = t.declare_bv("b", 8);
        let sub_ab = t.bvsub(a, b);
        let neg_sub = t.bvneg(sub_ab);
        let sub_ba = t.bvsub(b, a);
        assert_eq!(classify_address_pair(&t, neg_sub, sub_ba), AddressRelation::Same);

        let sub_aa = t.bvsub(a, a);
        let zero8 = t.bv_zero(8);
        assert_eq!(classify_address_pair(&t, sub_aa, zero8), AddressRelation::Same);

        // Mixed self-negating coefficient (2^(w-1) = 8 for w = 4) with an asymmetric
        // coefficient (b: +1 vs -1): the loop skips 8 == -8 and normalizes on b's sign.
        let a4 = t.declare_bv("a4", 4);
        let b4 = t.declare_bv("b4", 4);
        let zero4 = t.bv_zero(4);
        let one4 = t.bv_u64(1, 4);
        let neg_one4 = t.bv_u64(15, 4);
        let a_x2 = t.bvadd(a4, a4);
        let a_x4 = t.bvadd(a_x2, a_x2);
        let a_x8 = t.bvadd(a_x4, a_x4);
        let s_pos = t.bvadd(a_x8, b4);
        let lhs_pos = t.bvadd(s_pos, one4);
        let s_neg = t.bvsub(a_x8, b4);
        let lhs_neg = t.bvadd(s_neg, neg_one4);
        let mut cache = AliasCache::new(&t);
        let mut stats = AliasStats::default();
        let mut reused = 0u64;
        let p1 = canonical_eq_with_cache(&mut t, lhs_pos, zero4, &mut cache, &mut stats, &mut reused);
        let p2 = canonical_eq_with_cache(&mut t, lhs_neg, zero4, &mut cache, &mut stats, &mut reused);
        assert_eq!(p1, p2);
        assert_eq!(reused, 1);

        // Pure self-negating coefficient normalizes solely by rhs.msb().
        let pure1 = t.bvadd(a_x8, one4);
        let pure2 = t.bvadd(a_x8, neg_one4);
        assert_eq!(canonical_eq_key(&t, pure1, zero4), canonical_eq_key(&t, pure2, zero4));
        let CanonicalEqResult::Key(pk) = canonical_eq_key(&t, pure1, zero4) else {
            panic!("expected Key for pure self-negating coeff equation");
        };
        assert_eq!(pk.rhs().to_u64(), Some(1));

        // Deep SignExt peeling is iterative and does not confuse outer keys.
        let mut sx = a;
        let mut sy = b;
        for _ in 0..4 {
            sx = t.sext(sx, 2);
            sy = t.sext(sy, 2);
        }
        assert_eq!(classify_address_pair(&t, sx, sy), AddressRelation::MayAlias);
        let CanonicalEqResult::Key(skey) = canonical_eq_key(&t, sx, sy) else {
            panic!("expected Key for distinct sext terms");
        };
        assert_eq!(skey.width(), 16);

        // Under over_limit, canonical_eq_with_cache falls back directly to terms.eq(lhs, rhs).
        let mut lim = Terms::new();
        let lp = lim.declare_bv("p", 64);
        let lq = lim.declare_bv("q", 64);
        let lone = lim.bv_u64(1, 64);
        let ltwo = lim.bv_u64(2, 64);
        let lp1 = lim.bvadd(lp, lone);
        let lq2 = lim.bvadd(lq, ltwo);
        lim.set_limit(Some(0));
        assert!(lim.over_limit());
        let before = lim.len();
        let mut lcache = AliasCache::new(&lim);
        let mut lstats = AliasStats::default();
        let mut lreused = 0u64;
        let pred = canonical_eq_with_cache(&mut lim, lp1, lq2, &mut lcache, &mut lstats, &mut lreused);
        let direct = lim.eq(lp1, lq2);
        assert_eq!(pred, direct);
        assert_eq!(lim.len(), before + 1, "over_limit path must not allocate a bvsub node");
    }

    #[test]
    #[should_panic(expected = "AliasCache used across distinct Terms arenas")]
    fn alias_cache_rejects_cross_arena_terms() {
        let mut t1 = Terms::new();
        let mut t2 = Terms::new();
        let p = t1.declare_bv("p", 64);
        let q = t1.declare_bv("q", 64);
        let r = t2.declare_bv("r", 64);
        let s = t2.declare_bv("s", 64);
        let mut cache = AliasCache::new(&t1);
        let mut stats = AliasStats::default();
        let mut reused = 0u64;
        let _ = canonical_eq_with_cache(&mut t1, p, q, &mut cache, &mut stats, &mut reused);
        let _ = canonical_eq_with_cache(&mut t2, r, s, &mut cache, &mut stats, &mut reused);
    }
}
