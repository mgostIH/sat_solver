//! Bounded word-level equality proofs. Work on the difference of the two
//! sides, never a new assertion: a failed match leaves the original DAG intact.
//! In particular, certified CNF generation does not trust this pass.

use crate::BvVal;
use crate::obligation::{EqualityBudget, ExactEq};
use crate::term::{FxMap, Kind, Term, Terms};

#[derive(PartialEq, Eq, Hash)]
enum Atom {
    Word(Term),
    Product(Term, Term),
    Common(Term, Term),
    Mask(Term, BvVal),
}

struct Row {
    offset: BvVal,
    coefficients: FxMap<Atom, BvVal>,
}

impl Row {
    fn add(&mut self, atom: Atom, scale: BvVal) {
        self.coefficients.entry(atom).and_modify(|v| *v = v.add(&scale)).or_insert(scale);
    }

    /// Each atom is an integer. If all coefficients are divisible by 2^k,
    /// the constant must also be divisible by 2^k. Never divide by a nonunit.
    fn decided(&self) -> Option<bool> {
        if self.coefficients.is_empty() {
            return Some(self.offset.is_zero());
        }
        if self.offset.is_zero() {
            return None;
        }
        let k = trailing_zeros(&self.offset);
        self.coefficients.values().all(|v| trailing_zeros(v) > k).then_some(false)
    }

    fn same_equation(&self, other: &Self) -> bool {
        if self.offset.width() != other.offset.width() || self.coefficients.len() != other.coefficients.len() {
            return false;
        }
        self.offset == other.offset && self.coefficients == other.coefficients
            || self.offset == other.offset.neg()
                && self.coefficients.iter().all(|(a, v)| other.coefficients.get(a).is_some_and(|u| v == &u.neg()))
    }
}

pub(crate) fn trailing_zeros(v: &BvVal) -> u32 {
    v.limbs()
        .iter()
        .enumerate()
        .find_map(|(i, x)| (*x != 0).then(|| i as u32 * 64 + x.trailing_zeros()))
        .unwrap_or(v.width())
}

// A constant shift is stored as high ++ zero. Its high part (and any
// descendants reached by distributing over ring or bitwise operations) is
// multiplied by 2^shift. Replacing a low slice by its input is sound only when
// every omitted bit is annihilated by `scale` modulo 2^w:
// `trailing_zeros(scale) + width(x) >= w`.
fn low_input(t: &Terms, x: Term, scale_zeros: u32, w: u32) -> Term {
    if matches!(t.kind(x), Kind::Extract { lo: 0, .. }) && scale_zeros.saturating_add(t.width(x)) >= w {
        t.arg(x, 0)
    } else {
        x
    }
}

/// Zero-extension preserves exact nonnegative integer value, so leading zero
/// prefixes can be stripped when forming terminal atom keys (never before
/// descending into wrapping arithmetic inside the inner term).
fn strip_zero_prefix(t: &Terms, mut x: Term) -> Term {
    while t.kind(x) == Kind::Concat && t.bv_value(t.arg(x, 0)).is_some_and(BvVal::is_zero) {
        x = t.arg(x, 1);
    }
    x
}

fn ordered(x: Term, y: Term) -> (Term, Term) {
    if x < y { (x, y) } else { (y, x) }
}

enum DiffOutcome {
    NotApplicable,
    Exhausted,
    Row(Row),
}

fn difference(t: &Terms, eq: Term) -> Option<Row> {
    if t.kind(eq) != Kind::Eq {
        return None;
    }
    let mut fuel = 128usize;
    match difference_pair(t, t.arg(eq, 0), t.arg(eq, 1), &mut fuel) {
        DiffOutcome::Row(row) => Some(row),
        DiffOutcome::NotApplicable | DiffOutcome::Exhausted => None,
    }
}

