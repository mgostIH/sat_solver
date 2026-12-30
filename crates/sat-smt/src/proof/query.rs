use super::budget::poll;
use super::origin::Origins;
use super::{Declaration, OriginExpr, OriginExprId, ProofError, ProofProfile, QueryWork, Unsupported};
use crate::term::{Fx, FxMap};
use crate::{Solver, Term, Terms};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

mod raw;
pub use raw::{RawDeclaration, RawNode, RawOp};

/// The constructor fixes provenance; there is no promotion of a live capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProofOrigin {
    OptimizedTerms,
    /// External pre-rewrite syntax validated by [`ProofQuery::from_raw`].
    RawTerms,
}

#[derive(Debug, PartialEq, Eq, Hash)]
struct Input {
    origin: ProofOrigin,
    declarations: Box<[Declaration]>,
    expressions: Box<[OriginExpr]>,
    /// Input positions of reachable raw nodes in constraint/output DFS order.
    /// Keep even syntactically identical occurrences distinguishable.
    raw_node_ids: Box<[u32]>,
    scope_starts: Box<[usize]>,
    assertions: Box<[OriginExprId]>,
    assumptions: Box<[OriginExprId]>,
    requested_outputs: Box<[OriginExprId]>,
}

/// Equality compares the complete, typed, ordered input even on a hash hit.
/// The fingerprint is a deterministic table accelerator, not a wire format or
/// a collision-resistant certificate identifier.
#[derive(Debug, PartialEq, Eq)]
pub struct InputIdentity {
    fingerprint: u64,
    input: Input,
}

impl Hash for InputIdentity {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.fingerprint);
    }
}

impl InputIdentity {
    pub fn fingerprint(&self) -> u64 {
        self.fingerprint
    }
}

/// Immutable snapshot of the active solver query. No arena-local `Term` is
/// retained. Cloning shares the bounded immutable payload with a recorder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofQuery {
    identity: Arc<InputIdentity>,
    profile: ProofProfile,
    /// The DAG is visited in assertion, assumption, then output order. Only
    /// this prefix participates in solving; outputs are not constraints.
    constraint_nodes: usize,
}

/// Live handles belong to this proof attempt, never to the recorded identity.
pub(super) struct CapturedQuery {
    query: ProofQuery,
    arena_id: u64,
    origins: FxMap<Term, OriginExprId>,
}

/// Only this module can attest to the producer-independent origin policy.
#[derive(Clone, Copy)]
pub(super) struct EligibleSubject<'a>(&'a CapturedQuery);

impl EligibleSubject<'_> {
    pub(super) fn query(&self) -> &ProofQuery {
        self.0.query()
    }

    pub(super) fn id(&self, terms: &Terms, term: Term) -> Option<OriginExprId> {
        self.0.constraint_id(terms, term)
    }
}

impl CapturedQuery {
    pub(super) fn capture(
        solver: &Solver,
        assumptions: &[Term],
        outputs: &[Term],
        profile: ProofProfile,
        work: &mut QueryWork,
    ) -> Result<Self, ProofError> {
        let (scopes, flag) = solver.proof_context();
        let stop = flag.map(Arc::as_ref);
        poll(stop)?;
        work.reserve_origin::<usize>(scopes.len(), profile)?;
        let mut origins = Origins::new(solver.terms(), profile, stop, work);
        let assertions = origins.roots(solver.assertions(), true)?;
        let assumption_ids = origins.roots(assumptions, true)?;
        let constraint_nodes = origins.expressions.len();
        let requested_outputs = origins.roots(outputs, false)?;
        let input = Input {
            origin: ProofOrigin::OptimizedTerms,
            declarations: origins.declarations.into_boxed_slice(),
            expressions: origins.expressions.into_boxed_slice(),
            raw_node_ids: Box::default(),
            scope_starts: scopes.into(),
            assertions,
            assumptions: assumption_ids,
            requested_outputs,
        };
        let query = ProofQuery::new(input, profile, constraint_nodes);
        poll(stop)?;
        let captured = Self { query, arena_id: solver.arena_id(), origins: origins.seen };
        debug_assert!(
            solver
                .assertions()
                .iter()
                .chain(assumptions)
                .copied()
                .map(|t| captured.constraint_id(solver, t))
                .eq(captured.query.assertions().iter().chain(captured.query.assumptions()).copied().map(Some))
        );
        Ok(captured)
    }

    pub(super) fn query(&self) -> &ProofQuery {
        &self.query
    }

    pub(super) fn into_query(self) -> ProofQuery {
        self.query
    }

    /// Only nodes reachable from constraints in the captured arena have a
    /// source ID usable by a producer. Output-only and newly built nodes do not.
    pub(super) fn constraint_id(&self, terms: &Terms, term: Term) -> Option<OriginExprId> {
        if terms.arena_id() != self.arena_id {
            return None;
        }
        self.origins.get(&term).copied().filter(|id| id.index() < self.query.constraint_nodes)
    }

    pub(super) fn eligible(&self) -> Result<EligibleSubject<'_>, Unsupported> {
        self.query.check_origin()?;
        Ok(EligibleSubject(self))
    }
}

impl ProofQuery {
    fn new(input: Input, profile: ProofProfile, constraint_nodes: usize) -> Self {
        let mut hash = Fx::default();
        input.hash(&mut hash);
        let identity = Arc::new(InputIdentity { fingerprint: hash.finish(), input });
        Self { identity, profile, constraint_nodes }
    }

    pub(super) fn check_origin(&self) -> Result<(), Unsupported> {
        if self.profile.require_original && self.origin() != ProofOrigin::RawTerms {
            return Err(Unsupported::MissingOriginBridge);
        }
        Ok(())
    }

    /// Deterministic accelerator for the complete query, including provenance,
    /// ordered input and production profile. Compare the full query on a hit.
    pub fn fingerprint(&self) -> u64 {
        let mut hash = Fx::default();
        self.identity.hash(&mut hash);
        self.profile.hash(&mut hash);
        hash.finish()
    }

    /// Original zero-based node position, absent on optimized solver captures.
    pub fn raw_node_id(&self, id: OriginExprId) -> Option<u32> {
        self.identity.input.raw_node_ids.get(id.index()).copied()
    }

    pub fn identity(&self) -> &InputIdentity {
        &self.identity
    }

    pub fn profile(&self) -> ProofProfile {
        self.profile
    }

    pub fn origin(&self) -> ProofOrigin {
        self.identity.input.origin
    }

    pub fn declarations(&self) -> &[Declaration] {
        &self.identity.input.declarations
    }

    pub fn expressions(&self) -> &[OriginExpr] {
        &self.identity.input.expressions
    }

    pub(super) fn constraint_expressions(&self) -> &[OriginExpr] {
        &self.expressions()[..self.constraint_nodes]
    }

    /// Assertion offsets at each still-active push (outermost first).
    pub fn scope_starts(&self) -> &[usize] {
        &self.identity.input.scope_starts
    }

    pub fn assertions(&self) -> &[OriginExprId] {
        &self.identity.input.assertions
    }

    pub fn assumptions(&self) -> &[OriginExprId] {
        &self.identity.input.assumptions
    }

    pub fn requested_outputs(&self) -> &[OriginExprId] {
        &self.identity.input.requested_outputs
    }
}
