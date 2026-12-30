//! Opt-in, transactional evidence for one exact SMT query. Ordinary checks
//! retain no origin maps or proof state. Solver captures describe optimized
//! input only; [`ProofQuery::from_raw`] takes a separate, pre-rewrite DAG.
//! [`EvidenceResult::Complete`] is replayable data, not checker acceptance.

mod boolean_proof;
mod budget;
mod canonical;
mod equality;
mod event;
mod exchange;
mod gf2;
mod modular;
mod online;
mod origin;
mod query;
mod reduction;
mod support;

pub use boolean_proof::{BooleanProof, BooleanProofError, BooleanProofMode, BooleanProofOutcome};
pub use budget::{ProofLimit, ProofProfile, QueryWork};
pub use canonical::{CanonicalCircuitProfile, CanonicalCnf, CircuitError, RootFrame};
pub use equality::{AffineConclusion, AffineEqualityEvidence, AffineProfile, AtomOrigin, BitRoot};
pub use event::{
    BooleanRefutation, DerivationEvent, EvidenceResult, ExpressionEvent, ProofError, ProofInterrupt, ProofNodeId,
    ProofPhase, ProofResult, ProofSink, QueryId, Refutation, Unsupported,
};
pub use exchange::{
    ExchangeDerivation, ExchangeId, LinearContradiction, MixedExchangeRefutation, ProvenExchange, RowOrigin, SystemId,
    WordFact,
};
pub(crate) use exchange::{Links, Trace};
pub use gf2::{Gf2ContradictionEvidence, Gf2ExtractionEvidence, Gf2Row, Gf2Rule};
pub use modular::{ModAtom, ModContradictionEvidence, ModExtractionEvidence, ModRow, ModStep, ResizeRule};
pub use online::{CertifiedLemma, OnlineProof, OnlineProofError, OnlineSearch};
pub use origin::{Declaration, DeclarationId, OriginExpr, OriginExprId, OriginOp};
pub use query::{InputIdentity, ProofOrigin, ProofQuery, RawDeclaration, RawNode, RawOp};
pub use reduction::{
    ArrayRead, IndexPremise, ReadIndex, TheoryLemma, TheoryReductionEvidence, TheoryRule, TheorySymbol, TheoryVariable,
};
pub use sat_proof_elab::{
    DratArtifact, DratFormat, ElaborationError, ElaborationLimit, ElaborationLimits, ElaborationStats, LratArtifact,
    LratProfile, LratStep, OriginalClauseIdentity, RatBlock,
};

use crate::{SolveResult, Solver, Term};
use budget::poll;
use query::{CapturedQuery, EligibleSubject};
use std::sync::Arc;
use support::BooleanSubject;

pub(crate) struct ProofPoll<'a> {
    pub interrupt: Option<&'a ProofInterrupt>,
}

/// The two views come from one check. Neither the verdict nor its evidence
/// can be replaced independently, including after a failed transaction.
#[derive(Debug)]
pub struct CertifiedQueryResult {
    solve: SolveResult,
    evidence: EvidenceResult,
    pub work: QueryWork,
}

impl CertifiedQueryResult {
    pub fn solve(&self) -> &SolveResult {
        &self.solve
    }

    pub fn evidence(&self) -> &EvidenceResult {
        &self.evidence
    }
}

impl Solver {
    /// Capture the current scope and this call's assumptions without solving.
    /// As with `check_sat_assuming`, all terms must belong to this solver.
    pub fn proof_query(
        &self,
        assumptions: &[Term],
        requested_outputs: &[Term],
        profile: ProofProfile,
    ) -> Result<ProofQuery, ProofError> {
        CapturedQuery::capture(self, assumptions, requested_outputs, profile, &mut QueryWork::default())
            .map(CapturedQuery::into_query)
    }

    /// Run the ordinary solver exactly once. Evidence production is separate:
    /// even a capture failure must not discard a logical answer. `None` does
    /// not visit outputs, snapshot the input or construct a second instance.
    pub fn check_sat_with_proof(
        &mut self,
        assumptions: &[Term],
        requested_outputs: &[Term],
        profile: ProofProfile,
        sink: Option<&mut dyn ProofSink>,
    ) -> CertifiedQueryResult {
        let mut work = QueryWork::default();
        let pending = sink.map(|sink| {
            let query = CapturedQuery::capture(self, assumptions, requested_outputs, profile, &mut work);
            (sink, query)
        });
        let solve = self.check_sat_assuming_mode(assumptions, pending.is_some());
        work.record_solve(self);
        let evidence = match pending {
            None => EvidenceResult::NotRequested,
            Some((sink, query)) => query
                .and_then(|query| self.record(query, assumptions, &solve, sink, &mut work))
                .unwrap_or_else(EvidenceResult::Failed),
        };
        CertifiedQueryResult { solve, evidence, work }
    }