fn difference_pair(t: &Terms, a: Term, b: Term, fuel: &mut usize) -> DiffOutcome {
    if t.sort(a) != t.sort(b)
        || !t.sort(a).is_bv()
        || ![a, b].iter().any(|&x| {
            matches!(
                t.kind(x),
                Kind::BvAdd
                    | Kind::BvSub
                    | Kind::BvMul
                    | Kind::BvNeg
                    | Kind::BvNot
                    | Kind::BvXor
                    | Kind::BvOr
                    | Kind::Concat
            )
        })
    {
        return DiffOutcome::NotApplicable;
    }
    let w = t.width(a);
    let mut row = Row { offset: BvVal::zero(w), coefficients: FxMap::default() };
    let mut work = vec![(Atom::Word(a), BvVal::from_u64(1, w)), (Atom::Word(b), BvVal::ones(w))];
    // Bound paths, not just distinct nodes: distributing products or expanding
    // a shared sum can otherwise take exponential time. No partial result.
    while let Some((atom, scale)) = work.pop() {
        let Some(next_fuel) = fuel.checked_sub(1) else {
            return DiffOutcome::Exhausted;
        };
        *fuel = next_fuel;
        if scale.is_zero() {
            continue;
        }
        let scale_zeros = trailing_zeros(&scale);
        match atom {
            Atom::Word(x) => {
                let x = low_input(t, x, scale_zeros, w);
                let fits_mod = scale_zeros.saturating_add(t.width(x)) >= w;
                let args = t.args(x);
                match t.kind(x) {
                    Kind::Const(_) => {
                        let Some(c) = t.bv_value(x) else {
                            return DiffOutcome::NotApplicable;
                        };
                        let c = c.resize(w);
                        row.offset = row.offset.add(&scale.mul(&c));
                    }
                    Kind::Concat
                        if t.bv_value(args[0]).is_some_and(BvVal::is_zero) && t.kind(args[1]) == Kind::BvAnd =>
                    {
                        work.push((Atom::Common(t.arg(args[1], 0), t.arg(args[1], 1)), scale));
                    }
                    Kind::BvNeg | Kind::BvNot if fits_mod => {
                        if t.kind(x) == Kind::BvNot {
                            row.offset = row.offset.sub(&scale);
                        }
                        work.push((Atom::Word(args[0]), scale.neg()));
                    }
                    Kind::BvAdd | Kind::BvSub if fits_mod => {
                        let rhs = if t.kind(x) == Kind::BvAdd { scale.clone() } else { scale.neg() };
                        work.push((Atom::Word(args[1]), rhs));
                        work.push((Atom::Word(args[0]), scale));
                    }
                    Kind::Concat if fits_mod && t.bv_value(args[1]).is_some_and(BvVal::is_zero) => {
                        work.push((Atom::Word(args[0]), scale.shl_const(t.width(args[1]))));
                    }
                    Kind::BvMul if fits_mod => work.push((Atom::Product(args[0], args[1]), scale)),
                    Kind::BvAnd if fits_mod => work.push((Atom::Common(args[0], args[1]), scale)),
                    Kind::BvOr | Kind::BvXor if fits_mod => {
                        // x | y = x + y - (x & y); XOR subtracts the carry twice.
                        let carry = if t.kind(x) == Kind::BvXor { scale.shl_const(1) } else { scale.clone() };
                        work.push((Atom::Common(args[0], args[1]), carry.neg()));
                        work.push((Atom::Word(args[0]), scale.clone()));
                        work.push((Atom::Word(args[1]), scale));
                    }
                    _ => row.add(Atom::Word(low_input(t, strip_zero_prefix(t, x), scale_zeros, w)), scale),
                }
            }
            Atom::Product(x, y) => {
                // Distribute in the scratch row only. A surviving nonlinear
                // product is opaque; do not materialize any multiplier here.
                let (x, y) = ordered(low_input(t, x, scale_zeros, w), low_input(t, y, scale_zeros, w));
                if let Some((c, factor)) = t.bv_value(x).map(|c| (c, y)).or_else(|| t.bv_value(y).map(|c| (c, x))) {
                    work.push((Atom::Word(factor), scale.mul(&c.resize(w))));
                } else if let Some((sum, factor)) = [(x, y), (y, x)].into_iter().find(|&(s, _)| {
                    scale_zeros.saturating_add(t.width(s)) >= w && matches!(t.kind(s), Kind::BvAdd | Kind::BvSub)
                }) {
                    let rhs = if t.kind(sum) == Kind::BvAdd { scale.clone() } else { scale.neg() };
                    work.push((Atom::Product(t.arg(sum, 1), factor), rhs));
                    work.push((Atom::Product(t.arg(sum, 0), factor), scale));
                } else {
                    let (sx, sy) = ordered(
                        low_input(t, strip_zero_prefix(t, x), scale_zeros, w),
                        low_input(t, strip_zero_prefix(t, y), scale_zeros, w),
                    );
                    row.add(Atom::Product(sx, sy), scale);
                }
            }
            Atom::Common(x, y) => {
                let (x, y) = ordered(low_input(t, x, scale_zeros, w), low_input(t, y, scale_zeros, w));
                if let Some((not, z)) = [(x, y), (y, x)].into_iter().find(|&(n, z)| {
                    t.kind(n) == Kind::BvNot
                        && (scale_zeros.saturating_add(t.width(n)) >= w || t.width(n) == t.width(z))
                }) {
                    // ~x & z = z - (x & z) holds as exact unsigned integers whenever
                    // width(~x) == width(z) (even below w).
                    work.push((Atom::Common(t.arg(not, 0), z), scale.neg()));
                    work.push((Atom::Word(z), scale));
                } else if let Some((k, z)) = t.bv_value(x).map(|k| (k, y)).or_else(|| t.bv_value(y).map(|k| (k, x))) {
                    // Choose the member of {mask, !mask} with bit zero clear.
                    let mask = k.resize(w);
                    if mask.bit(0) {
                        row.add(
                            Atom::Mask(low_input(t, strip_zero_prefix(t, z), scale_zeros, w), mask.not()),
                            scale.neg(),
                        );
                        work.push((Atom::Word(z), scale));
                    } else {
                        row.add(Atom::Mask(low_input(t, strip_zero_prefix(t, z), scale_zeros, w), mask), scale);
                    }
                } else {
                    let (sx, sy) = ordered(
                        low_input(t, strip_zero_prefix(t, x), scale_zeros, w),
                        low_input(t, strip_zero_prefix(t, y), scale_zeros, w),
                    );
                    row.add(Atom::Common(sx, sy), scale);
                }
            }
            Atom::Mask(_, _) => unreachable!("masks are terminal atoms"),
        }
    }
    row.coefficients.retain(|_, v| !v.is_zero());
    DiffOutcome::Row(row)
}

