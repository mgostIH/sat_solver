use super::{
    AffineEqualityEvidence, Gf2ContradictionEvidence, MixedExchangeRefutation, ModContradictionEvidence, OriginExpr,
    OriginExprId, ProofLimit, ProofQuery,
};
use sat_types::Cnf;
use std::io;
use std::sync::Arc;

/// Sink-local transaction and derivation handles, never theorem identities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryId(pub u64);

/// Local to its containing proof DAG. The sink's root and the subproofs
/// inside a mixed certificate have distinct namespaces.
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
    pub refutation: &'a Refutation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsupported {
    /// The optimizing builder cannot recover raw source expressions.
    MissingOriginBridge,
    /// No checked translation for this theory in the Boolean proof path.
    NonBoolean,
    /// The original constraints did not yield a complete algebraic proof.
    NoAlgebraicRefutation,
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
    /// Duplicate declaration ID or invalid declaration sort.
    InvalidRawDeclaration(u32),
    /// Malformed operand, sort, declaration reference, arity or immediate.
    InvalidRawNode(u32),
    /// Out of range, or a non-Boolean assertion or assumption.
    InvalidRawRoot(u32),
    /// No checked translation for this operator; never replace it by a solver term.
    UnsupportedRawOperator {
        node: u32,
        kind: crate::Kind,
    },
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

/// Interruption points during proof production, separate from ordinary solving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofPhase {
    Algebraic,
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

/// An independent consumer must check extraction as well as the final
/// combination. Only Boolean refutations have a CNF and a DRAT stream.
#[derive(Debug)]
pub enum Refutation {
    Boolean(BooleanRefutation),
    AffineEquality(AffineEqualityEvidence),
    Gf2(Gf2ContradictionEvidence),
    Modular(ModContradictionEvidence),
    Mixed(MixedExchangeRefutation),
}

impl Refutation {
    pub fn query(&self) -> &ProofQuery {
        match self {
            Self::Boolean(proof) => proof.query(),
            Self::AffineEquality(proof) => &proof.query,
            Self::Gf2(proof) => &proof.query,
            Self::Modular(proof) => &proof.query,
            Self::Mixed(proof) => proof.contradiction.query(),
        }
    }
}

#[derive(Debug)]
pub enum EvidenceResult {
    NotRequested,
    NoProof,
    /// The solver validated the model in `solve` against all solver-term roots.
    ValidatedModel,
    Complete(Refutation),
    Unsupported(Unsupported),
    Failed(ProofError),
}
