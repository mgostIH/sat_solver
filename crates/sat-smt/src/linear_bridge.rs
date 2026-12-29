//! Bounded, scope-local exchange between modular and GF(2) linear systems.
//!
//! Round n uses only consequences checked in earlier rounds. No assertion is
//! rewritten or cached in the arena. On the GF side each exported bit is checked
//! by XORing *original* rows. On the modular side each prefix is checked by a
//! linear combination of *original* rows, scaled to the appropriate precision.
//! Neither a particular solution nor an opaque column is evidence of a fact.

use crate::gf2::Normalizer;
use crate::gf2_linear::{
    self, BitAtom, Gf2Block, Gf2Limit, Gf2Options, Gf2Recovery, Gf2Status, Gf2Vector, Gf2WorkStats, assignable,
};
use crate::mod_linear::{self, ModBlock, ModLimit, ModOptions, ModStatus, ModWorkStats};
use crate::proof::{Links, Trace};
use crate::{BvVal, Model, Term, Terms, Value};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};

/// One check's remaining allowance, shared by both domains and all rounds.
/// Standalone matrix/bridge APIs use only their own existing hard caps.
#[derive(Default)]
pub(crate) struct Meter<'a> {
    pub limit: Option<u64>,
    pub stop: Option<&'a AtomicBool>,
    /// Only a separate replay on the captured input uses portable rules.
    pub proof: Option<crate::proof::ProofPoll<'a>>,
    pub spent: Cell<u64>,
    pub exhausted: Cell<bool>,
    pub cancelled: Cell<bool>,
}

impl Meter<'_> {
    pub(crate) fn charge(&self, n: usize) -> bool {
        let Some(limit) = self.limit else { return true };
        if self.stop.is_some_and(|flag| flag.load(Ordering::Relaxed))
            || self.proof.as_ref().and_then(|p| p.interrupt).is_some_and(|f| f(crate::proof::ProofPhase::Algebraic))
        {
            self.cancelled.set(true);
            return false;
        }
        let spent = self.spent.get();
        if n as u64 > limit - spent {
            self.exhausted.set(true);
            self.spent.set(limit);
            return false;
        }
        self.spent.set(spent + n as u64);
        true
    }
}

/// No base model or recovery plan is reused. The two factorizations include
/// their original matrices and provenance, and have **no** imported rows.
pub(crate) struct Basis {
    pub options: BridgeOptions,
    modular: ModBlock,
    gf2: gf2_linear::Basis,
}

pub(crate) enum Scope<'a> {
    Single,
    Base(&'a mut Option<Box<Basis>>),
    Probe(Option<&'a Basis>),
}

/// The low `value.width()` or `bits` bits, never higher bits. `term` may
/// itself be an extract, so this also represents a constant interior slice.
/// A one-bit prefix is parity. The terms of an equality have the same sort.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WordFact {
    Constant { term: Term, value: BvVal },
    Equal { left: Term, right: Term, bits: u32 },
}

