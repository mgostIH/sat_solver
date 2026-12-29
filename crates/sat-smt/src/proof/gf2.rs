//! Portable GF(2) systems. A row's ordinal is its position in `rows`, not
//! its pivot number. A Boolean source names the full literal (including NOT).

use super::{AffineProfile, AtomOrigin, ProofQuery, RowOrigin, Trace};
use crate::gf2_linear::{Gf2Block, Gf2Status, Gf2Vector};
use crate::linear_bridge::{Direction, WordFact};
use crate::{Kind, Term};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gf2Rule {
    PositiveWordEquality,
    Boolean { positive: bool },
    LowPrefix,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gf2Row {
    pub origin: RowOrigin,
    pub rule: Gf2Rule,
    pub coefficients: Gf2Vector,
    pub rhs: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gf2ExtractionEvidence {
    pub round: usize,
    pub normalization_profile: AffineProfile,
    pub columns: Box<[AtomOrigin]>,
    pub rows: Box<[Gf2Row]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gf2ContradictionEvidence {
    pub query: ProofQuery,
    pub extraction: Arc<Gf2ExtractionEvidence>,
    pub lambda: Gf2Vector,
}

impl Trace<'_> {
    pub(crate) fn gf2_input(&mut self, term: Term, bit: u32) -> Option<()> {
        let origin = RowOrigin::Input { expr: self.budget.id(term)?, bit };
        let rule = match self.budget.terms.kind(term) {
            Kind::Eq => Gf2Rule::PositiveWordEquality,
            Kind::Not => Gf2Rule::Boolean { positive: false },
            _ => Gf2Rule::Boolean { positive: true },
        };
        self.budget.reserve::<Gf2Row>(1)?;
        self.gf2_rows.push((origin, rule));
        Some(())
    }

    pub(crate) fn gf2_import(&mut self, fact: &WordFact, bit: u32) -> Option<()> {
        let origin = self.import(fact, Direction::ModToGf2, bit)?;
        self.budget.reserve::<Gf2Row>(1)?;
        self.gf2_rows.push((origin, Gf2Rule::LowPrefix));
        Some(())
    }

    pub(super) fn gf2_system(&mut self, block: &Gf2Block) -> Option<Arc<Gf2ExtractionEvidence>> {
        if let Some(system) = &self.gf2 {
            return Some(system.clone());
        }
        let matrix = block.system().matrix();
        if matrix.len() != self.gf2_rows.len() {
            return None;
        }
        self.budget.reserve::<Gf2ExtractionEvidence>(1)?;
        self.budget.reserve::<AtomOrigin>(block.columns().len())?;
        self.budget.reserve::<u64>(self.budget.product(matrix.len(), block.columns().len().div_ceil(64))?)?;
        let columns = block.columns().iter().map(|&a| AtomOrigin::capture(self.budget, a)).collect::<Option<_>>()?;
        let rows = self
            .gf2_rows
            .drain(..)
            .zip(matrix)
            .zip(block.system().rhs())
            .map(|(((origin, rule), coefficients), &rhs)| Gf2Row {
                origin,
                rule,
                coefficients: coefficients.clone(),
                rhs,
            })
            .collect();
        let extraction = Arc::new(Gf2ExtractionEvidence {
            round: self.round,
            normalization_profile: AffineProfile::BitwiseV1,
            columns,
            rows,
        });
        self.gf2 = Some(extraction.clone());
        Some(extraction)
    }

    pub(super) fn gf2_contradiction(&mut self, block: &Gf2Block) -> Option<Gf2ContradictionEvidence> {
        let Gf2Status::Inconsistent { lambda } = &block.factorization().status else { return None };
        self.budget.reserve::<Gf2ContradictionEvidence>(1)?;
        self.budget.reserve::<u64>(lambda.words().len())?;
        Some(Gf2ContradictionEvidence {
            query: self.budget.subject.query().clone(),
            extraction: self.gf2_system(block)?,
            lambda: lambda.clone(),
        })
    }
}
