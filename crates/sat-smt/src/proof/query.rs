use super::budget::poll;
use super::origin::Origins;
use super::{Declaration, OriginExpr, OriginExprId, ProofError, ProofProfile, QueryWork};
use crate::term::Fx;
use crate::{Solver, Term};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// `Terms` has already rewritten the caller's expressions. Nothing in this
/// interface can promote the surviving DAG to the missing pre-rewrite input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProofOrigin {
    OptimizedTerms,
}

#[derive(Debug, PartialEq, Eq, Hash)]
struct Input {
    origin: ProofOrigin,
    declarations: Box<[Declaration]>,
    expressions: Box<[OriginExpr]>,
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
    pub(super) constraint_nodes: usize,
}

impl ProofQuery {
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
        let assumptions = origins.roots(assumptions, true)?;
        let constraint_nodes = origins.expressions.len();
        let requested_outputs = origins.roots(outputs, false)?;
        origins.number_declarations()?;
        let input = Input {
            origin: ProofOrigin::OptimizedTerms,
            declarations: origins.declarations.into_boxed_slice(),
            expressions: origins.expressions.into_boxed_slice(),
            scope_starts: scopes.into(),
            assertions,
            assumptions,
            requested_outputs,
        };
        let mut hash = Fx::default();
        input.hash(&mut hash);
        poll(stop)?;
        let identity = Arc::new(InputIdentity { fingerprint: hash.finish(), input });
        Ok(Self { identity, profile, constraint_nodes })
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