impl WordFact {
    pub(crate) fn parts(&self) -> (Term, Option<Term>, Option<&BvVal>, u32) {
        match self {
            Self::Constant { term, value } => (*term, None, Some(value), value.width()),
            Self::Equal { left, right, bits } => (*left, Some(*right), None, *bits),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    ModToGf2,
    Gf2ToMod,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exchange {
    /// One-based round in which this fact was proved.
    pub round: usize,
    pub direction: Direction,
    pub fact: WordFact,
}

/// Domain limits apply per round. Each GF normalizer also retains the hard
/// MAX_TOTAL_ATOMS, MAX_XOR_WORK and MAX_BIT_COMPARISONS sub-caps in gf2.rs;
/// hitting one propagates as Gf2(Normalization), never a truncated extraction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BridgeOptions {
    pub max_rounds: usize,
    pub max_facts: usize,
    /// Aggregate additional proof, query, coverage and recovery work. Includes
    /// modular prefix discovery and verification and GF(2) query normalization,
    /// not the domain solves themselves (which have their own per-round limits).
    pub max_work: usize,
    pub gf2: Gf2Options,
    pub modular: ModOptions,
}

impl Default for BridgeOptions {
    fn default() -> Self {
        Self {
            max_rounds: 3,
            max_facts: 4096,
            max_work: 1 << 24,
            gf2: Gf2Options::default(),
            modular: ModOptions::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeLimit {
    Rounds,
    Facts,
    Work,
    Gf2(Gf2Limit),
    Modular(ModLimit),
    Verification,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BridgeStats {
    pub rounds: usize,
    pub mod_to_gf2: usize,
    pub gf2_to_mod: usize,
    /// Per attempted call, including the first rejected charge on failure.
    pub gf2: Vec<Gf2WorkStats>,
    pub modular: Vec<ModWorkStats>,
    pub work: usize,
}

/// The refuted matrix includes only the original scope and earlier proved
/// imports. The trace in [`BridgeResult::exchanges`] records their provenance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeWitness {
    Modular(Box<ModBlock>),
    Gf2(Box<Gf2Block>),
}

impl BridgeWitness {
    pub fn verify(&self) -> bool {
        match self {
            Self::Modular(block) => block.verified_contradiction(),
            Self::Gf2(block) => block.verified_contradiction(),
        }
    }
}

#[derive(Debug)]
pub enum BridgeOutcome {
    Unsat(BridgeWitness),
    ClosedSat(Model),
    /// Only consequences and a recovery plan, never a verdict.
    Simplified,
    Fallback(BridgeLimit),
}

#[derive(Debug)]
pub struct BridgeResult {
    pub outcome: BridgeOutcome,
    pub stats: BridgeStats,
    pub exchanges: Vec<Exchange>,
    pub recovery: Option<BridgeRecovery>,
}

/// `target = constant + sum(coefficient * input)` modulo the target width.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordSubstitution {
    pub target: Term,
    pub constant: BvVal,
    pub inputs: Vec<(Term, BvVal)>,
}

/// Word RHSs use only unmodified declared inputs. Apply those words first,
/// then the GF simultaneous substitutions. The two target sets are disjoint;
/// GF inputs (including opaque cones) may read the reconstructed words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeRecovery {
    arena_id: u64,
    roots: Vec<Term>,
    words: Vec<WordSubstitution>,
    bits: Gf2Recovery,
}

impl BridgeRecovery {
    pub fn words(&self) -> &[WordSubstitution] {
        &self.words
    }

    pub fn bits(&self) -> &Gf2Recovery {
        &self.bits
    }

    /// Use only with a residual rewritten for these substitutions in this
    /// scope. On failure no partially modified model is returned.
    pub fn checked_model(&self, terms: &Terms, mut model: Model) -> Option<Model> {
        if self.arena_id != terms.arena_id() {
            return None;
        }
        for word in &self.words {
            let mut value = word.constant.clone();
            for (term, coefficient) in &word.inputs {
                value = value.add(&coefficient.mul(&model.eval_bv(terms, *term)?));
            }
            model.vars.insert(word.target, Value::Bv(value));
        }
        self.bits.apply(terms, &mut model);
        let mut evaluator = model.evaluator(terms);
        self.roots.iter().all(|&root| evaluator.eval_bool(root) == Some(true)).then_some(model)
    }
}

struct Work<'a> {
    meter: &'a Meter<'a>,
    options: BridgeOptions,
    stats: BridgeStats,
    exchanges: Vec<Exchange>,
    to_mod: Vec<WordFact>,
    to_gf2: Vec<WordFact>,
    seen: BTreeSet<WordFact>,
}

impl Work<'_> {
    fn charge(&mut self, n: usize) -> Result<(), BridgeLimit> {
        if !self.meter.charge(n) {
            return Err(BridgeLimit::Work);
        }
        self.account(n)
    }

    fn account(&mut self, n: usize) -> Result<(), BridgeLimit> {
        self.stats.work = self.stats.work.saturating_add(n);
        if self.stats.work > self.options.max_work || self.stats.work == usize::MAX {
            return Err(BridgeLimit::Work);
        }
        Ok(())
    }

    fn publish(&mut self, direction: Direction, fact: WordFact) -> Result<(), BridgeLimit> {
        if !self.seen.insert(fact.clone()) {
            return Ok(());
        }
        if self.exchanges.len() >= self.options.max_facts {
            return Err(BridgeLimit::Facts);
        }
        match direction {
            Direction::ModToGf2 => {
                self.stats.mod_to_gf2 += 1;
                self.to_gf2.push(fact.clone());
            }
            Direction::Gf2ToMod => {
                self.stats.gf2_to_mod += 1;
                self.to_mod.push(fact.clone());
            }
        }
        self.exchanges.push(Exchange { round: self.stats.rounds, direction, fact });
        Ok(())
    }
}

struct Queries<'a> {
    norm: Normalizer<'a>,
    block: &'a Gf2Block,
    indices: BTreeMap<BitAtom, usize>,
    proofs: &'a [Gf2Vector],
}

