//! Opt-in, one-shot CDCL discharge. No assumptions, learned state, temporary
//! clauses, cached verdicts or extension variables cross proof boundaries.

use super::{CanonicalCnf, CircuitError, ProofLimit, ProofQuery};
use sat_cdcl::{Config, ProofFormat, Solver};
use sat_proof_elab::{
    DratArtifact, DratFormat, ElaborationError, ElaborationLimit, ElaborationLimits, ElaborationStats, LratArtifact,
    LratProfile, elaborate,
};
use sat_types::{Model, Status, check_model};
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

/// CDCL strategy, separate from the mandatory [`ElaborationLimits::profile`].
/// The default avoids factoring but does not itself enforce RUP-only replay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BooleanProofMode {
    /// No structured variable addition (the RAT-producing definition pass).
    #[default]
    RupOriented,
    /// Use the full proof-producing CDCL configuration, including factoring.
    General,
}

impl BooleanProofMode {
    fn config(self, profile: LratProfile) -> Config {
        match (self, profile) {
            (Self::General, LratProfile::RupRat) => Config::default(),
            _ => Config { factor: false, ..Config::default() },
        }
    }
}

/// Untrusted evidence. Only a checker can establish the reduction and LRAT.
#[derive(Debug)]
pub struct BooleanProof {
    /// Producer policy, not wire data. Consumers must select their own policy.
    pub profile: LratProfile,
    pub canonical: CanonicalCnf,
    pub drat: DratArtifact,
    pub lrat: LratArtifact,
    pub stats: ElaborationStats,
}

#[derive(Debug)]
pub enum BooleanProofError {
    Circuit(CircuitError),
    Budget(ProofLimit),
    Writer(io::Error),
    Elaboration(ElaborationError),
    InvalidModel,
    Interrupted,
}

#[derive(Debug)]
pub enum BooleanProofOutcome {
    /// Checked against the original canonical CNF; no theory abstraction.
    Sat(Model),
    /// The one-sided reduction does NOT license a SAT claim about the query.
    AbstractionSat(Model),
    Unsat(Box<BooleanProof>),
    /// CDCL reported UNSAT, but there is no portable refutation. No partial
    /// stream or fallback proof is returned.
    UnsatWithoutProof(BooleanProofError),
    /// No Boolean verdict, e.g. unsupported expression or loading limit.
    Incomplete(BooleanProofError),
}

#[derive(Default)]
struct Capture {
    bytes: Vec<u8>,
    cap_exceeded: bool,
}

struct Output {
    data: Arc<Mutex<Capture>>,
    limit: usize,
    mirror: Option<Box<dyn Write + Send>>,
}

impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut data = self.data.lock().map_err(|_| io::Error::other("proof buffer poisoned"))?;
        if buf.len() > self.limit - data.bytes.len() {
            data.cap_exceeded = true;
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        if let Some(writer) = &mut self.mirror {
            writer.write_all(buf)?;
        }
        data.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(writer) = &mut self.mirror {
            writer.flush()?;
        }
        Ok(())
    }
}

impl ProofQuery {
    /// Lower the captured assertion **and** assumption roots to permanent
    /// clauses. The proof-only instance is always fresh and solves with zero
    /// assumptions. This method never runs or mutates the ordinary SMT solver.
    pub fn prove_boolean(&self, mode: BooleanProofMode, limits: ElaborationLimits) -> BooleanProofOutcome {
        self.produce(mode, limits, None)
    }

    /// Also copy the tentative binary DRAT stream to `writer`. A write or
    /// flush error prevents publication. The mirror may contain a prefix on
    /// failure; even a complete mirror alone is not a portable proof.
    pub fn prove_boolean_with_writer(
        &self,
        mode: BooleanProofMode,
        limits: ElaborationLimits,
        writer: Box<dyn Write + Send>,
    ) -> BooleanProofOutcome {
        self.produce(mode, limits, Some(writer))
    }

    fn produce(
        &self,
        mode: BooleanProofMode,
        limits: ElaborationLimits,
        mirror: Option<Box<dyn Write + Send>>,
    ) -> BooleanProofOutcome {
        use BooleanProofError as Error;
        use BooleanProofOutcome as Outcome;
        let canonical = match self.canonical_cnf() {
            Ok(cnf) => cnf,
            Err(e) => return Outcome::Incomplete(Error::Circuit(e)),
        };
        let ticks = canonical.remaining_ticks;
        if ticks == 0 {
            return Outcome::Incomplete(Error::Budget(ProofLimit::ProofTicks));
        }
        let data = Arc::new(Mutex::new(Capture::default()));
        let limit = canonical.remaining_bytes.min(limits.max_input_bytes);
        let output = Output { data: data.clone(), limit, mirror };
        let mut solver = Solver::new(mode.config(limits.profile));
        solver.set_tick_limit(Some(ticks));
        solver.set_proof(Box::new(output), ProofFormat::Binary);
        let mut solver = match solver.load_cnf_bounded(canonical.cnf()) {
            Ok(solver) => solver,
            Err(sat_cdcl::LoadStop::TickLimit(_)) => return Outcome::Incomplete(Error::Budget(ProofLimit::ProofTicks)),
            Err(sat_cdcl::LoadStop::Interrupted(_)) => return Outcome::Incomplete(Error::Interrupted),
        };
        let status = solver.solve();
        let finished = solver.finish_proof();
        let fail = |error| {
            if status == Status::Unsat { Outcome::UnsatWithoutProof(error) } else { Outcome::Incomplete(error) }
        };
        if let Err(e) = finished {
            let error = if !data.lock().is_ok_and(|capture| capture.cap_exceeded) {
                Error::Writer(e)
            } else if limit == limits.max_input_bytes {
                Error::Elaboration(ElaborationError::Budget(ElaborationLimit::InputBytes))
            } else {
                Error::Budget(ProofLimit::EvidenceBytes)
            };
            return fail(error);
        }
        if status == Status::Unknown || solver.stats().work_ticks() > ticks {
            return fail(Error::Budget(ProofLimit::ProofTicks));
        }
        if status == Status::Sat {
            let Some(model) = solver.model() else { return Outcome::Incomplete(Error::InvalidModel) };
            if check_model(canonical.cnf(), &model).is_err() {
                return Outcome::Incomplete(Error::InvalidModel);
            }
            return if canonical.theory().fresh.is_empty() {
                Outcome::Sat(model)
            } else {
                Outcome::AbstractionSat(model)
            };
        }
        drop(solver);
        let Some(Ok(Capture { bytes, .. })) = Arc::into_inner(data).map(Mutex::into_inner) else {
            return fail(Error::Writer(io::Error::other("unavailable proof buffer")));
        };
        let drat = DratArtifact { format: DratFormat::Binary, bytes };
        let max_output_bytes = (canonical.remaining_bytes - drat.bytes.len()).min(limits.max_output_bytes);
        let result = elaborate(canonical.cnf(), &drat, ElaborationLimits { max_output_bytes, ..limits });
        let (lrat, stats) = match result {
            Ok(pair) => pair,
            Err(ElaborationError::Budget(ElaborationLimit::OutputBytes))
                if max_output_bytes < limits.max_output_bytes =>
            {
                return fail(Error::Budget(ProofLimit::EvidenceBytes));
            }
            Err(e) => return fail(Error::Elaboration(e)),
        };
        if lrat.original != canonical.original() {
            return fail(Error::Elaboration(ElaborationError::OriginalMismatch));
        }
        Outcome::Unsat(Box::new(BooleanProof { profile: limits.profile, canonical, drat, lrat, stats }))
    }
}