/// Bounded, read-only modular equality classification against immutable base anchors.
pub(crate) fn classify_equality(
    terms: &Terms,
    lhs: Term,
    rhs: Term,
    ctx: &Anchors,
    budget: &mut EqualityBudget,
) -> ExactEq {
    const PER_LEAF_FUEL: usize = 128;
    if lhs == rhs {
        return ExactEq::Equal;
    }
    if terms.sort(lhs) != terms.sort(rhs) || !terms.sort(lhs).is_bv() {
        return ExactEq::Unknown;
    }
    if budget.remaining == 0 {
        budget.cap_hit = true;
        return ExactEq::Unknown;
    }
    let initial = PER_LEAF_FUEL.min(budget.remaining);
    let mut fuel = initial;
    let outcome = difference_pair(terms, lhs, rhs, &mut fuel);
    let spent = initial - fuel;
    budget.remaining = budget.remaining.saturating_sub(spent);
    let row = match outcome {
        DiffOutcome::Row(row) => row,
        DiffOutcome::Exhausted => {
            budget.cap_hit = true;
            return ExactEq::Unknown;
        }
        DiffOutcome::NotApplicable => return ExactEq::Unknown,
    };
    match row.decided() {
        Some(true) => ExactEq::Equal,
        Some(false) => ExactEq::Different,
        None => {
            for anchor in &ctx.positive {
                let cost = 1usize.saturating_add(row.coefficients.len());
                let Some(next) = budget.remaining.checked_sub(cost) else {
                    budget.cap_hit = true;
                    return ExactEq::Unknown;
                };
                budget.remaining = next;
                if row.same_equation(anchor) {
                    return ExactEq::Equal;
                }
            }
            for anchor in &ctx.negative {
                let cost = 1usize.saturating_add(row.coefficients.len());
                let Some(next) = budget.remaining.checked_sub(cost) else {
                    budget.cap_hit = true;
                    return ExactEq::Unknown;
                };
                budget.remaining = next;
                if row.same_equation(anchor) {
                    return ExactEq::Different;
                }
            }
            ExactEq::Unknown
        }
    }
}

