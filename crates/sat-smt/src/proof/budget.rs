use super::query::EligibleSubject;
use super::{OriginExprId, ProofError, ProofInterrupt, Refutation};
use crate::linear_bridge::Meter;
use crate::{Solver, Term, Terms};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

/// Proof-production policy. Bound by [`super::ProofQuery::fingerprint`], not
/// by the policy-independent mathematical [`super::InputIdentity`].
/// Byte limits count retained payload, not allocator overhead, the sink's own
/// copies, or the solvers' working memory. Charges precede allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProofProfile {
    /// A caller requiring a pre-rewrite theorem must not accept a proof about
    /// the optimizing term store alone.
    pub require_original: bool,
    pub max_origin_nodes: usize,
    pub max_origin_bytes: usize,
    /// Unindexed snapshots charge each variable/function slot visited, up
    /// to and including the last referenced slot of each kind, at most once.
    /// [`crate::Terms::set_proof_origin_index`] avoids these scans.
    pub max_declaration_scans: usize,
    /// CNF literals, clause ends and DRAT, or staged algebraic payload
    /// (including rows and combinations, counting shared snapshots once).
    pub max_evidence_bytes: usize,
    /// Strict publication cap, independent of SMT ticks. Loading reserves work up front;
    /// solve can overshoot between polls during subsumption, propagation or conflict handling.
    pub max_proof_ticks: u64,
}

impl Default for ProofProfile {
    fn default() -> Self {
        Self {
            require_original: false,
            max_origin_nodes: 1 << 20,
            max_origin_bytes: sat_proof_elab::DEFAULT_PROOF_BYTES,
            max_declaration_scans: 1 << 16,
            max_evidence_bytes: sat_proof_elab::DEFAULT_PROOF_BYTES,
            max_proof_ticks: 1 << 27,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofLimit {
    OriginNodes,
    OriginBytes,
    DeclarationScans,
    EvidenceBytes,
    ProofTicks,
}

/// Deltas for one check, including unsuccessful proof attempts. Unlike
/// [`crate::CheckTelemetry`] and [`crate::Stats`], these linear counters are disjoint:
/// `linear_work + gf2_packed_work` is the old inclusive `linear_work`. Sparse
/// system, modular and bridge work stay in `linear_work`. Proof-only CDCL
/// and algebraic replay never contribute to normal ticks or telemetry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueryWork {
    pub linear_work: u64,
    pub gf2_packed_work: u64,
    pub fresh_gates: u64,
    pub cdcl_ticks: u64,
    pub proof_cdcl_ticks: u64,
    pub proof_cdcl_decisions: u64,
    /// Includes unsuccessful extraction, packed comparisons and proof capture.
    pub proof_algebraic_ticks: u64,
    pub declaration_scans: usize,
    pub origin_nodes: usize,
    pub origin_bytes: usize,
    pub evidence_bytes: usize,
}

impl QueryWork {
    pub(super) fn record_solve(&mut self, solver: &Solver) {
        (self.linear_work, self.gf2_packed_work) = solver.disjoint_linear_work();
        let last = solver.last_check_telemetry();
        self.fresh_gates = last.fresh_gates;
        self.cdcl_ticks = last.cdcl_ticks;
    }

    pub(super) fn scan_declaration(
        &mut self,
        profile: ProofProfile,
        stop: Option<&AtomicBool>,
    ) -> Result<(), ProofError> {
        poll(stop)?;
        if self.declaration_scans >= profile.max_declaration_scans {
            return Err(ProofError::BudgetExceeded(ProofLimit::DeclarationScans));
        }
        self.declaration_scans += 1;
        Ok(())
    }

    pub(super) fn reserve_origin<T>(&mut self, count: usize, profile: ProofProfile) -> Result<(), ProofError> {
        if count > (profile.max_origin_bytes - self.origin_bytes) / size_of::<T>() {
            return Err(ProofError::BudgetExceeded(ProofLimit::OriginBytes));
        }
        self.origin_bytes += count * size_of::<T>();
        Ok(())
    }
}

/// Proof-only allowance. `record_solve` already drained the ordinary
/// CheckWork counters; no replay charge can affect those or a later probe.
pub(super) struct Algebraic<'a> {
    pub terms: &'a Terms,
    pub subject: EligibleSubject<'a>,
    pub meter: Meter<'a>,
    work: &'a mut QueryWork,
    bytes: Cell<usize>,
    over_bytes: Cell<bool>,
}

impl<'a> Algebraic<'a> {
    pub fn new(
        solver: &'a Solver,
        subject: EligibleSubject<'a>,
        interrupt: Option<&'a ProofInterrupt>,
        work: &'a mut QueryWork,
    ) -> Self {
        let meter = Meter {
            limit: Some(subject.query().profile().max_proof_ticks),
            stop: solver.proof_context().1.map(AsRef::as_ref),
            proof: Some(super::ProofPoll { interrupt }),
            ..Meter::default()
        };
        Self { terms: solver.terms(), subject, meter, work, bytes: Cell::new(0), over_bytes: Cell::new(false) }
    }

