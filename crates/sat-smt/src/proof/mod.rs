//! Opt-in, transactional evidence for one exact SMT query. Ordinary checks
//! retain no origin maps or proof state. [`ProofQuery`] describes the solver's
//! optimized input **only**; a raw-source theorem needs a separate bridge.
//! [`EvidenceResult::Complete`] is replayable data, not checker acceptance.

mod budget;
mod event;
mod origin;
mod query;
mod support;

pub use budget::{ProofLimit, ProofProfile, QueryWork};
pub use event::{
    BooleanRefutation, CertifiedQueryResult, DerivationEvent, EvidenceResult, ExpressionEvent, ProofError,
    ProofInterrupt, ProofNodeId, ProofPhase, ProofResult, ProofSink, QueryId, Unsupported,
};
pub use origin::{Declaration, DeclarationId, OriginExpr, OriginExprId, OriginOp};
pub use query::{InputIdentity, ProofOrigin, ProofQuery};

use crate::{SolveResult, Solver, Term};
use budget::poll;
use query::CapturedQuery;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use support::BooleanSubject;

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
        let solve = self.check_sat_assuming(assumptions);
        work.record_solve(self);
        let evidence = match pending {
            None => EvidenceResult::NotRequested,
            Some((sink, query)) => query
                .and_then(|query| record(query, &solve, sink, self.proof_context().1, &mut work))
                .unwrap_or_else(EvidenceResult::Failed),
        };
        CertifiedQueryResult { solve, evidence, work }
    }
}

fn record(
    captured: CapturedQuery,
    solve: &SolveResult,
    sink: &mut dyn ProofSink,
    flag: Option<&Arc<AtomicBool>>,
    work: &mut QueryWork,
) -> Result<EvidenceResult, ProofError> {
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
            SolveResult::Unknown(_) => (ProofResult::NoProof(id), EvidenceResult::NoProof),
            SolveResult::Sat(_) => (ProofResult::ValidatedModel(id), EvidenceResult::ValidatedModel),
            SolveResult::Unsat(_) => match captured.eligible().and_then(BooleanSubject::new) {
                Err(reason) => (ProofResult::Unsupported { query: id, reason }, EvidenceResult::Unsupported(reason)),
                Ok(subject) => {
                    let proof = support::refute(subject, flag, sink.interrupt(), work)?;
                    poll(stop)?;
                    let node = sink.derive(DerivationEvent { query: id, cnf: proof.cnf(), drat: proof.drat() })?;
                    (ProofResult::Refutation { query: id, node }, EvidenceResult::Complete(proof))
                }
            },
        };
        // A callback can request cancellation, including the very last one.
        poll(stop)?;
        Ok(result)
    };
    match stage() {
        Ok((result, evidence)) => {
            sink.finish_query(result)?;
            Ok(evidence)
        }
        Err(primary) => match sink.finish_query(ProofResult::Aborted(id)) {
            Ok(()) => Err(primary),
            Err(cleanup) => Err(ProofError::AbortFailed { primary: Box::new(primary), cleanup: Box::new(cleanup) }),
        },
    }
}
