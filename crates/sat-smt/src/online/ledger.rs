use crate::proof::{OriginExprId, ProofQuery};
use crate::term::FxMap;
use crate::{Kind, Term, Terms};
use sat_types::{Lit, Var};

pub use sat_cdcl::theory::LemmaId;

/// The discovery rule, not evidence that a clause is valid. In particular
/// the portable producer must prove the whole signed implication again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Equality,
    DistinctConstants,
    Congruence,
    DifferencePath,
    NegativeCycle,
    IntegerEquality,
    ReadHit,
    ReadMiss,
    ReadCongruence,
    ArrayIte,
    Extensionality,
}

/// `first..first+width` are fresh private index bits, LSB first. The
/// separate fresh proposition names equality of the two reads at that index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FreshWitness {
    pub first: Var,
    pub width: u32,
    pub read_equal: Lit,
}

/// One stable proxy per live atom. Many distinct source positions can
/// lower to that same atom. Never manufacture an origin for a helper.
#[derive(Debug)]
pub struct AtomBinding {
    pub boolean: Lit,
    pub term: Term,
    pub raw: Vec<OriginExprId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawLiteral {
    pub atom: OriginExprId,
    pub positive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TheoryLiteral {
    pub boolean: Lit,
    pub raw: Option<RawLiteral>,
}

#[derive(Debug)]
pub struct LedgerLemma {
    pub id: LemmaId,
    pub rule: Rule,
    /// All guards, including no-wrap facts, are ordinary signed premises.
    pub premises: Box<[TheoryLiteral]>,
    /// `None` means contradiction, not an omitted consequence.
    pub conclusion: Option<TheoryLiteral>,
    /// Subset of premises explicitly enabled by this query's temporary
    /// assumptions. No implicit activation is needed to reuse the clause.
    pub activation_dependencies: Box<[Lit]>,
    pub fresh: Option<FreshWitness>,
}

/// A single search's finite proposals. Only [`ProofQuery::solve_online`]
/// can attach an original input. Live Solver captures stay arena-local.
#[derive(Debug, Default)]
pub struct TheoryLemmaLedger {
    pub(super) atoms: Vec<AtomBinding>,
    pub(super) entries: Vec<LedgerLemma>,
    pub(super) literals: usize,
    assumptions: FxMap<Lit, ()>,
    source: Option<ProofQuery>,
}

impl TheoryLemmaLedger {
    pub fn atoms(&self) -> &[AtomBinding] {
        &self.atoms
    }

    pub fn lemmas(&self) -> &[LedgerLemma] {
        &self.entries
    }

    pub fn source(&self) -> Option<&ProofQuery> {
        self.source.as_ref()
    }

    pub(super) fn new(
        ts: &Terms,
        plan: &super::Plan,
        assumptions: &[Term],
        poll: impl Fn() -> Result<(), super::Stop>,
    ) -> Result<Self, super::Stop> {
        let mut active = FxMap::default();
        for &a in assumptions {
            poll()?;
            let negative = ts.kind(a) == Kind::Not;
            let t = if negative { ts.arg(a, 0) } else { a };
            if let Some(&lit) = plan.slots.get(&t) {
                active.insert(if negative { !lit } else { lit }, ());
            }
        }
        let atoms =
            plan.atoms.iter().map(|&term| AtomBinding { boolean: plan.slots[&term], term, raw: Vec::new() }).collect();
        Ok(Self { atoms, assumptions: active, ..Self::default() })
    }

    pub(super) fn record(
        &mut self,
        rule: Rule,
        premises: &[Lit],
        conclusion: Option<Lit>,
        fresh: Option<FreshWitness>,
    ) -> LemmaId {
        let id = self.entries.len() as LemmaId + 1;
        let literal = |boolean| TheoryLiteral { boolean, raw: None };
        self.literals += premises.len() + usize::from(conclusion.is_some());
        self.entries.push(LedgerLemma {
            id,
            rule,
            fresh,
            premises: premises.iter().copied().map(literal).collect(),
            conclusion: conclusion.map(literal),
            activation_dependencies: premises.iter().copied().filter(|l| self.assumptions.contains_key(l)).collect(),
        });
        id
    }

    pub(crate) fn bind_raw(&mut self, source: ProofQuery, lowering: &[Term]) {
        let slots: FxMap<_, _> = self.atoms.iter().enumerate().map(|(i, a)| (a.term, i)).collect();
        for (i, t) in lowering.iter().enumerate() {
            if let Some(&slot) = slots.get(t) {
                self.atoms[slot].raw.push(source.expression_id(i));
            }
        }
        for entry in &mut self.entries {
            for lit in entry.premises.iter_mut().chain(&mut entry.conclusion) {
                if let Some(binding) = self.atoms.get(lit.boolean.var().index())
                    && let Some(&atom) = binding.raw.first()
                {
                    lit.raw = Some(RawLiteral { atom, positive: binding.boolean == lit.boolean });
                }
            }
        }
        self.source = Some(source);
    }
}
