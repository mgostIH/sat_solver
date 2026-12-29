//! A proof DAG, independent of the bridge's descriptive `Exchange` log.
//! Each node owns the *verified* source combination and shares the original,
//! unreduced source matrix with other exports from that system and round.

use super::budget::Algebraic;
use super::{
    Gf2ContradictionEvidence, Gf2ExtractionEvidence, Gf2Rule, ModContradictionEvidence, ModExtractionEvidence, ModStep,
    OriginExprId, ProofNodeId, ProofQuery, Refutation,
};
use crate::gf2_linear::{Gf2Block, Gf2Vector};
use crate::linear_bridge::{self, BridgeOptions, BridgeOutcome, BridgeWitness, Direction, WordFact as LiveFact};
use crate::mod_linear::ModGroup;
use crate::{BvVal, Term};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Zero-based index in this certificate, never in the solver's telemetry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ExchangeId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowOrigin {
    Input { expr: OriginExprId, bit: u32 },
    Exchange { id: ExchangeId, bit: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemId {
    Gf2 { round: usize },
    Modular { round: usize, width: u32 },
}

/// In either case only a low prefix is asserted. For a constant its length
/// is the width of `value`, not the width of `term`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WordFact {
    Constant { term: OriginExprId, value: BvVal },
    Equal { left: OriginExprId, right: OriginExprId, bits: u32 },
}