    fn record(
        &self,
        captured: CapturedQuery,
        assumptions: &[Term],
        solve: &SolveResult,
        sink: &mut dyn ProofSink,
        work: &mut QueryWork,
    ) -> Result<EvidenceResult, ProofError> {
        let flag = self.proof_context().1;
        let stop = flag.map(Arc::as_ref);
        poll(stop)?;
        let query = captured.query();
        let id = sink.begin_query(query)?;
        let mut stage = || {
            for (i, expression) in query.expressions().iter().enumerate() {
                poll(stop)?;
                let event = ExpressionEvent { query: id, id: OriginExprId(i as u32), expression };
                if sink.expression(event)? != event.id {
                    return Err(ProofError::WrongExpressionId);
                }
            }
            poll(stop)?;
            let result = match solve {
                SolveResult::Unknown(_) => Staged::NoProof,
                SolveResult::Sat(_) => Staged::ValidatedModel,
                SolveResult::Unsat(_) => match captured.eligible() {
                    Err(reason) => Staged::Unsupported(reason),
                    Ok(subject) => {
                        let interrupt = sink.interrupt();
                        let proof = match BooleanSubject::new(subject) {
                            Ok(boolean) => Some(Refutation::Boolean(support::refute(boolean, flag, interrupt, work)?)),
                            Err(_) => self.algebraic(subject, assumptions, interrupt.as_ref(), work)?,
                        };
                        match proof {
                            None => Staged::Unsupported(Unsupported::NoAlgebraicRefutation),
                            Some(proof) => {
                                poll(stop)?;
                                let node = sink.derive(DerivationEvent { query: id, refutation: &proof })?;
                                Staged::Refutation { proof, node }
                            }
                        }
                    }
                },
            };
            // A callback can request cancellation, including the very last one.
            poll(stop)?;
            Ok(result)
        };
        match stage() {
            Ok(result) => {
                sink.finish_query(result.record(id))?;
                Ok(result.evidence())
            }
            Err(primary) => match sink.finish_query(ProofResult::Aborted(id)) {
                Ok(()) => Err(primary),
                Err(cleanup) => Err(ProofError::AbortFailed { primary: Box::new(primary), cleanup: Box::new(cleanup) }),
            },
        }
    }

    /// Replay from the captured constraints, never rewritten `PreparedQuery` roots,
    /// family bases or output-only nodes. This pass cannot supply a SAT answer.
    fn algebraic(
        &self,
        subject: EligibleSubject<'_>,
        assumptions: &[Term],
        interrupt: Option<&ProofInterrupt>,
        work: &mut QueryWork,
    ) -> Result<Option<Refutation>, ProofError> {
        let mut attempt = budget::Algebraic::new(self, subject, interrupt, work);
        let Some(roots) = attempt.roots(self.assertions(), assumptions) else { return attempt.finish(None) };
        let proof = match equality::refute(&mut attempt, &roots, self.config().gf2_packed) {
            Some(proof) => Some(Refutation::AffineEquality(proof)),
            None if attempt.stopped() => None,
            None => self.config().linear.and_then(|options| exchange::refute(&attempt, &roots, options)),
        };
        attempt.finish(proof)
    }
}

/// The recorder acknowledges the very artifact that will be returned. Until
/// finish succeeds neither half of a refutation is externally committed.
enum Staged {
    NoProof,
    ValidatedModel,
    Unsupported(Unsupported),
    Refutation { proof: Refutation, node: ProofNodeId },
}

impl Staged {
    fn record(&self, query: QueryId) -> ProofResult {
        match self {
            Self::NoProof => ProofResult::NoProof(query),
            Self::ValidatedModel => ProofResult::ValidatedModel(query),
            Self::Unsupported(reason) => ProofResult::Unsupported { query, reason: *reason },
            Self::Refutation { node, .. } => ProofResult::Refutation { query, node: *node },
        }
    }

    fn evidence(self) -> EvidenceResult {
        match self {
            Self::NoProof => EvidenceResult::NoProof,
            Self::ValidatedModel => EvidenceResult::ValidatedModel,
            Self::Unsupported(reason) => EvidenceResult::Unsupported(reason),
            Self::Refutation { proof, .. } => EvidenceResult::Complete(proof),
        }
    }
}
