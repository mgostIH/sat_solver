use super::{OriginExpr, OriginExprId, ProofLimit, ProofQuery};
use crate::SolveResult;
use sat_types::Cnf;
use std::io;
use std::sync::Arc;

/// Sink-local transaction and derivation handles, never theorem identities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProofNodeId(pub u64);

#[derive(Clone, Copy, Debug)]
pub struct ExpressionEvent<'a> {
    pub query: QueryId,
    pub id: OriginExprId,
    pub expression: &'a OriginExpr,
}

/// Tentative data. Only a successful `finish_query` commits this transaction.
#[derive(Clone, Copy, Debug)]
pub struct DerivationEvent<'a> {
    pub query: QueryId,
    pub cnf: &'a Cnf,
    pub drat: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsupported {
    /// The optimizing builder cannot recover raw source expressions.
    MissingOriginBridge,
    /// No checked translation for this theory in the Boolean proof path.
    NonBoolean,
}

/// Final record of a transaction. No variant asserts independent acceptance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofResult {
    Refutation { query: QueryId, node: ProofNodeId },
    Unsupported { query: QueryId, reason: Unsupported },
    ValidatedModel(QueryId),
    NoProof(QueryId),
    Aborted(QueryId),
}

#[derive(Debug)]
pub enum ProofError {
    BudgetExceeded(ProofLimit),
    Cancelled,
    Writer(io::Error),
    /// A sink acknowledged a different origin than the one in the snapshot.
    WrongExpressionId,
    /// The fresh Boolean instance contradicted the fast solver's verdict.
    InconsistentVerdict,
    /// Keep the cause of the abort even if the recorder cannot roll it back.
    AbortFailed {
        primary: Box<ProofError>,
        cleanup: Box<ProofError>,
    },
}

impl From<io::Error> for ProofError {
    fn from(error: io::Error) -> Self {
        Self::Writer(error)
    }
}

/// Interruption points in the independent, one-shot CDCL run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofPhase {
    Loading,
    Solving,
}

pub type ProofInterrupt = Arc<dyn Fn(ProofPhase) -> bool + Send + Sync>;

/// Transactional evidence recorder, not a checker. Stage records under a fresh
/// ID. A successful begin gets exactly one finish. Publish atomically only on
/// successful non-aborted finish; discard on abort or a failed begin/finish.
/// In particular a truncated stream without a commit is *not* a refutation.
/// `expression` acknowledges the supplied query-local ID, in topological order.
pub trait ProofSink {
    fn begin_query(&mut self, query: &ProofQuery) -> Result<QueryId, ProofError>;
    fn expression(&mut self, event: ExpressionEvent<'_>) -> Result<OriginExprId, ProofError>;
    fn derive(&mut self, event: DerivationEvent<'_>) -> Result<ProofNodeId, ProofError>;
    fn finish_query(&mut self, result: ProofResult) -> Result<(), ProofError>;

    /// Optional proof-only cancellation (e.g. a recorder that lost its
    /// consumer). A `true` poll aborts the transaction, not the SMT check.
    fn interrupt(&self) -> Option<ProofInterrupt> {
        None
    }
}

/// Complete, independently replayable **proposal**, not a checked theorem.
/// Check the exact input and its Boolean encoding as well as the DRAT bytes.
#[derive(Debug)]
pub struct BooleanRefutation {
    pub(super) query: ProofQuery,
    pub(super) cnf: Cnf,
    pub(super) drat: Vec<u8>,
}

impl BooleanRefutation {
    pub fn query(&self) -> &ProofQuery {
        &self.query
    }

    pub fn cnf(&self) -> &Cnf {
        &self.cnf
    }

    /// Text DRAT over exactly [`Self::cnf`].
    pub fn drat(&self) -> &[u8] {
        &self.drat
    }
}

#[derive(Debug)]
pub enum EvidenceResult {
    NotRequested,
    NoProof,
    /// The solver validated the model in `solve` against all solver-term roots.
    ValidatedModel,
    Complete(BooleanRefutation),
    Unsupported(Unsupported),
    Failed(ProofError),
}

/// A trusted `solve` verdict alone never confers independent proof authority.
#[derive(Debug)]
pub struct CertifiedQueryResult {
    pub solve: SolveResult,
    pub evidence: EvidenceResult,
    pub work: super::QueryWork,
}
