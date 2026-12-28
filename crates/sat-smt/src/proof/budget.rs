use super::ProofError;
use crate::CheckTelemetry;
use std::sync::atomic::{AtomicBool, Ordering};

/// Proof-production policy, **not** part of the mathematical input identity.
/// Byte limits count retained payload, not allocator overhead, the sink's own
/// copies, or the solvers' working memory. Charges precede allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// CNF literals and clause ends plus the text DRAT stream.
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
            max_origin_bytes: 64 << 20,
            max_declaration_scans: 1 << 16,
            max_evidence_bytes: 64 << 20,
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
/// [`CheckTelemetry`] and [`crate::Stats`], these linear counters are disjoint:
/// `linear_work + gf2_packed_work` is the old inclusive `linear_work`. Sparse
/// system, modular and bridge work stay in `linear_work`. Proof CDCL never
/// contributes to the normal engine's ticks or telemetry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueryWork {
    pub linear_work: u64,
    pub gf2_packed_work: u64,
    pub fresh_gates: u64,
    pub cdcl_ticks: u64,
    pub proof_cdcl_ticks: u64,
    pub proof_cdcl_decisions: u64,
    pub declaration_scans: usize,
    pub origin_nodes: usize,
    pub origin_bytes: usize,
    pub evidence_bytes: usize,
}

impl QueryWork {
    pub(super) fn record_solve(&mut self, last: &CheckTelemetry) {
        debug_assert!(last.linear_work >= last.gf2_packed_work);
        self.linear_work = last.linear_work.saturating_sub(last.gf2_packed_work);
        self.gf2_packed_work = last.gf2_packed_work;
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

pub(super) fn poll(stop: Option<&AtomicBool>) -> Result<(), ProofError> {
    if stop.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(ProofError::Cancelled);
    }
    Ok(())
}