impl Queries<'_> {
    // Propose the XOR of the pivot combinations for all pivot columns in
    // this expression. Verify that XOR on the unreduced matrix: every input
    // coefficient must cancel, including any opaque/free bit. Unknown atoms
    // cannot be set to their value in one particular solution.
    fn bit(
        &mut self,
        a: Term,
        b: Option<Term>,
        bit: u32,
        work: &mut Work,
    ) -> Result<Option<(bool, Gf2Vector)>, BridgeLimit> {
        work.charge(1)?;
        let remaining = work.options.max_work - work.stats.work;
        let (form, spent) = self.norm.query_bit(a, b, bit, remaining);
        // Normalization charged the solver meter in flight, including on failure.
        work.account(spent)?;
        let form = form.map_err(|_| BridgeLimit::Gf2(Gf2Limit::Normalization))?;
        let system = self.block.system();
        let rows = system.rhs().len();
        let cols = system.columns();
        let row_words = rows.div_ceil(64);
        let col_words = cols.div_ceil(64);
        work.charge(row_words + col_words + form.atoms().len())?;
        let mut lambda = Gf2Vector::zero(rows);
        let mut indices = Vec::with_capacity(form.atoms().len());
        for atom in form.atoms() {
            let Some(&j) = self.indices.get(atom) else { return Ok(None) };
            indices.push(j);
            if let Some(i) = self.block.factorization().pivot_row(j) {
                work.charge(row_words)?;
                lambda.xor_assign(&self.proofs[i]);
            }
        }
        let mut sum = Gf2Vector::from_indices(cols, indices);
        // equation_bit(a, None) represents a XOR true.
        let mut value = form.constant ^ b.is_none();
        work.charge(row_words + col_words)?;
        for i in lambda.ones() {
            work.charge(col_words + 1)?;
            sum.xor_assign(&system.matrix()[i]);
            value ^= system.rhs()[i];
        }
        Ok((sum.weight() == 0).then_some((value, lambda)))
    }

    fn publish(
        &mut self,
        terms: &Terms,
        modular: &ModBlock,
        work: &mut Work,
        mut trace: Option<&mut Trace>,
    ) -> Result<(), BridgeLimit> {
        for (&w, group) in modular.groups() {
            work.charge(group.columns().len())?;
            for (i, &term) in group.columns().iter().enumerate() {
                if terms.width(term) != w {
                    continue;
                }
                work.charge((w as usize).div_ceil(64))?;
                let mut value = BvVal::zero(w);
                let mut bits = 0;
                while bits < w
                    && let Some((v, lambda)) = self.bit(term, None, bits, work)?
                {
                    if let Some(proof) = trace.as_deref_mut() {
                        proof.gf2_bit(lambda);
                    }
                    value.set_bit(bits, v);
                    bits += 1;
                }
                if bits != 0 {
                    let fact = WordFact::Constant { term, value: value.resize(bits) };
                    if let Some(proof) = trace.as_deref_mut() {
                        proof.gf2_prefix(self.block, &fact).ok_or(BridgeLimit::Verification)?;
                    }
                    work.publish(Direction::Gf2ToMod, fact)?;
                }
                work.charge(group.columns().len() - i - 1)?;
                for &right in &group.columns()[i + 1..] {
                    if terms.width(right) != w {
                        continue;
                    }
                    let mut bits = 0;
                    while bits < w
                        && let Some((false, lambda)) = self.bit(term, Some(right), bits, work)?
                    {
                        if let Some(proof) = trace.as_deref_mut() {
                            proof.gf2_bit(lambda);
                        }
                        bits += 1;
                    }
                    if bits != 0 {
                        let fact = WordFact::Equal { left: term, right, bits };
                        if let Some(proof) = trace.as_deref_mut() {
                            proof.gf2_prefix(self.block, &fact).ok_or(BridgeLimit::Verification)?;
                        }
                        work.publish(Direction::Gf2ToMod, fact)?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn gf2_consequences(
    terms: &Terms,
    gf2: &Gf2Block,
    proofs: &[Gf2Vector],
    modular: &ModBlock,
    work: &mut Work,
    trace: Option<&mut Trace>,
) -> Result<(), BridgeLimit> {
    let nodes = work.options.gf2.max_nodes - gf2.factorization().work.normalized_nodes;
    work.charge(gf2.columns().len())?;
    let mut queries = Queries {
        norm: Normalizer::for_system(terms, nodes, work.meter),
        block: gf2,
        indices: gf2.columns().iter().copied().enumerate().map(|(i, a)| (a, i)).collect(),
        proofs,
    };
    let result = queries.publish(terms, modular, work, trace);
    let (nodes, entries, xor) = queries.norm.system_work();
    let stats = work.stats.gf2.last_mut().unwrap();
    stats.normalized_nodes += nodes;
    stats.atom_entries += entries;
    stats.xor_work += xor;
    result
}

// A conjunct must be fully represented by at least one domain. In particular
// a satisfiable relaxation of a nonlinear atom is not a closed block. Also
// check hidden evaluation operands, even if a private variable cancelled.
fn closed(
    terms: &Terms,
    roots: &[Term],
    modular: &ModBlock,
    gf2: &Gf2Block,
    work: &mut Work,
) -> Result<bool, BridgeLimit> {
    work.charge(modular.unextracted().len())?;
    let outside = modular.unextracted().iter().copied().collect::<BTreeSet<_>>();
    let needs_gf2 = |t: &Term| outside.contains(t) || modular.opaque_sources.contains(t);
    for t in gf2.unextracted() {
        work.charge(1)?;
        if needs_gf2(t) {
            return Ok(false);
        }
    }
    for (row, (t, _)) in gf2.system().matrix().iter().zip(gf2.sources()) {
        work.charge(1)?;
        if needs_gf2(t) {
            work.charge(row.words().len())?;
            for i in row.ones() {
                work.charge(1)?;
                if !assignable(terms, gf2.columns()[i].term) {
                    return Ok(false);
                }
            }
        }
    }
    work.charge(roots.len())?;
    let mut stack = roots.to_vec();
    let mut seen = BTreeSet::new();
    while let Some(t) = stack.pop() {
        if seen.insert(t) {
            if terms.is_var(t) && !assignable(terms, t) {
                return Ok(false);
            }
            let args = terms.eval_args(t);
            work.charge(args.len())?;
            stack.extend_from_slice(args);
        }
    }
    Ok(true)
}

fn recovery(
    terms: &Terms,
    roots: &[Term],
    modular: &ModBlock,
    mut bits: Gf2Recovery,
    work: &mut Work,
) -> Result<BridgeRecovery, BridgeLimit> {
    let mut words = Vec::new();
    let mut reserved = BTreeSet::new();
    // Full constants first; a partial prefix must not overwrite free high bits.
    for exchange in &work.exchanges {
        if let WordFact::Constant { term, value } = &exchange.fact
            && assignable(terms, *term)
            && terms.width(*term) == value.width()
            && reserved.insert(*term)
        {
            words.push(WordSubstitution { target: *term, constant: value.clone(), inputs: Vec::new() });
        }
    }
    // Use unit-coefficient input equations with independent, named supports.
    // Reserve the entire support, not just the target: no later word or bit
    // substitution can change an input behind the first substitution's back.
    for (&w, group) in modular.groups() {
        let system = group.system();
        for (row, rhs) in system.matrix().iter().zip(system.rhs()) {
            work.charge((row.len() + 1) * (w as usize).div_ceil(64))?;
            let support = || group.columns().iter().copied().zip(row).filter(|(_, c)| !c.is_zero());
            if support().any(|(t, _)| reserved.contains(&t) || !assignable(terms, t) || terms.width(t) != w) {
                continue;
            }
            let Some((target, c)) = support().find(|(_, c)| c.is_one() || c.is_ones()) else { continue };
            let positive = c.is_one();
            let mut inputs = Vec::new();
            for (t, coefficient) in support() {
                reserved.insert(t);
                if t != target {
                    inputs.push((t, if positive { coefficient.neg() } else { coefficient.clone() }));
                }
            }
            words.push(WordSubstitution { target, constant: if positive { rhs.clone() } else { rhs.neg() }, inputs });
        }
    }
    bits.exclude_targets(&reserved);
    Ok(BridgeRecovery { arena_id: terms.arena_id(), roots: roots.to_vec(), words, bits })
}

fn run(
    terms: &Terms,
    roots: &[Term],
    scope: Scope<'_>,
    work: &mut Work,
    mut trace: Option<&mut Trace>,
) -> Result<(BridgeOutcome, Option<BridgeRecovery>), BridgeLimit> {
    let base = match &scope {
        Scope::Probe(basis) => *basis,
        _ => None,
    };
    for round in 1..=work.options.max_rounds {
        work.stats.rounds = round;
        if let Some(proof) = trace.as_deref_mut() {
            proof.begin_round(round);
        }
        let mut modular = mod_linear::solve_linked(
            terms,
            roots,
            work.options.modular,
            Links { facts: &work.to_mod, trace: trace.as_deref_mut() },
            base.map(|b| &b.modular),
            work.meter,
        )
        .map_err(|e| {
            work.stats.modular.push(e.work);
            BridgeLimit::Modular(e.reason)
        })?;
        if modular.groups().values().any(|g| matches!(g.factorization().status, ModStatus::Inconsistent { .. })) {
            work.stats.modular.push(modular.work);
            let witness = BridgeWitness::Modular(Box::new(modular));
            // In proof mode reuse reduce's metered check on the unreduced rows.
            if trace.is_none() && !witness.verify() {
                return Err(BridgeLimit::Verification);
            }
            return Ok((BridgeOutcome::Unsat(witness), None));
        }
        // The modular meter enforces this allowance at each proof step. Debit
        // the delta even on failure, before GF(2) can return a verdict.
        let before = modular.work.limb_work;
        let remaining = work.options.max_work - work.stats.work;
        let from_mod = if matches!(scope, Scope::Base(_)) {
            Ok(Vec::new())
        } else {
            modular.consequences(terms, work.options.modular, remaining, work.meter, trace.as_deref_mut())
        };
        work.stats.modular.push(modular.work);
        // The shared meter already charged these limbs in the modular pass.
        work.account(modular.work.limb_work - before)?;
        let from_mod = from_mod.map_err(BridgeLimit::Modular)?;
        let mut proofs = Vec::new();
        let gf2 = gf2_linear::solve_linked(
            terms,
            roots,
            work.options.gf2,
            Links { facts: &work.to_gf2, trace: trace.as_deref_mut() },
            Some(&mut proofs),
            base.map(|b| &b.gf2),
            work.meter,
        )
        .map_err(|e| {
            work.stats.gf2.push(e.work);
            BridgeLimit::Gf2(e.reason)
        })?;
        work.stats.gf2.push(gf2.factorization().work);
        if let Gf2Status::Inconsistent { lambda } = &gf2.factorization().status {
            if trace.is_some() {
                // Fund the shape scan, counting and iterating the multiplier,
                // and initializing/testing the sum before reading any words.
                let words = gf2.system().columns().div_ceil(64);
                work.charge(gf2.system().matrix().len() + 2 * lambda.words().len() + 2 * words)?;
                work.charge(lambda.weight().saturating_mul(words + 1))?;
            }
            let witness = BridgeWitness::Gf2(Box::new(gf2));
            if !witness.verify() {
                return Err(BridgeLimit::Verification);
            }
            return Ok((BridgeOutcome::Unsat(witness), None));
        }
        if let Scope::Base(slot) = scope {
            *slot = Some(Box::new(Basis { options: work.options, modular, gf2: gf2_linear::Basis::new(gf2, proofs) }));
            return Ok((BridgeOutcome::Simplified, None));
        }
        let previous = work.exchanges.len();
        for fact in from_mod {
            work.publish(Direction::ModToGf2, fact)?;
        }
        gf2_consequences(terms, &gf2, &proofs, &modular, work, trace.as_deref_mut())?;
        if previous == work.exchanges.len() || round == work.options.max_rounds {
            if trace.is_some() {
                // A proof-only replay never proposes a model or projection.
                return Ok((BridgeOutcome::Simplified, None));
            }
            let covered = closed(terms, roots, &modular, &gf2, work)?;
            let model = if covered { modular.closed_model(terms).or_else(|| gf2.closed_model(terms)) } else { None };
            let plan = recovery(terms, roots, &modular, gf2.into_recovery(), work)?;
            let model = model.or_else(|| covered.then(|| plan.checked_model(terms, Model::default())).flatten());
            let outcome = model.map_or(BridgeOutcome::Simplified, BridgeOutcome::ClosedSat);
            return Ok((outcome, Some(plan)));
        }
    }
    Err(BridgeLimit::Rounds)
}

/// Alternate on one immutable set of roots. At a positive round horizon the
/// proved facts remain useful even if the fixed point has not been reached.
/// A hard resource failure returns no partial facts or recovery plan.
pub fn solve_assertions(terms: &Terms, roots: &[Term], options: BridgeOptions) -> BridgeResult {
    solve_metered(terms, roots, options, Scope::Single, &Meter::default())
}

pub(crate) fn solve_metered(
    terms: &Terms,
    roots: &[Term],
    options: BridgeOptions,
    scope: Scope<'_>,
    meter: &Meter,
) -> BridgeResult {
    solve(terms, roots, options, scope, meter, None)
}

/// Proof mode cannot consume a cached basis or a preprocessed probe delta.
pub(crate) fn solve_proof(
    terms: &Terms,
    roots: &[Term],
    options: BridgeOptions,
    meter: &Meter,
    trace: &mut Trace,
) -> BridgeResult {
    solve(terms, roots, options, Scope::Single, meter, Some(trace))
}

fn solve(
    terms: &Terms,
    roots: &[Term],
    options: BridgeOptions,
    scope: Scope<'_>,
    meter: &Meter,
    trace: Option<&mut Trace>,
) -> BridgeResult {
    let mut work = Work {
        meter,
        options,
        stats: BridgeStats::default(),
        exchanges: Vec::new(),
        to_mod: Vec::new(),
        to_gf2: Vec::new(),
        seen: BTreeSet::new(),
    };
    let (outcome, recovery) = run(terms, roots, scope, &mut work, trace).unwrap_or_else(|limit| {
        work.exchanges.clear();
        (BridgeOutcome::Fallback(limit), None)
    });
    BridgeResult { outcome, stats: work.stats, exchanges: work.exchanges, recovery }
}

#[cfg(test)]
mod tests;
