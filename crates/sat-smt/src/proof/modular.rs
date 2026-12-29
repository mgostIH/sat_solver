//! Extraction over Z/(2^w). Each original equation starts with weights +1
//! and -1 on its operands. Steps consume the *sum* of pending path weights
//! for one node, parents before children, so DAG sharing is explicit.

use super::{OriginExprId, ProofQuery, RowOrigin, Trace};
use crate::linear_bridge::{Direction, WordFact};
use crate::mod_linear::{ModBlock, ModGroup, ModStatus};
use crate::{BvVal, Term};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeRule {
    Exact,
    ZeroExtend,
    LowBits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModAtom {
    pub expr: OriginExprId,
    pub source_width: u32,
    pub matrix_width: u32,
    pub resize: ResizeRule,
}

/// The operation and operands come from `expr`, never a rewritten surrogate.
/// Expansion through n-bit arithmetic requires v2(scale) + n >= matrix width.
/// Otherwise the correctly resized result is an opaque column. `carry_sum`
/// names the two operands only for the checked XOR plus doubled AND identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModStep {
    pub expr: OriginExprId,
    pub scale: BvVal,
    pub carry_sum: Option<[OriginExprId; 2]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModRow {
    /// A word row starts at bit zero. For imports the exact length comes
    /// from the referenced prefix, scaled by 2^(width - length).
    pub origin: RowOrigin,
    /// Empty only for prefix imports, whose derivation is the exchange.
    pub steps: Box<[ModStep]>,
    pub coefficients: Box<[BvVal]>,
    pub rhs: BvVal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModExtractionEvidence {
    pub round: usize,
    pub width: u32,
    pub columns: Box<[ModAtom]>,
    pub rows: Box<[ModRow]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModContradictionEvidence {
    pub query: ProofQuery,
    pub extraction: Arc<ModExtractionEvidence>,
    pub lambda: Box<[BvVal]>,
    pub valuation: u32,
}

impl Trace<'_> {
    pub(crate) fn mod_step(&mut self, term: Term, scale: &BvVal, carry: Option<(Term, Term)>) -> Option<()> {
        self.budget.reserve::<ModStep>(1)?;
        self.budget.reserve::<u64>(scale.limbs().len())?;
        let carry_sum = match carry {
            Some((x, y)) => Some([self.budget.id(x)?, self.budget.id(y)?]),
            None => None,
        };
        self.steps.push(ModStep { expr: self.budget.id(term)?, scale: scale.clone(), carry_sum });
        Some(())
    }

    pub(crate) fn mod_input(&mut self, term: Term, width: u32) -> Option<()> {
        let origin = RowOrigin::Input { expr: self.budget.id(term)?, bit: 0 };
        self.budget.reserve::<ModRow>(1)?;
        let steps = std::mem::take(&mut self.steps).into_boxed_slice();
        self.mod_rows.entry(width).or_default().push((origin, steps));
        Some(())
    }

    pub(crate) fn mod_import(&mut self, fact: &WordFact, width: u32) -> Option<()> {
        let origin = self.import(fact, Direction::Gf2ToMod, 0)?;
        self.budget.reserve::<ModRow>(1)?;
        self.mod_rows.entry(width).or_default().push((origin, Box::default()));
        Some(())
    }

    pub(super) fn mod_system(&mut self, group: &ModGroup) -> Option<Arc<ModExtractionEvidence>> {
        let system = group.system();
        let width = system.width();
        if let Some(extraction) = self.modular.get(&width) {
            return Some(extraction.clone());
        }
        let sources = self.mod_rows.remove(&width)?;
        if sources.len() != system.rhs().len() {
            return None;
        }
        self.budget.reserve::<ModExtractionEvidence>(1)?;
        self.budget.reserve::<ModAtom>(group.columns().len())?;
        self.budget.reserve::<BvVal>(self.budget.product(sources.len(), system.columns())?)?;
        let cells = self.budget.product(sources.len(), system.columns() + 1)?;
        self.budget.reserve::<u64>(self.budget.product(cells, (width as usize).div_ceil(64))?)?;
        let columns = group
            .columns()
            .iter()
            .map(|&term| {
                let source_width = self.budget.terms.width(term);
                let resize = match source_width.cmp(&width) {
                    std::cmp::Ordering::Equal => ResizeRule::Exact,
                    std::cmp::Ordering::Less => ResizeRule::ZeroExtend,
                    std::cmp::Ordering::Greater => ResizeRule::LowBits,
                };
                Some(ModAtom { expr: self.budget.id(term)?, source_width, matrix_width: width, resize })
            })
            .collect::<Option<_>>()?;
        let rows = sources
            .into_iter()
            .zip(system.matrix())
            .zip(system.rhs())
            .map(|(((origin, steps), row), rhs)| ModRow {
                origin,
                steps,
                coefficients: row.as_slice().into(),
                rhs: rhs.clone(),
            })
            .collect();
        let extraction = Arc::new(ModExtractionEvidence { round: self.round, width, columns, rows });
        self.modular.insert(width, extraction.clone());
        Some(extraction)
    }

    pub(super) fn mod_contradiction(&mut self, block: &ModBlock) -> Option<ModContradictionEvidence> {
        let (group, witness) = block.groups().values().find_map(|g| match &g.factorization().status {
            ModStatus::Inconsistent { witness } => Some((g, witness)),
            ModStatus::Consistent { .. } => None,
        })?;
        self.budget.reserve::<ModContradictionEvidence>(1)?;
        self.reserve_mod_vector(&witness.lambda)?;
        Some(ModContradictionEvidence {
            query: self.budget.subject.query().clone(),
            extraction: self.mod_system(group)?,
            lambda: witness.lambda.as_slice().into(),
            valuation: witness.valuation,
        })
    }

    pub(super) fn reserve_mod_vector(&self, values: &[BvVal]) -> Option<()> {
        self.budget.reserve::<BvVal>(values.len())?;
        let words = values.first().map_or(0, |v| v.limbs().len());
        self.budget.reserve::<u64>(self.budget.product(values.len(), words)?)
    }
}
