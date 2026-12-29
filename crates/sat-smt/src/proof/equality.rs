//! A packed identity describes the demand plan, not the history of the row
//! slab. There is one shared atom namespace for both sides, including opaque
//! bits. The consumer must reproduce the rows and check the asserted polarity.

use super::budget::Algebraic;
use super::{OriginExprId, ProofQuery};
use crate::gf2::BitAtom;
use crate::gf2_packed::{self, PackedOutcome};
use crate::term::FxMap;
use crate::{Gf2PackedOptions, Kind, Term};

/// Exact bitwise affine rules, constant masks/shifts, bit zero of modular
/// addition, subtraction and negation, sign test against zero, single-bit
/// equality, and ITE only for coincident branch coefficients. No domain facts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AffineProfile {
    BitwiseV1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitRoot {
    pub expr: OriginExprId,
    pub bit: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AtomOrigin {
    pub expr: OriginExprId,
    pub bit: u32,
}

impl AtomOrigin {
    pub(super) fn capture(budget: &Algebraic, atom: BitAtom) -> Option<Self> {
        Some(Self { expr: budget.id(atom.term)?, bit: atom.bit })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AffineConclusion {
    /// All corresponding rows coincide. Refutes a negated equality.
    Equal,
    /// One pair has identical coefficients and opposite constants. Refutes
    /// a positive equality, even if other pairs have different coefficients.
    Different { bit: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AffineEqualityEvidence {
    pub query: ProofQuery,
    /// The entire asserted conjunct, including the NOT when present.
    pub assertion: OriginExprId,
    pub left: OriginExprId,
    pub right: OriginExprId,
    pub normalization_profile: AffineProfile,
    pub conclusion: AffineConclusion,
    /// Both full operands in actual demand order, MSB first within each.
    pub demanded_roots: Box<[BitRoot]>,
    /// First postorder introduction. The constant is not an atom.
    pub shared_atoms: Box<[AtomOrigin]>,
}

pub(super) fn refute(
    budget: &mut Algebraic,
    roots: &[Term],
    limits: Gf2PackedOptions,
) -> Option<AffineEqualityEvidence> {
    if limits.max_work == 0 {
        return None;
    }
    let global = budget.meter.limit;
    let local = budget.meter.spent.get().saturating_add(limits.max_work);
    budget.meter.limit = global.map(|limit| limit.min(local));
    let result = scan(budget, roots, limits);
    budget.meter.limit = global;
    result
}

fn scan(budget: &Algebraic, roots: &[Term], limits: Gf2PackedOptions) -> Option<AffineEqualityEvidence> {
    let terms = budget.terms;
    let mut oversized = FxMap::default();
    let mut seen = FxMap::default();
    let mut stack: Vec<_> = roots.iter().rev().copied().collect();
    while let Some(assertion) = stack.pop() {
        budget.meter.charge(1).then_some(())?;
        if seen.insert(assertion, ()).is_some() {
            continue;
        }
        if terms.kind(assertion) == Kind::And {
            budget.meter.charge(terms.args(assertion).len()).then_some(())?;
            stack.extend(terms.args(assertion).iter().rev());
            continue;
        }
        let negated = terms.kind(assertion) == Kind::Not;
        let eq = if negated { terms.arg(assertion, 0) } else { assertion };
        if terms.kind(eq) != Kind::Eq || !terms.sort(terms.arg(eq, 0)).is_bv() {
            continue;
        }
        let pair = (terms.arg(eq, 0), terms.arg(eq, 1));
        if oversized.contains_key(&pair.0) || oversized.contains_key(&pair.1) {
            continue;
        }
        let mut plan = None;
        let outcome = gf2_packed::compare(terms, pair, limits, &budget.meter, &mut oversized, |order, columns| {
            plan = Some((order, columns));
        })
        .unwrap_or_else(PackedOutcome::Declined);
        if budget.stopped() {
            return None;
        }
        let conclusion = match (negated, outcome) {
            (true, PackedOutcome::Equal) => AffineConclusion::Equal,
            (false, PackedOutcome::Different { bit }) => AffineConclusion::Different { bit },
            _ => continue,
        };
        let ((first, second), columns) = plan?;
        let width = terms.width(first);
        budget.reserve::<AffineEqualityEvidence>(1)?;
        budget.reserve::<BitRoot>(2 * width as usize)?;
        budget.reserve::<AtomOrigin>(columns.len())?;
        let demanded_roots = [budget.id(first)?, budget.id(second)?]
            .into_iter()
            .flat_map(|expr| (0..width).rev().map(move |bit| BitRoot { expr, bit }))
            .collect();
        let shared_atoms = columns.into_iter().map(|a| AtomOrigin::capture(budget, a)).collect::<Option<_>>()?;
        return Some(AffineEqualityEvidence {
            query: budget.subject.query().clone(),
            assertion: budget.id(assertion)?,
            left: budget.id(pair.0)?,
            right: budget.id(pair.1)?,
            normalization_profile: AffineProfile::BitwiseV1,
            conclusion,
            demanded_roots,
            shared_atoms,
        });
    }
    None
}