/// Both polarities matter: a probe can assert a difference that the base
/// forbids, or negate one that the base requires. Only compare up to sign.
#[derive(Default)]
pub(crate) struct Anchors {
    positive: Vec<Row>,
    negative: Vec<Row>,
}

impl Anchors {
    /// Normalize only `roots`. A prepared base keeps its rows; a sibling's
    /// scratch rows never become assumptions of the next check.
    pub(crate) fn contradiction(&self, t: &Terms, roots: &[Term], cache: Option<&mut Self>) -> bool {
        const LIMIT: usize = 16;
        let mut local = Self::default();
        let need_positive =
            cache.is_some() || roots.iter().any(|&r| t.kind(r) == Kind::Not && t.kind(t.arg(r, 0)) == Kind::Eq);
        for &r in roots {
            if let Some(row) = difference(t, r) {
                if row.decided() == Some(false) || self.negative.iter().any(|a| row.same_equation(a)) {
                    return true;
                }
                if need_positive && local.positive.len() < LIMIT {
                    local.positive.push(row);
                }
            }
        }
        for &r in roots {
            if t.kind(r) == Kind::Not
                && let Some(row) = difference(t, t.arg(r, 0))
            {
                if row.decided() == Some(true)
                    || self.positive.iter().chain(&local.positive).any(|a| row.same_equation(a))
                {
                    return true;
                }
                if cache.is_some() && local.negative.len() < LIMIT {
                    local.negative.push(row);
                }
            }
        }
        if let Some(cache) = cache {
            *cache = local;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_prefix_and_low_slice_do_not_drop_upper_bits_or_wraparound() {
        let mut t = Terms::new();
        let z = t.declare_bv("z", 32);
        let w = t.declare_bv("w", 32);
        let u = t.declare_bv("u", 28);
        let v = t.declare_bv("v", 28);
        let z_lo = t.extract(z, 27, 0);
        let w_lo = t.extract(w, 27, 0);
        let and_lo = t.bvand(z_lo, w_lo);
        let zero4 = t.bv_zero(4);
        let lhs_and = t.concat(zero4, and_lo);
        let rhs_and = t.bvand(z, w);

        let anchors = Anchors::default();
        let mut budget = EqualityBudget::new(128);
        assert_eq!(classify_equality(&t, lhs_and, rhs_and, &anchors, &mut budget), ExactEq::Unknown);

        let sum28 = t.bvadd(u, v);
        let lhs_add = t.concat(zero4, sum28);
        let u32 = t.concat(zero4, u);
        let v32 = t.concat(zero4, v);
        let rhs_add = t.bvadd(u32, v32);
        let mut budget = EqualityBudget::new(128);
        assert_eq!(classify_equality(&t, lhs_add, rhs_add, &anchors, &mut budget), ExactEq::Unknown);

        // Domain-narrowed single operand: `(zext(x[14:0]) ^ y) + 2*(zext(x[14:0]) & y) == zext(x[14:0]) + y`.
        let x = t.declare_bv("x16", 16);
        let y = t.declare_bv("y16", 16);
        let x15 = t.extract(x, 14, 0);
        let z1 = t.bv_zero(1);
        let nx = t.concat(z1, x15);
        let xy_xor = t.bvxor(nx, y);
        let xy_and = t.bvand(nx, y);
        let two = t.bv_u64(2, 16);
        let two_and = t.bvmul(two, xy_and);
        let mod_l = t.bvadd(xy_xor, two_and);
        let mod_r = t.bvadd(nx, y);
        let mut budget = EqualityBudget::new(128);
        assert_eq!(classify_equality(&t, mod_l, mod_r, &anchors, &mut budget), ExactEq::Equal);
    }
}
