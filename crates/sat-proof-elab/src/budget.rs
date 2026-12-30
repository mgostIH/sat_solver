use crate::{ClauseId, ElaborationError, LratProfile, Result};

/// Shared default for DRAT input, SLR1 output and producer payload caps.
pub const DEFAULT_PROOF_BYTES: usize = 64 << 20;

/// All limits are inclusive. Byte limits concern the DRAT input and the exact
/// LRAT wire image, not the caller-owned CNF or allocator overhead. The latter
/// formula is charged to clauses, variables, occurrences and visits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ElaborationLimits {
    /// Out-of-band policy, never inferred from or encoded into the SLR1 header.
    pub profile: LratProfile,
    pub max_input_bytes: usize,
    pub max_clauses: usize,
    pub max_variables: usize,
    pub max_active_occurrences: usize,
    pub max_literal_visits: usize,
    pub max_resolvent_size: usize,
    pub max_propagation_steps: usize,
    pub max_emitted_hints: usize,
    pub max_output_bytes: usize,
}

impl Default for ElaborationLimits {
    fn default() -> Self {
        Self {
            profile: LratProfile::default(),
            max_input_bytes: DEFAULT_PROOF_BYTES,
            max_clauses: 1 << 21,
            max_variables: 1 << 20,
            max_active_occurrences: 1 << 23,
            max_literal_visits: 1 << 28,
            max_resolvent_size: 1 << 16,
            max_propagation_steps: 1 << 25,
            max_emitted_hints: 1 << 23,
            max_output_bytes: DEFAULT_PROOF_BYTES,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElaborationStats {
    pub input_bytes: usize,
    /// Original and added clauses, even if subsequently deleted.
    pub clauses: usize,
    /// Largest DIMACS variable, including the original declared range.
    pub variables: usize,
    /// High-water mark, counting duplicate literals in one clause only once.
    pub active_occurrences: usize,
    /// Literal slots decoded, indexed, hashed for identity, inspected in
    /// propagation, used as assumptions or visited to construct resolvents.
    pub literal_visits: usize,
    /// Largest temporary resolvent before deduplication.
    pub resolvent_size: usize,
    /// Candidate reasons inspected, including failed RUP attempts.
    pub propagation_steps: usize,
    /// Includes one ID per opposite-pivot block, even for tautologies.
    pub emitted_hints: usize,
    pub output_bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElaborationLimit {
    InputBytes,
    Clauses,
    Variables,
    ActiveOccurrences,
    LiteralVisits,
    ResolventSize,
    PropagationSteps,
    EmittedHints,
    OutputBytes,
}

use ElaborationLimit::*;

pub(crate) struct Budget {
    pub limits: ElaborationLimits,
    pub stats: ElaborationStats,
    active: usize,
}

fn charge(counter: &mut usize, n: usize, max: usize, kind: ElaborationLimit) -> Result<()> {
    if n > max - *counter {
        return Err(ElaborationError::Budget(kind));
    }
    *counter += n;
    Ok(())
}

impl Budget {
    pub fn new(limits: ElaborationLimits, input_bytes: usize) -> Result<Self> {
        if input_bytes > limits.max_input_bytes {
            return Err(ElaborationError::Budget(InputBytes));
        }
        Ok(Self { limits, stats: ElaborationStats { input_bytes, ..Default::default() }, active: 0 })
    }

    pub fn visit(&mut self, n: usize) -> Result<()> {
        charge(&mut self.stats.literal_visits, n, self.limits.max_literal_visits, LiteralVisits)
    }

    pub fn variables(&mut self, n: usize) -> Result<()> {
        if n > self.limits.max_variables || n > i32::MAX as usize {
            return Err(ElaborationError::Budget(Variables));
        }
        self.stats.variables = self.stats.variables.max(n);
        Ok(())
    }

    pub fn clauses(&mut self, n: usize) -> Result<ClauseId> {
        charge(&mut self.stats.clauses, n, self.limits.max_clauses, Clauses)?;
        Ok(self.stats.clauses as ClauseId)
    }

    pub fn insert(&mut self, n: usize) -> Result<()> {
        charge(&mut self.active, n, self.limits.max_active_occurrences, ActiveOccurrences)?;
        self.stats.active_occurrences = self.stats.active_occurrences.max(self.active);
        self.visit(n)
    }

    pub fn remove(&mut self, n: usize) -> Result<()> {
        self.active -= n;
        self.visit(n)
    }

    pub fn resolvent(&mut self, n: usize) -> Result<()> {
        if n > self.limits.max_resolvent_size {
            return Err(ElaborationError::Budget(ResolventSize));
        }
        self.stats.resolvent_size = self.stats.resolvent_size.max(n);
        Ok(())
    }

    pub fn reason(&mut self) -> Result<()> {
        charge(&mut self.stats.propagation_steps, 1, self.limits.max_propagation_steps, PropagationSteps)
    }

    pub fn addition(&mut self, literals: usize) -> Result<()> {
        // Tag, ID, literal count, and hint or block count.
        self.output(25)?;
        self.output(literals.checked_mul(4).ok_or(ElaborationError::Budget(OutputBytes))?)
    }

    pub fn block(&mut self) -> Result<()> {
        self.hints(1)?;
        self.output(8)
    }

    pub fn hints(&mut self, n: usize) -> Result<()> {
        charge(&mut self.stats.emitted_hints, n, self.limits.max_emitted_hints, EmittedHints)?;
        self.output(n.checked_mul(8).ok_or(ElaborationError::Budget(OutputBytes))?)
    }

    pub fn output(&mut self, n: usize) -> Result<()> {
        charge(&mut self.stats.output_bytes, n, self.limits.max_output_bytes, OutputBytes)
    }
}
