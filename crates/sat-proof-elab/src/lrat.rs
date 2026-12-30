use crate::budget::Budget;
use crate::database::ClauseDb;
use crate::propagation::{Propagation, resolve};
use crate::{ElaborationError, ElaborationLimit, ElaborationLimits, OriginalClauseIdentity, Result};
use sat_types::{Cnf, Lit};

pub type ClauseId = u64;
const MAGIC: [u8; 4] = *b"SLR1";
pub(crate) const HEADER: usize = 4 + 32 + 4 + 8;

/// The caller selects the accepted SLR1 language. The default preserves
/// general DRAT elaboration and exact active opposite-pivot coverage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LratProfile {
    /// No tag 2, including vacuous RAT steps with zero opposite clauses.
    RupOnly,
    #[default]
    RupRat,
}

impl LratProfile {
    pub(crate) fn require_rat(self) -> Result<()> {
        match self {
            Self::RupOnly => Err(ElaborationError::RatForbidden),
            Self::RupRat => Ok(()),
        }
    }
}

/// RUP chain for `(C minus pivot) union (D minus opposite pivot)`. Empty
/// hints require complementary literals in this resolvent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RatBlock {
    pub opposite: ClauseId,
    pub hints: Vec<ClauseId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LratStep {
    Delete {
        id: ClauseId,
    },
    Rup {
        id: ClauseId,
        clause: Vec<Lit>,
        hints: Vec<ClauseId>,
    },
    /// Original pivot first. Blocks are exactly the ascending active IDs
    /// containing the opposite pivot, including all duplicates and tautologies.
    Rat {
        id: ClauseId,
        clause: Vec<Lit>,
        blocks: Vec<RatBlock>,
    },
}

/// Deterministic LRAT wire profile, **not** standard text LRAT. Little-endian
/// integers; every list has a u64 element count, no terminator or padding.
/// Header: ASCII `SLR1`, 32 raw SHA-256 bytes, original variable count u32,
/// original clause count u64. Steps to EOF:
///
/// * byte 0, deleted ID u64;
/// * byte 1, new ID u64, list of DIMACS i32, list of reason IDs u64;
/// * byte 2, new ID u64, list of DIMACS i32, list of blocks (opposite ID u64,
///   list of reason IDs u64).
///
/// Original IDs are 1..=N. Only additions advance the ID. Each RUP chain
/// starts by falsifying the proposed clause (or resolvent), propagates the
/// hinted active unit clauses in order and ends at the first conflict. A
/// contradictory starting assignment requires an empty chain. The last step
/// must be a RUP addition of the empty clause, with no trailing data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LratArtifact {
    pub original: OriginalClauseIdentity,
    pub steps: Vec<LratStep>,
}

impl LratArtifact {
    /// Bounded serialization; like the artifact itself, the bytes are untrusted.
    pub fn to_bytes(&self, limits: ElaborationLimits) -> Result<Vec<u8>> {
        let mut budget = Budget::new(limits, 0)?;
        budget.output(HEADER)?;
        let mut out = Vec::new();
        out.extend(MAGIC);
        out.extend(self.original.sha256);
        out.extend(self.original.variables.to_le_bytes());
        out.extend(self.original.clauses.to_le_bytes());
        for step in &self.steps {
            let (tag, id, clause) = match step {
                LratStep::Delete { id } => {
                    budget.output(9)?;
                    out.push(0);
                    out.extend(id.to_le_bytes());
                    continue;
                }
                LratStep::Rup { id, clause, .. } => (1, id, clause),
                LratStep::Rat { id, clause, .. } => {
                    limits.profile.require_rat()?;
                    (2, id, clause)
                }
            };
            budget.addition(clause.len())?;
            out.push(tag);
            out.extend(id.to_le_bytes());
            out.extend((clause.len() as u64).to_le_bytes());
            for lit in clause {
                if lit.var().index() >= i32::MAX as usize {
                    return Err(ElaborationError::InvalidLiteral);
                }
                out.extend(lit.to_dimacs().to_le_bytes());
            }
            match step {
                LratStep::Delete { .. } => unreachable!(),
                LratStep::Rup { hints, .. } => write_hints(&mut out, hints, &mut budget)?,
                LratStep::Rat { blocks, .. } => {
                    out.extend((blocks.len() as u64).to_le_bytes());
                    for block in blocks {
                        budget.block()?;
                        out.extend(block.opposite.to_le_bytes());
                        write_hints(&mut out, &block.hints, &mut budget)?;
                    }
                }
            }
        }
        debug_assert_eq!(out.len(), budget.stats.output_bytes);
        Ok(out)
    }

    /// Parse and replay in lockstep. Never allocate from an unchecked count.
    /// `max_output_bytes` bounds the LRAT image, `max_input_bytes` is DRAT-only.
    pub fn from_bytes(cnf: &Cnf, bytes: &[u8], limits: ElaborationLimits) -> Result<Self> {
        let mut budget = Budget::new(limits, 0)?;
        budget.output(bytes.len())?;
        let mut reader = Reader(bytes);
        if reader.take()? != MAGIC {
            return Err(ElaborationError::InvalidWire);
        }
        let original = OriginalClauseIdentity {
            sha256: reader.take()?,
            variables: u32::from_le_bytes(reader.take()?),
            clauses: reader.id()?,
        };
        let mut replay = Replay::new(cnf, original, limits)?;
        let mut steps = Vec::new();
        while !reader.0.is_empty() {
            let step = reader.step(&mut replay.budget)?;
            replay.step(&step)?;
            steps.push(step);
        }
        replay.finish()?;
        Ok(Self { original, steps })
    }