impl WordFact {
    pub fn bits(&self) -> u32 {
        match self {
            Self::Constant { value, .. } => value.width(),
            Self::Equal { bits, .. } => *bits,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExchangeDerivation {
    /// A combination deriving the prefix multiplied by 2^(width - bits).
    Modular { source: Arc<ModExtractionEvidence>, lambda: Box<[BvVal]> },
    /// One independent combination for *each* bit, starting at bit zero.
    Gf2 { source: Arc<Gf2ExtractionEvidence>, width: u32, lambdas: Box<[Gf2Vector]> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProvenExchange {
    pub id: ExchangeId,
    pub proof: ProofNodeId,
    pub fact: WordFact,
    pub derivation: ExchangeDerivation,
    /// Sorted unique imports used by nonzero multipliers.
    pub dependencies: Box<[ExchangeId]>,
}

impl ProvenExchange {
    pub fn direction(&self) -> Direction {
        match self.derivation {
            ExchangeDerivation::Modular { .. } => Direction::ModToGf2,
            ExchangeDerivation::Gf2 { .. } => Direction::Gf2ToMod,
        }
    }

    pub fn source_system(&self) -> SystemId {
        match &self.derivation {
            ExchangeDerivation::Modular { source, .. } => {
                SystemId::Modular { round: source.round, width: source.width }
            }
            ExchangeDerivation::Gf2 { source, .. } => SystemId::Gf2 { round: source.round },
        }
    }

    /// First eligible round. Later systems of this same domain and width
    /// may import the fact again, but the producing round never can.
    pub fn destination_system(&self) -> SystemId {
        match &self.derivation {
            ExchangeDerivation::Modular { source, .. } => SystemId::Gf2 { round: source.round + 1 },
            ExchangeDerivation::Gf2 { source, width, .. } => {
                SystemId::Modular { round: source.round + 1, width: *width }
            }
        }
    }

    pub fn round(&self) -> usize {
        match &self.derivation {
            ExchangeDerivation::Modular { source, .. } => source.round,
            ExchangeDerivation::Gf2 { source, .. } => source.round,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinearContradiction {
    Gf2(Gf2ContradictionEvidence),
    Modular(ModContradictionEvidence),
}

impl LinearContradiction {
    pub fn query(&self) -> &ProofQuery {
        match self {
            Self::Gf2(proof) => &proof.query,
            Self::Modular(proof) => &proof.query,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MixedExchangeRefutation {
    pub exchanges: Box<[ProvenExchange]>,
    pub contradiction: LinearContradiction,
}

/// Imported facts and the optional proof recorder travel together through
/// the exact construction sites. No proof-mode state lives in a cached basis.
#[derive(Default)]
pub(crate) struct Links<'a, 'q> {
    pub facts: &'a [LiveFact],
    pub trace: Option<&'a mut Trace<'q>>,
}

type ModSources = BTreeMap<u32, Vec<(RowOrigin, Box<[ModStep]>)>>;

pub(crate) struct Trace<'a> {
    pub(super) budget: &'a Algebraic<'a>,
    pub(super) round: usize,
    pub(super) gf2_rows: Vec<(RowOrigin, Gf2Rule)>,
    pub(super) mod_rows: ModSources,
    pub(super) steps: Vec<ModStep>,
    pub(super) gf2: Option<Arc<Gf2ExtractionEvidence>>,
    pub(super) modular: BTreeMap<u32, Arc<ModExtractionEvidence>>,
    known: BTreeMap<LiveFact, ExchangeId>,
    exchanges: Vec<ProvenExchange>,
    bits: Vec<Gf2Vector>,
}

fn gf2_lambda_bytes(rows: usize) -> usize {
    size_of::<Gf2Vector>() + rows.div_ceil(64) * size_of::<u64>()
}

impl Trace<'_> {
    pub(crate) fn begin_round(&mut self, round: usize) {
        self.round = round;
        self.gf2_rows.clear();
        self.mod_rows.clear();
        self.steps.clear();
        self.bits.clear();
        self.gf2 = None;
        self.modular.clear();
    }

    pub(super) fn import(&self, fact: &LiveFact, direction: Direction, bit: u32) -> Option<RowOrigin> {
        let id = *self.known.get(fact)?;
        let proof = &self.exchanges[id.0];
        (proof.round() < self.round && proof.direction() == direction && bit < proof.fact.bits())
            .then_some(RowOrigin::Exchange { id, bit })
    }

    fn dependencies(&self, sources: impl Iterator<Item = RowOrigin>) -> Option<Box<[ExchangeId]>> {
        let mut dependencies = BTreeSet::new();
        for origin in sources {
            self.budget.meter.charge(1).then_some(())?;
            if let RowOrigin::Exchange { id, .. } = origin {
                if self.exchanges.get(id.0)?.round() >= self.round {
                    return None;
                }
                if dependencies.insert(id) {
                    self.budget.reserve::<ExchangeId>(1)?;
                }
            }
        }
        Some(dependencies.into_iter().collect())
    }

    fn publish(&mut self, live: &LiveFact, derivation: ExchangeDerivation) -> Option<()> {
        let (a, b, _, bits) = live.parts();
        let width = self.budget.terms.width(a);
        if bits == 0 || bits > width || b.is_some_and(|x| self.budget.terms.width(x) != width) {
            return None;
        }
        self.budget.reserve::<ProvenExchange>(1)?;
        let fact = match live {
            LiveFact::Constant { term, value } => {
                self.budget.reserve::<u64>(value.limbs().len())?;
                WordFact::Constant { term: self.budget.id(*term)?, value: value.clone() }
            }
            LiveFact::Equal { left, right, bits } => {
                WordFact::Equal { left: self.budget.id(*left)?, right: self.budget.id(*right)?, bits: *bits }
            }
        };
        let dependencies = match &derivation {
            ExchangeDerivation::Modular { source, lambda } => {
                self.dependencies(source.rows.iter().zip(lambda).filter(|(_, l)| !l.is_zero()).map(|(r, _)| r.origin))?
            }
            ExchangeDerivation::Gf2 { source, lambdas, .. } => {
                self.dependencies(lambdas.iter().flat_map(Gf2Vector::ones).map(|i| source.rows[i].origin))?
            }
        };
        let id = ExchangeId(self.exchanges.len());
        let proof = ProofNodeId(id.0 as u64 + 1);
        self.exchanges.push(ProvenExchange { id, proof, fact, derivation, dependencies });
        self.known.insert(live.clone(), id);
        Some(())
    }

    pub(crate) fn mod_prefix(&mut self, group: &ModGroup, fact: &LiveFact, lambda: Vec<BvVal>) -> Option<()> {
        if self.known.contains_key(fact) {
            return Some(());
        }
        self.reserve_mod_vector(&lambda)?;
        let source = self.mod_system(group)?;
        self.publish(fact, ExchangeDerivation::Modular { source, lambda: lambda.into_boxed_slice() })
    }

    // No other payload is staged between bits of one prefix. Its length
    // therefore tracks a provisional reservation against the remaining cap.
    // Once full, keep discovering the fact but discard further combinations:
    // a duplicate needs none, and a new fact must pay for *all* its bits.
    pub(crate) fn gf2_bit(&mut self, lambda: Gf2Vector) {
        if self.bits.len() < self.budget.remaining_bytes() / gf2_lambda_bytes(lambda.width()) {
            self.bits.push(lambda);
        }
    }

    pub(crate) fn gf2_prefix(&mut self, block: &Gf2Block, fact: &LiveFact) -> Option<()> {
        if self.known.contains_key(fact) {
            self.bits.clear();
            return Some(());
        }
        let (a, _, _, bits) = fact.parts();
        let stride = gf2_lambda_bytes(block.system().rhs().len());
        self.budget.reserve::<u8>(self.budget.product(bits as usize, stride)?)?;
        let lambdas = std::mem::take(&mut self.bits);
        if lambdas.len() != bits as usize {
            return None;
        }
        let width = self.budget.terms.width(a);
        let source = self.gf2_system(block)?;
        self.publish(fact, ExchangeDerivation::Gf2 { source, width, lambdas: lambdas.into_boxed_slice() })
    }
}

fn imported(origin: RowOrigin) -> Option<ExchangeId> {
    match origin {
        RowOrigin::Exchange { id, .. } => Some(id),
        RowOrigin::Input { .. } => None,
    }
}

pub(super) fn refute(budget: &Algebraic, roots: &[Term], options: BridgeOptions) -> Option<Refutation> {
    let mut trace = Trace {
        budget,
        round: 0,
        gf2_rows: Vec::new(),
        mod_rows: BTreeMap::new(),
        steps: Vec::new(),
        gf2: None,
        modular: BTreeMap::new(),
        known: BTreeMap::new(),
        exchanges: Vec::new(),
        bits: Vec::new(),
    };
    let pass = linear_bridge::solve_proof(budget.terms, roots, options, &budget.meter, &mut trace);
    // The bridge independently verified the algebraic combination before
    // returning this witness. A limit, a model or a plan cannot stand in for it.
    let BridgeOutcome::Unsat(witness) = pass.outcome else { return None };
    // Modular consequences are constructed before the GF solve. They are
    // not imports into that same round, even if it ends in a contradiction.
    while trace.exchanges.last().is_some_and(|e| e.round() == trace.round) {
        trace.exchanges.pop();
    }
    let contradiction = match witness {
        BridgeWitness::Gf2(block) => {
            let proof = trace.gf2_contradiction(&block)?;
            if !proof.extraction.rows.iter().any(|r| imported(r.origin).is_some()) {
                return Some(Refutation::Gf2(proof));
            }
            LinearContradiction::Gf2(proof)
        }
        BridgeWitness::Modular(block) => {
            let proof = trace.mod_contradiction(&block)?;
            if !proof.extraction.rows.iter().any(|r| imported(r.origin).is_some()) {
                return Some(Refutation::Modular(proof));
            }
            LinearContradiction::Modular(proof)
        }
    };
    // The terminal domain already reserved its own header. Include the
    // exchange slice and any additional enum tag or padding exactly once.
    let charged = match &contradiction {
        LinearContradiction::Gf2(proof) => size_of_val(proof),
        LinearContradiction::Modular(proof) => size_of_val(proof),
    };
    budget.reserve::<u8>(size_of::<MixedExchangeRefutation>() - charged)?;
    Some(Refutation::Mixed(MixedExchangeRefutation { exchanges: trace.exchanges.into_boxed_slice(), contradiction }))
}
