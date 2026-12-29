use crate::budget::Budget;
use crate::database::ClauseDb;
use crate::{ClauseId, ElaborationError, Result};
use sat_types::{Lit, Var};
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct Propagation {
    values: HashMap<Var, bool>,
    trail: Vec<Lit>,
}

enum Reason {
    Skip,
    Unit,
    Conflict,
}

impl Propagation {
    fn set(&mut self, lit: Lit) {
        self.values.insert(lit.var(), lit.is_positive());
        self.trail.push(lit);
    }

    /// Contradictory assumptions mean the proposed clause is tautological.
    fn assume_negation(&mut self, clause: &[Lit], budget: &mut Budget) -> Result<bool> {
        for lit in self.trail.drain(..) {
            self.values.remove(&lit.var());
        }
        budget.visit(clause.len())?;
        for &lit in clause {
            match self.values.get(&lit.var()) {
                Some(&value) if value == lit.is_positive() => return Ok(true),
                Some(_) => {}
                None => self.set(!lit),
            }
        }
        Ok(false)
    }

    fn propagate(&mut self, clause: &[Lit], budget: &mut Budget) -> Result<Reason> {
        budget.reason()?;
        let mut unit = None;
        for &lit in clause {
            budget.visit(1)?;
            match self.values.get(&lit.var()) {
                Some(&value) if value == lit.is_positive() => return Ok(Reason::Skip),
                Some(_) => {}
                None if unit.is_some() => return Ok(Reason::Skip),
                None => unit = Some(lit),
            }
        }
        if let Some(lit) = unit {
            self.set(lit);
            Ok(Reason::Unit)
        } else {
            Ok(Reason::Conflict)
        }
    }

    /// Only clauses that have just lost a literal can become unit, other
    /// than the database's explicit units and empty clauses.
    pub fn search(&mut self, db: &ClauseDb, clause: &[Lit], budget: &mut Budget) -> Result<Option<Vec<ClauseId>>> {
        let mut hints = Vec::new();
        if self.assume_negation(clause, budget)? {
            return Ok(Some(hints));
        }
        let mut head = 0;
        let mut candidates = db.occurrences.roots.iter().copied();
        loop {
            for id in &mut candidates {
                match self.propagate(db.get(id)?, budget)? {
                    Reason::Skip => continue,
                    Reason::Unit => hints.push(id),
                    Reason::Conflict => {
                        hints.push(id);
                        return Ok(Some(hints));
                    }
                }
            }
            let Some(&next) = self.trail.get(head) else { return Ok(None) };
            head += 1;
            candidates = db.occurrences.ids(!next).iter().copied();
        }
    }

    /// Producer-side consistency check only: never search for missing hints.
    pub fn replay(&mut self, db: &ClauseDb, clause: &[Lit], hints: &[ClauseId], budget: &mut Budget) -> Result<()> {
        let mut conflict = self.assume_negation(clause, budget)?;
        for &id in hints {
            if conflict {
                return Err(ElaborationError::InvalidHints);
            }
            match self.propagate(db.get(id)?, budget)? {
                Reason::Skip => return Err(ElaborationError::InvalidHints),
                Reason::Unit => {}
                Reason::Conflict => conflict = true,
            }
        }
        conflict.then_some(()).ok_or(ElaborationError::InvalidHints)
    }
}

/// Ordinary resolvent (all copies of each resolved literal removed). Negating
/// it also handles tautologies: a complementary pair needs no reason IDs.
pub(crate) fn resolve(out: &mut Vec<Lit>, clause: &[Lit], opposite: &[Lit], budget: &mut Budget) -> Result<()> {
    let &pivot = clause.first().ok_or(ElaborationError::InvalidRat)?;
    out.clear();
    for (side, skip) in [(clause, pivot), (opposite, !pivot)] {
        budget.visit(side.len())?;
        for &lit in side {
            if lit != skip {
                budget.resolvent(out.len() + 1)?;
                out.push(lit);
            }
        }
    }
    Ok(())
}