    /// Producer-side consistency check, not an independent trust boundary.
    pub fn validate(&self, cnf: &Cnf, limits: ElaborationLimits) -> Result<()> {
        let mut replay = Replay::new(cnf, self.original, limits)?;
        for step in &self.steps {
            replay.step(step)?;
        }
        replay.finish()
    }
}

fn write_hints(out: &mut Vec<u8>, hints: &[ClauseId], budget: &mut Budget) -> Result<()> {
    budget.hints(hints.len())?;
    out.extend((hints.len() as u64).to_le_bytes());
    for id in hints {
        out.extend(id.to_le_bytes());
    }
    Ok(())
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (bytes, tail) = self.0.split_first_chunk().ok_or(ElaborationError::InvalidWire)?;
        self.0 = tail;
        Ok(*bytes)
    }

    fn id(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take()?))
    }

    fn count(&mut self, size: usize, max: usize, limit: ElaborationLimit) -> Result<usize> {
        let n = usize::try_from(self.id()?).map_err(|_| ElaborationError::InvalidWire)?;
        if n > self.0.len() / size {
            return Err(ElaborationError::InvalidWire);
        }
        if n > max {
            return Err(ElaborationError::Budget(limit));
        }
        Ok(n)
    }

    fn hints(&mut self, left: &mut usize) -> Result<Vec<ClauseId>> {
        let n = self.count(8, *left, ElaborationLimit::EmittedHints)?;
        *left -= n;
        (0..n).map(|_| self.id()).collect()
    }

    fn step(&mut self, budget: &mut Budget) -> Result<LratStep> {
        let [tag] = self.take()?;
        if tag == 2 {
            budget.limits.profile.require_rat()?;
        }
        let id = self.id()?;
        if tag == 0 {
            return Ok(LratStep::Delete { id });
        }
        if !matches!(tag, 1 | 2) {
            return Err(ElaborationError::InvalidWire);
        }
        let visits = budget.limits.max_literal_visits - budget.stats.literal_visits;
        let len = self.count(4, visits, ElaborationLimit::LiteralVisits)?;
        let mut clause = Vec::with_capacity(len);
        for _ in 0..len {
            let lit = Lit::from_dimacs(i32::from_le_bytes(self.take()?)).ok_or(ElaborationError::InvalidWire)?;
            clause.push(lit);
        }
        let mut left = budget.limits.max_emitted_hints - budget.stats.emitted_hints;
        if tag == 1 {
            return Ok(LratStep::Rup { id, clause, hints: self.hints(&mut left)? });
        }
        let len = self.count(16, left, ElaborationLimit::EmittedHints)?;
        left -= len;
        let mut blocks = Vec::with_capacity(len);
        for _ in 0..len {
            blocks.push(RatBlock { opposite: self.id()?, hints: self.hints(&mut left)? });
        }
        Ok(LratStep::Rat { id, clause, blocks })
    }
}

struct Replay {
    db: ClauseDb,
    budget: Budget,
    propagation: Propagation,
    resolvent: Vec<Lit>,
    complete: bool,
}

impl Replay {
    fn new(cnf: &Cnf, original: OriginalClauseIdentity, limits: ElaborationLimits) -> Result<Self> {
        let mut budget = Budget::new(limits, 0)?;
        budget.output(HEADER)?;
        let db = ClauseDb::load(cnf, &mut budget, limits.profile == LratProfile::RupRat)?;
        budget.visit(cnf.num_lits())?;
        if original != OriginalClauseIdentity::for_cnf(cnf)? {
            return Err(ElaborationError::OriginalMismatch);
        }
        Ok(Self { db, budget, propagation: Propagation::default(), resolvent: Vec::new(), complete: false })
    }

    fn step(&mut self, step: &LratStep) -> Result<()> {
        if self.complete {
            return Err(ElaborationError::AfterEmptyClause);
        }
        let (id, clause) = match step {
            LratStep::Delete { id } => {
                self.budget.output(9)?;
                return self.db.delete(*id, &mut self.budget);
            }
            LratStep::Rup { id, clause, .. } => (*id, clause),
            LratStep::Rat { id, clause, .. } => {
                self.budget.limits.profile.require_rat()?;
                (*id, clause)
            }
        };
        self.budget.addition(clause.len())?;
        self.budget.visit(clause.len())?;
        for lit in clause {
            self.budget.variables(lit.var().index() + 1)?;
        }
        match step {
            LratStep::Delete { .. } => unreachable!(),
            LratStep::Rup { hints, .. } => {
                self.budget.hints(hints.len())?;
                self.propagation.replay(&self.db, clause, hints, &mut self.budget)?;
                self.complete = clause.is_empty();
            }
            LratStep::Rat { blocks, .. } => {
                let &pivot = clause.first().ok_or(ElaborationError::InvalidRat)?;
                let expected = self.db.occurrences.ids(!pivot);
                if expected.len() != blocks.len() {
                    return Err(ElaborationError::InvalidRat);
                }
                for (&actual, block) in expected.iter().zip(blocks) {
                    if actual != block.opposite {
                        return Err(ElaborationError::InvalidRat);
                    }
                    self.budget.block()?;
                    self.budget.hints(block.hints.len())?;
                    resolve(&mut self.resolvent, clause, self.db.get(actual)?, &mut self.budget)?;
                    self.propagation.replay(&self.db, &self.resolvent, &block.hints, &mut self.budget)?;
                }
            }
        }
        if self.db.insert(clause, &mut self.budget)? != id {
            return Err(ElaborationError::InvalidClauseId);
        }
        Ok(())
    }

    fn finish(self) -> Result<()> {
        self.complete.then_some(()).ok_or(ElaborationError::MissingEmptyClause)
    }
}
