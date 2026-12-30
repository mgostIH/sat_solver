//! Untrusted, bounded DRAT elaboration. Success is a proposed refutation,
//! not a theorem: an independent consumer must bind the original formula and
//! check each step. No DRAT-only fallback is provided.

#![forbid(unsafe_code)]

mod budget;
mod database;
mod drat;
mod identity;
mod lrat;
mod occurrence;
mod propagation;

pub use budget::{DEFAULT_PROOF_BYTES, ElaborationLimit, ElaborationLimits, ElaborationStats};
pub use drat::{DratArtifact, DratFormat};
pub use identity::OriginalClauseIdentity;
pub use lrat::{ClauseId, LratArtifact, LratProfile, LratStep, RatBlock};

use budget::Budget;
use database::ClauseDb;
use propagation::{Propagation, resolve};
use sat_types::Cnf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElaborationError {
    Budget(ElaborationLimit),
    IdentityEncoding,
    OriginalMismatch,
    InvalidDrat,
    InvalidLiteral,
    InvalidWire,
    UnknownDeletion,
    InactiveClause(ClauseId),
    InvalidClauseId,
    InvalidHints,
    RatForbidden,
    InvalidRat,
    MissingEmptyClause,
    AfterEmptyClause,
}

type Result<T, E = ElaborationError> = std::result::Result<T, E>;

/// IDs start at 1 in original clause order. A successful addition consumes
/// the next ID. DRAT deletion selects the most recently inserted active copy
/// of the same literal set, ignoring order and repeated literals. Unknown
/// deletions, incomplete streams, and trailing steps are errors.
pub fn elaborate(
    cnf: &Cnf,
    proof: &DratArtifact,
    limits: ElaborationLimits,
) -> Result<(LratArtifact, ElaborationStats)> {
    let mut budget = Budget::new(limits, proof.bytes.len())?;
    budget.output(lrat::HEADER)?;
    // Hint search needs occurrences even for RUP-only proofs; hint replay does not.
    let mut db = ClauseDb::load(cnf, &mut budget, true)?;
    let mut reader = drat::Reader::new(&proof.bytes, proof.format);
    let mut propagation = Propagation::default();
    let mut resolvent = Vec::new();
    let mut steps = Vec::new();
    let mut complete = false;
    while let Some((delete, clause)) = reader.next(&mut budget)? {
        if complete {
            return Err(ElaborationError::AfterEmptyClause);
        }
        if delete {
            budget.output(9)?;
            let id = db.delete_content(&clause, &mut budget)?;
            steps.push(LratStep::Delete { id });
            continue;
        }
        budget.addition(clause.len())?;
        let step = if let Some(hints) = propagation.search(&db, &clause, &mut budget)? {
            budget.hints(hints.len())?;
            complete = clause.is_empty();
            let id = db.insert(&clause, &mut budget)?;
            LratStep::Rup { id, clause, hints }
        } else {
            let &pivot = clause.first().ok_or(ElaborationError::InvalidHints)?;
            limits.profile.require_rat()?;
            let mut blocks = Vec::new();
            for &opposite in db.occurrences.ids(!pivot) {
                budget.block()?;
                resolve(&mut resolvent, &clause, db.get(opposite)?, &mut budget)?;
                let hints = propagation.search(&db, &resolvent, &mut budget)?.ok_or(ElaborationError::InvalidRat)?;
                budget.hints(hints.len())?;
                blocks.push(RatBlock { opposite, hints });
            }
            let id = db.insert(&clause, &mut budget)?;
            LratStep::Rat { id, clause, blocks }
        };
        steps.push(step);
    }
    if !complete {
        return Err(ElaborationError::MissingEmptyClause);
    }
    budget.visit(cnf.num_lits())?;
    let original = OriginalClauseIdentity::for_cnf(cnf)?;
    Ok((LratArtifact { original, steps }, budget.stats))
}