    pub fn roots(&self, assertions: &[Term], assumptions: &[Term]) -> Option<Vec<Term>> {
        let query = self.subject.query();
        let n = assertions.len().checked_add(assumptions.len())?;
        self.meter.charge(n).then_some(())?;
        let mut roots = Vec::with_capacity(n);
        let ids = query.assertions().iter().chain(query.assumptions());
        for (&term, &id) in assertions.iter().chain(assumptions).zip(ids) {
            if self.id(term)? != id {
                return None;
            }
            roots.push(term);
        }
        (roots.len() == n).then_some(roots)
    }

    pub fn id(&self, term: Term) -> Option<OriginExprId> {
        self.subject.id(self.terms, term)
    }

    pub fn with_local_ticks<T>(&mut self, allowance: u64, run: impl FnOnce(&Self) -> T) -> T {
        let global = self.meter.limit;
        let local = self.meter.spent.get().saturating_add(allowance);
        self.meter.limit = Some(global.map_or(local, |limit| limit.min(local)));
        let result = run(self);
        self.meter.limit = global;
        // A failed local reservation consumes the allowance, not the next pass.
        if self.meter.exhausted.get()
            && !self.over_bytes.get()
            && !self.meter.cancelled.get()
            && global.is_none_or(|limit| self.meter.spent.get() < limit)
        {
            self.meter.exhausted.set(false);
        }
        result
    }

    pub fn product(&self, rows: usize, columns: usize) -> Option<usize> {
        let count = rows.checked_mul(columns);
        if count.is_none() {
            self.over_bytes.set(true);
        }
        count
    }

    pub fn remaining_bytes(&self) -> usize {
        self.subject.query().profile().max_evidence_bytes - self.bytes.get()
    }

    /// Charge staging before retaining each payload. The domain meters
    /// already charge their own scratch and arithmetic independently.
    pub fn reserve<T>(&self, count: usize) -> Option<()> {
        let used = self.bytes.get();
        if count > self.remaining_bytes() / size_of::<T>() {
            self.over_bytes.set(true);
            return None;
        }
        let bytes = count * size_of::<T>();
        self.meter.charge(bytes.div_ceil(8)).then_some(())?;
        self.bytes.set(used + bytes);
        Some(())
    }

    pub fn stopped(&self) -> bool {
        self.over_bytes.get() || self.meter.exhausted.get() || self.meter.cancelled.get()
    }

    pub fn finish(self, proof: Option<Refutation>) -> Result<Option<Refutation>, ProofError> {
        self.work.proof_algebraic_ticks = self.meter.spent.get();
        self.work.evidence_bytes = self.bytes.get();
        if self.meter.cancelled.get() || !self.meter.charge(0) {
            return Err(ProofError::Cancelled);
        }
        if self.over_bytes.get() {
            return Err(ProofError::BudgetExceeded(ProofLimit::EvidenceBytes));
        }
        if self.meter.exhausted.get() {
            if self.meter.spent.get() == self.subject.query().profile().max_proof_ticks {
                return Err(ProofError::BudgetExceeded(ProofLimit::ProofTicks));
            }
            return Ok(None);
        }
        Ok(proof)
    }
}

pub(super) fn poll(stop: Option<&AtomicBool>) -> Result<(), ProofError> {
    if stop.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(ProofError::Cancelled);
    }
    Ok(())
}
