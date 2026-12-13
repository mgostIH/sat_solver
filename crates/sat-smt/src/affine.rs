//! Bounded word-level equality proofs. Work on the difference of the two
//! sides, never a new assertion: a failed match leaves the original DAG intact.
//! In particular, certified CNF generation does not trust this pass.

use crate::BvVal;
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
        let zeros = |v: &BvVal| {
            v.limbs()
                .iter()
                .enumerate()
                .find_map(|(i, x)| (*x != 0).then(|| i as u32 * 64 + x.trailing_zeros()))
                .unwrap_or(v.width())
        };
        let k = zeros(&self.offset);
        self.coefficients.values().all(|v| zeros(v) > k).then_some(false)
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

// A constant shift is stored as high ++ zero. Its high part (and any
// descendants reached by distributing over ring or bitwise operations) is
// multiplied by 2^shift. Thus replacing a low slice by its input is sound:
// every omitted bit is annihilated by the coefficient modulo 2^w. Never
// descend through an arbitrary widening, right shift, or non-low slice.
fn low_input(t: &Terms, x: Term) -> Term {
    if matches!(t.kind(x), Kind::Extract { lo: 0, .. }) { t.arg(x, 0) } else { x }
}

fn ordered(x: Term, y: Term) -> (Term, Term) {
    if x < y { (x, y) } else { (y, x) }
}

fn difference(t: &Terms, eq: Term) -> Option<Row> {
    if t.kind(eq) != Kind::Eq {
        return None;
    }
    let (a, b) = (t.arg(eq, 0), t.arg(eq, 1));
    if !t.sort(a).is_bv()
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
        return None;
    }
    let w = t.width(a);
    let mut row = Row { offset: BvVal::zero(w), coefficients: FxMap::default() };
    let mut work = vec![(Atom::Word(a), BvVal::from_u64(1, w)), (Atom::Word(b), BvVal::ones(w))];
    // Bound paths, not just distinct nodes: distributing products or expanding
    // a shared sum can otherwise take exponential time. No partial result.
    let mut fuel = 128usize;
    while let Some((atom, scale)) = work.pop() {
        fuel = fuel.checked_sub(1)?;
        if scale.is_zero() {
            continue;
        }
        match atom {
            Atom::Word(x) => {
                let x = low_input(t, x);
                let args = t.args(x);
                match t.kind(x) {
                    Kind::Const(_) => {
                        let c = t.bv_value(x)?.resize(w);
                        row.offset = row.offset.add(&scale.mul(&c));
                    }
                    Kind::BvNeg | Kind::BvNot => {
                        if t.kind(x) == Kind::BvNot {
                            row.offset = row.offset.sub(&scale);
                        }
                        work.push((Atom::Word(args[0]), scale.neg()));
                    }
                    Kind::BvAdd | Kind::BvSub => {
                        let rhs = if t.kind(x) == Kind::BvAdd { scale.clone() } else { scale.neg() };
                        work.push((Atom::Word(args[1]), rhs));
                        work.push((Atom::Word(args[0]), scale));
                    }
                    Kind::Concat if t.bv_value(args[1]).is_some_and(BvVal::is_zero) => {
                        work.push((Atom::Word(args[0]), scale.shl_const(t.width(args[1]))));
                    }
                    Kind::BvMul => work.push((Atom::Product(args[0], args[1]), scale)),
                    Kind::BvAnd => work.push((Atom::Common(args[0], args[1]), scale)),
                    Kind::BvOr | Kind::BvXor => {
                        // x | y = x + y - (x & y); XOR subtracts the carry twice.
                        let carry = if t.kind(x) == Kind::BvXor { scale.shl_const(1) } else { scale.clone() };
                        work.push((Atom::Common(args[0], args[1]), carry.neg()));
                        work.push((Atom::Word(args[0]), scale.clone()));
                        work.push((Atom::Word(args[1]), scale));
                    }
                    _ => row.add(Atom::Word(x), scale),
                }
            }
            Atom::Product(x, y) => {
                // Distribute in the scratch row only. A surviving nonlinear
                // product is opaque; do not materialize any multiplier here.
                let (x, y) = ordered(low_input(t, x), low_input(t, y));
                if let Some((c, factor)) = t.bv_value(x).map(|c| (c, y)).or_else(|| t.bv_value(y).map(|c| (c, x))) {
                    work.push((Atom::Word(factor), scale.mul(&c.resize(w))));
                } else if let Some((sum, factor)) =
                    [(x, y), (y, x)].into_iter().find(|&(s, _)| matches!(t.kind(s), Kind::BvAdd | Kind::BvSub))
                {
                    let rhs = if t.kind(sum) == Kind::BvAdd { scale.clone() } else { scale.neg() };
                    work.push((Atom::Product(t.arg(sum, 1), factor), rhs));
                    work.push((Atom::Product(t.arg(sum, 0), factor), scale));
                } else {
                    row.add(Atom::Product(x, y), scale);
                }
            }
            Atom::Common(x, y) => {
                let (x, y) = ordered(low_input(t, x), low_input(t, y));
                if let Some((not, z)) = [(x, y), (y, x)].into_iter().find(|&(n, _)| t.kind(n) == Kind::BvNot) {
                    // ~x & z = z - (x & z).
                    work.push((Atom::Common(t.arg(not, 0), z), scale.neg()));
                    work.push((Atom::Word(z), scale));
                } else if let Some((k, z)) = t.bv_value(x).map(|k| (k, y)).or_else(|| t.bv_value(y).map(|k| (k, x))) {
                    // Choose the member of {mask, !mask} with bit zero clear.
                    let mask = k.resize(w);
                    if mask.bit(0) {
                        row.add(Atom::Mask(z, mask.not()), scale.neg());
                        work.push((Atom::Word(z), scale));
                    } else {
                        row.add(Atom::Mask(z, mask), scale);
                    }
                } else {
                    row.add(Atom::Common(x, y), scale);
                }
            }
            Atom::Mask(_, _) => unreachable!("masks are terminal atoms"),
        }
    }
    row.coefficients.retain(|_, v| !v.is_zero());
    Some(row)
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
